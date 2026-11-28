//! Collecting command inputs from positional arguments or the pipeline, like
//! bttf's `args/positional.rs` (MIT OR Unlicense).
//!
//! bttf reads values from its positional arguments when there are any, and
//! otherwise from stdin, one per line. Arguments are typed by the user, so they
//! are parsed flexibly; stdin lines are parsed strictly or as tagged JSON. Here
//! the pipeline plays the role of stdin, and tagged data arrives as records (or
//! as bttf's JSON lines in piped text).
//!
//! Streams stay streams: when the pipeline input is a list stream or an external
//! command's output, values are parsed and processed one at a time and the result
//! is a stream too, so `dt seq daily | dt format -f %F | first 3` stops
//! after three values like bttf with `head`. Plain values are processed eagerly so
//! that errors fail the command with a label pointing at the bad value.

use jiff::ZonedDateTime;
use jiff::tz::TimeZone;
use nu_plugin::EvaluatedCall;
use nu_protocol::ast::CellPath;
use nu_protocol::{
    Flag, LabeledError, ListStream, PipelineData, ShellError, Signals, Span, SyntaxShape, Type,
    Value,
};

use crate::context::Context;
use crate::tag::{MaybeTagged, Row, Tagged};

/// A boxed iterator of parsed inputs. `Box<dyn ...>` erases the concrete iterator
/// type, so the eager and streaming paths can share one field type; `Send` lets
/// Nushell drive the stream from another thread.
type Items<T> = Box<dyn Iterator<Item = Result<MaybeTagged<T>, LabeledError>> + Send>;

/// How the caller passed the inputs, which decides the shape of the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// One argument, or a single non-list pipeline value: output one value.
    Single,
    /// Several arguments or a list: output a list.
    List,
    /// A list stream or byte stream: output a stream.
    Stream,
}

/// The values a command operates on, parsed lazily for streams.
pub struct Inputs<T> {
    items: Items<T>,
    shape: Shape,
}

impl<T: Send + 'static> Inputs<T> {
    /// Collects inputs from positional arguments starting at index `start`, or
    /// from the pipeline when there are none.
    ///
    /// Arguments are parsed with `flexible`; pipeline values and every tag value
    /// with `strict`. Records are read as tagged data. Piped text is split into
    /// lines, and a line holding a JSON object is read as bttf's tagged data.
    ///
    /// # Errors
    ///
    /// Returns a `LabeledError` if there is no input at all, or if an argument or
    /// a (non-streamed) pipeline value fails to parse.
    pub fn collect(
        call: &EvaluatedCall,
        input: PipelineData,
        start: usize,
        mut flexible: impl FnMut(&Value) -> Result<T, LabeledError>,
        mut strict: impl FnMut(&Value) -> Result<T, LabeledError> + Send + 'static,
    ) -> Result<Inputs<T>, LabeledError> {
        let arguments: Vec<Value> = call.rest(start)?;
        if let Some(columns) = call.get_flag::<Vec<CellPath>>("columns")? {
            if !arguments.is_empty() {
                return Err(LabeledError::new(
                    "--columns works on piped records or tables, not on arguments",
                )
                .with_label("remove the arguments or the --columns flag", call.head));
            }
            return rows(call.head, input, columns, strict);
        }
        if !arguments.is_empty() {
            let shape = if arguments.len() == 1 {
                Shape::Single
            } else {
                Shape::List
            };
            let items = arguments
                .iter()
                .map(|value| parse_argument(value, &mut flexible, &mut strict))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(Inputs::eager(items, shape));
        }
        match input {
            PipelineData::Empty => Err(no_input(call.head)),
            PipelineData::Value(value, _) => match value {
                Value::Nothing { .. } => Err(no_input(call.head)),
                Value::List { vals, .. } => {
                    let items = vals
                        .iter()
                        .map(|value| parse_piped_value(value, &mut strict))
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(Inputs::eager(items, Shape::List))
                }
                Value::String { ref val, .. } => lines_of(val, value.span(), &mut strict),
                Value::Binary { ref val, .. } => match std::str::from_utf8(val) {
                    Ok(text) => lines_of(text, value.span(), &mut strict),
                    Err(_) => Err(
                        LabeledError::new("Piped binary data must be valid UTF-8 text")
                            .with_label("not UTF-8", value.span()),
                    ),
                },
                single => Ok(Inputs::eager(
                    vec![parse_piped(&single, &mut strict)?],
                    Shape::Single,
                )),
            },
            PipelineData::ListStream(stream, _) => {
                // `move` gives the closure ownership of `strict`, so the iterator can
                // keep calling it after this function returns.
                let items = stream
                    .into_iter()
                    .map(move |value| parse_piped_value(&value, &mut strict));
                Ok(Inputs {
                    items: Box::new(items),
                    shape: Shape::Stream,
                })
            }
            PipelineData::ByteStream(stream, _) => {
                let span = stream.span();
                let Some(lines) = stream.lines() else {
                    return Ok(Inputs::eager(Vec::new(), Shape::Stream));
                };
                let items = lines.map(move |line| {
                    let line = line.map_err(LabeledError::from)?;
                    parse_line(&line, span, &mut strict)
                });
                Ok(Inputs {
                    items: Box::new(items),
                    shape: Shape::Stream,
                })
            }
        }
    }

    /// Wraps already-built items, e.g. for commands that generate their inputs.
    pub fn from_items(items: Vec<MaybeTagged<T>>, single: bool) -> Inputs<T> {
        let shape = if single { Shape::Single } else { Shape::List };
        Inputs::eager(items, shape)
    }

    /// Whether the caller passed exactly one value (one argument, or a single
    /// non-list pipeline value).
    pub fn is_single(&self) -> bool {
        self.shape == Shape::Single
    }

    /// Takes all items out, in input order. This reads a stream to its end.
    ///
    /// # Errors
    ///
    /// Returns the first parse error.
    pub fn into_items(self) -> Result<Vec<MaybeTagged<T>>, LabeledError> {
        self.items.collect()
    }

    /// Applies `f` to every plain value and every tag value, lazily.
    pub fn try_map<U: Send + 'static>(
        self,
        mut f: impl FnMut(T) -> Result<U, LabeledError> + Send + 'static,
    ) -> Inputs<U> {
        Inputs {
            items: Box::new(self.items.map(move |item| item?.try_map(&mut f))),
            shape: self.shape,
        }
    }

    /// Replaces each item with what `f` returns, dropping items for which it
    /// returns `None`. This is how filtering commands such as `time-cmp` work.
    pub fn filter_map<U: Send + 'static>(
        self,
        mut f: impl FnMut(MaybeTagged<T>) -> Result<Option<MaybeTagged<U>>, LabeledError>
        + Send
        + 'static,
    ) -> Inputs<U> {
        let items = self.items.filter_map(move |item| match item {
            // `transpose` turns `Result<Option<_>>` into `Option<Result<_>>`, which
            // is what `filter_map` expects: `None` drops the item.
            Ok(item) => f(item).transpose(),
            Err(error) => Some(Err(error)),
        });
        Inputs {
            items: Box::new(items),
            shape: self.shape,
        }
    }

    /// Converts to the command's output.
    ///
    /// Streamed input gives a stream (stopping at the first error, which is
    /// passed on as an error value). Otherwise everything is evaluated now: one
    /// value when the caller passed a single value, else a list.
    ///
    /// # Errors
    ///
    /// Returns the first error of non-streamed input.
    pub fn into_pipeline(
        self,
        span: Span,
        signals: &Signals,
        mut to_value: impl FnMut(T) -> Value + Send + 'static,
    ) -> Result<PipelineData, LabeledError> {
        if self.shape == Shape::Stream {
            let mut failed = false;
            let values = self.items.map_while(move |item| {
                if failed {
                    return None;
                }
                Some(match item {
                    Ok(item) => item.into_value(span, &mut to_value),
                    Err(error) => {
                        failed = true;
                        Value::error(ShellError::from(error), span)
                    }
                })
            });
            return Ok(PipelineData::list_stream(
                ListStream::new(values, span, signals.clone()),
                None,
            ));
        }
        let single = self.shape == Shape::Single;
        let mut values = self
            .items
            .map(|item| item.map(|item| item.into_value(span, &mut to_value)))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(PipelineData::value(output(&mut values, single, span), None))
    }

    /// Builds inputs that were parsed up front.
    fn eager(items: Vec<MaybeTagged<T>>, shape: Shape) -> Inputs<T> {
        Inputs {
            items: Box::new(items.into_iter().map(Ok)),
            shape,
        }
    }
}

/// Returns the only value when `single` and there is exactly one, otherwise a list.
///
/// This is how every dt command shapes its output, so a single argument gives
/// a single value while lists and multiple arguments give lists.
pub fn output(values: &mut Vec<Value>, single: bool, span: Span) -> Value {
    if single && values.len() == 1 {
        values.swap_remove(0)
    } else {
        Value::list(std::mem::take(values), span)
    }
}

/// Collects datetimes (see [`Inputs::collect`]).
///
/// # Errors
///
/// Returns a `LabeledError` if there is no input or a datetime is invalid.
pub fn datetimes(
    call: &EvaluatedCall,
    input: PipelineData,
    start: usize,
    context: &Context,
) -> Result<Inputs<ZonedDateTime>, LabeledError> {
    // Piped values may be parsed later on another thread (streams), so that
    // closure owns its copy of the time zone (a cheap reference-counted clone).
    let system = context.time_zone().clone();
    Inputs::collect(
        call,
        input,
        start,
        |value| crate::datetime::from_value_flexible(value, context),
        move |value| crate::datetime::from_value_piped(value, &system),
    )
}

/// Collects time spans (see [`Inputs::collect`]).
///
/// # Errors
///
/// Returns a `LabeledError` if there is no input or a span is invalid.
pub fn spans(
    call: &EvaluatedCall,
    input: PipelineData,
    start: usize,
) -> Result<Inputs<jiff::Span>, LabeledError> {
    Inputs::collect(
        call,
        input,
        start,
        crate::span::from_value,
        crate::span::from_value,
    )
}

/// Collects time zones (see [`Inputs::collect`]).
///
/// # Errors
///
/// Returns a `LabeledError` if there is no input or a time zone is invalid.
pub fn time_zones(
    call: &EvaluatedCall,
    input: PipelineData,
    start: usize,
    context: &Context,
) -> Result<Inputs<TimeZone>, LabeledError> {
    let owned = context.clone();
    Inputs::collect(
        call,
        input,
        start,
        |value| crate::timezone::from_value(value, context),
        move |value| crate::timezone::from_value(value, &owned),
    )
}

/// The `--columns` flag shared by the per-value commands.
pub fn columns_flag() -> Flag {
    Flag::new("columns")
        .arg(SyntaxShape::List(Box::new(SyntaxShape::CellPath)))
        .desc(
            "For piped records or tables, convert the values in these columns in place \
             (e.g. `ls | dt in UTC --columns [modified]`)",
        )
}

/// The input/output types of a command that converts each datetime (or span,
/// or time zone) into an `output` value: each of the `singles` input types and
/// a string give single values, lists give lists, and records and tables keep
/// their shape (tagged data, or rows with `--columns`).
pub fn map_types(singles: &[Type], output: Type) -> Vec<(Type, Type)> {
    let mut types = vec![
        (Type::Nothing, Type::Any),
        // A string (or UTF-8 binary) may hold several lines, giving a list.
        (Type::String, Type::Any),
        (Type::Binary, Type::Any),
    ];
    types.extend(
        singles
            .iter()
            .map(|single| (single.clone(), output.clone())),
    );
    types.extend([
        (
            Type::List(Box::new(Type::Any)),
            Type::List(Box::new(Type::Any)),
        ),
        (Type::record(), Type::record()),
        (Type::table(), Type::table()),
    ]);
    types
}

/// Reads piped records (or a table) as rows whose `columns` cells are parsed.
fn rows<T: Send + 'static>(
    head: Span,
    input: PipelineData,
    columns: Vec<CellPath>,
    mut strict: impl FnMut(&Value) -> Result<T, LabeledError> + Send + 'static,
) -> Result<Inputs<T>, LabeledError> {
    let not_rows = |span: Span| {
        LabeledError::new("--columns needs piped records or a table")
            .with_label("not a record or table", span)
    };
    match input {
        PipelineData::Empty => Err(no_input(head)),
        PipelineData::Value(value, _) => match value {
            Value::Nothing { .. } => Err(no_input(head)),
            Value::Record { .. } => Ok(Inputs::eager(
                vec![MaybeTagged::Row(Row::from_value(
                    value,
                    &columns,
                    &mut strict,
                )?)],
                Shape::Single,
            )),
            Value::List { vals, .. } => {
                let items = vals
                    .into_iter()
                    .map(|row| {
                        Ok(MaybeTagged::Row(Row::from_value(
                            row,
                            &columns,
                            &mut strict,
                        )?))
                    })
                    .collect::<Result<Vec<_>, LabeledError>>()?;
                Ok(Inputs::eager(items, Shape::List))
            }
            other => Err(not_rows(other.span())),
        },
        PipelineData::ListStream(stream, _) => {
            let items = stream.into_iter().map(move |row| {
                Ok(MaybeTagged::Row(Row::from_value(
                    row,
                    &columns,
                    &mut strict,
                )?))
            });
            Ok(Inputs {
                items: Box::new(items),
                shape: Shape::Stream,
            })
        }
        PipelineData::ByteStream(stream, _) => Err(not_rows(stream.span())),
    }
}

/// The error for a command that got neither arguments nor pipeline input.
fn no_input(head: Span) -> LabeledError {
    LabeledError::new("No input provided")
        .with_label("expected positional arguments or pipeline input", head)
}

/// Parses each line of piped text; a single line gives a single value.
fn lines_of<T: Send + 'static>(
    text: &str,
    span: Span,
    strict: &mut impl FnMut(&Value) -> Result<T, LabeledError>,
) -> Result<Inputs<T>, LabeledError> {
    // `str::lines` splits on `\n` and `\r\n` and ignores a final terminator, like
    // reading lines from stdin.
    let items = text
        .lines()
        .map(|line| parse_line(line, span, &mut *strict))
        .collect::<Result<Vec<_>, _>>()?;
    let shape = if items.len() == 1 {
        Shape::Single
    } else {
        Shape::List
    };
    Ok(Inputs::eager(items, shape))
}

/// Parses one element of piped list data: strings are lines, anything else a value.
fn parse_piped_value<T>(
    value: &Value,
    strict: &mut impl FnMut(&Value) -> Result<T, LabeledError>,
) -> Result<MaybeTagged<T>, LabeledError> {
    match value {
        Value::String { val, .. } => parse_line(val, value.span(), strict),
        Value::Error { error, .. } => Err(LabeledError::from(*error.clone())),
        other => parse_piped(other, strict),
    }
}

/// Parses one line of piped text: a JSON object is bttf's tagged data, anything
/// else is parsed strictly.
fn parse_line<T>(
    line: &str,
    span: Span,
    strict: &mut impl FnMut(&Value) -> Result<T, LabeledError>,
) -> Result<MaybeTagged<T>, LabeledError> {
    if line.starts_with('{') {
        let json: serde_json::Value = serde_json::from_str(line).map_err(|e| {
            LabeledError::new(format!("Invalid tagged data JSON: {e}"))
                .with_label("while reading a JSON line", span)
        })?;
        return parse_piped(&crate::tag::json_to_value(json, span), strict);
    }
    parse_piped(&Value::string(line, span), strict)
}

/// Parses an argument: records as tagged data (tag values via `strict`),
/// anything else via `flexible`.
fn parse_argument<T>(
    value: &Value,
    flexible: &mut impl FnMut(&Value) -> Result<T, LabeledError>,
    strict: &mut impl FnMut(&Value) -> Result<T, LabeledError>,
) -> Result<MaybeTagged<T>, LabeledError> {
    match value {
        // `&mut *strict` reborrows the closure so it can be lent out and used again.
        Value::Record { val, .. } => Ok(MaybeTagged::Tagged(Tagged::from_record(
            val,
            value.span(),
            &mut *strict,
        )?)),
        other => Ok(MaybeTagged::Untagged(flexible(other)?)),
    }
}

/// Parses a pipeline value: records as tagged data, anything else strictly.
fn parse_piped<T>(
    value: &Value,
    strict: &mut impl FnMut(&Value) -> Result<T, LabeledError>,
) -> Result<MaybeTagged<T>, LabeledError> {
    match value {
        Value::Record { val, .. } => Ok(MaybeTagged::Tagged(Tagged::from_record(
            val,
            value.span(),
            &mut *strict,
        )?)),
        other => Ok(MaybeTagged::Untagged(strict(other)?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strict(value: &Value) -> Result<String, LabeledError> {
        Ok(value.as_str().map_err(LabeledError::from)?.to_string())
    }

    fn values(inputs: Inputs<String>) -> Vec<String> {
        inputs
            .into_items()
            .expect("valid inputs")
            .into_iter()
            .map(|item| match item {
                MaybeTagged::Untagged(value) => value,
                MaybeTagged::Tagged(tagged) => format!("tagged {}", tagged.tags().len()),
                MaybeTagged::Row(row) => format!("row {}", row.len()),
            })
            .collect()
    }

    #[test]
    fn piped_text_is_read_line_by_line() {
        let span = Span::test_data();
        let one = lines_of("a\n", span, &mut strict).expect("one line");
        assert!(one.is_single());
        assert_eq!(values(one), ["a"]);
        let many = lines_of("a\r\nb\n", span, &mut strict).expect("two lines");
        assert!(!many.is_single());
        assert_eq!(values(many), ["a", "b"]);
    }

    #[test]
    fn json_lines_are_tagged_data() {
        let span = Span::test_data();
        let line = r#"{"tags":[{"value":"x","range":[0,1]}],"data":{"text":"x\n"}}"#;
        let inputs = lines_of(line, span, &mut strict).expect("tagged JSON line");
        assert_eq!(values(inputs), ["tagged 1"]);
        assert!(lines_of("{not json", span, &mut strict).is_err());
    }

    #[test]
    fn rows_come_from_records_tables_and_streams() {
        use nu_protocol::ast::PathMember;
        use nu_protocol::casing::Casing;
        let columns = || {
            vec![CellPath {
                members: vec![PathMember::test_string("when", false, Casing::Sensitive)],
            }]
        };
        let row = |when: &str| {
            Value::test_record(nu_protocol::record! { "when" => Value::test_string(when) })
        };
        let head = Span::test_data();

        let single =
            rows(head, PipelineData::value(row("a"), None), columns(), strict).expect("record");
        assert!(single.is_single());
        assert_eq!(values(single), ["row 1"]);

        let table = Value::test_list(vec![row("a"), row("b")]);
        let many = rows(head, PipelineData::value(table, None), columns(), strict).expect("table");
        assert!(!many.is_single());
        assert_eq!(values(many), ["row 1", "row 1"]);

        let stream = ListStream::new(vec![row("a")].into_iter(), head, Signals::empty());
        let streamed = rows(
            head,
            PipelineData::list_stream(stream, None),
            columns(),
            strict,
        )
        .expect("stream");
        assert_eq!(values(streamed), ["row 1"]);

        let not_rows = PipelineData::value(Value::test_string("x"), None);
        assert!(rows(head, not_rows, columns(), strict).is_err());
        assert!(rows(head, PipelineData::empty(), columns(), strict).is_err());
    }

    #[test]
    fn lazy_maps_compose() {
        let inputs = Inputs::from_items(
            vec![
                MaybeTagged::Untagged("1".to_string()),
                MaybeTagged::Untagged("2".to_string()),
            ],
            false,
        )
        .try_map(|value| Ok(format!("{value}!")))
        .filter_map(|item| {
            Ok(match item {
                MaybeTagged::Untagged(value) if value == "2!" => None,
                other => Some(other),
            })
        });
        assert_eq!(values(inputs), ["1!"]);
    }
}
