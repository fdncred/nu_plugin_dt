//! `dt untag`: turn tagged data back into plain data, ported from bttf's
//! `cmd/untag.rs` (MIT OR Unlicense).

use bstr::ByteVec;
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Record, Signature, Span, Spanned, SyntaxShape,
    Type, Value,
};

use crate::tag::{Data, Tag, Tagged};
use crate::tag_input::{self, Shape, Source};

/// Untag tagged data.
///
/// This undoes the tagging done by the `dt tag-*` commands, giving back the
/// original data, optionally with the (possibly reformatted) tags substituted
/// into it, or a custom string per tag.
pub struct DtUntag;

impl PluginCommand for DtUntag {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt untag"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .optional(
                "path",
                SyntaxShape::Filepath,
                "A file of line delimited JSON tagged data (as bttf writes it); tagged data \
                 comes from the pipeline when omitted",
            )
            .switch(
                "substitute",
                "Substitute tags back into their original location (for tags with a range)",
                Some('s'),
            )
            .named(
                "format",
                SyntaxShape::String,
                "Output this string for each tag instead of the data, interpolating `{tag}` and \
                 `{data}` (escape literal braces and backslashes with a backslash)",
                Some('f'),
            )
            .input_output_types(vec![
                (Type::Nothing, Type::Any),
                (Type::String, Type::Any),
                (Type::Binary, Type::Any),
                (Type::record(), Type::Any),
                (
                    Type::List(Box::new(Type::Any)),
                    Type::List(Box::new(Type::Any)),
                ),
                (Type::table(), Type::List(Box::new(Type::Any))),
            ])
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Turn tagged data back into data, optionally substituting or formatting the tags"
    }

    fn extra_description(&self) -> &str {
        "Tagged data is the `{tags: [{value, range}], data}` records made by the `dt tag-*` \
         commands (and passed along by commands such as `dt in` or `dt format`). It \
         may also be bttf's JSON lines: from a file given as the argument, or as strings or a \
         byte stream in the pipeline.\n\n\
         Without flags, the output is the data of each record. With -s/--substitute, each tag \
         that has a byte range replaces that range of the data, so reformatted datetimes land \
         where the originals were. With -f/--format, the output is one string per tag (records \
         without tags produce nothing), with `{tag}` replaced by the tag and `{data}` by the \
         data (substituted first when -s is also given); escapes such as `\\t` work even in \
         single-quoted strings.\n\n\
         Without -f, a single piped record (or one-line string of JSON) gives a single value; \
         otherwise the output is a list, streamed lazily. Data that is not valid UTF-8 (after substitution) is output as \
         binary. Unlike bttf, a trailing line terminator is removed from the output (so lines \
         come back like `lines` makes them), tags are not colored, and a tag range that does \
         not fit the data is an error instead of a crash."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec![
            "tag",
            "untag",
            "substitute",
            "replace",
            "format",
            "interpolate",
        ]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::test_string(text);
        vec![
            Example {
                example: "{tags: [{value: '2025-03-15T10:23:00-04:00[America/New_York]', range: [3, 23]}], data: 'at 2025-03-15T14:23:00Z'} | dt untag --substitute",
                description: "Substitute a tag back into the data at its range",
                result: Some(text("at 2025-03-15T10:23:00-04:00[America/New_York]")),
            },
            Example {
                example: "[{tags: [{value: '2025-03-15T00-04'}], data: 'foo'} {tags: [{value: '2025-03-15T00+11'}], data: 'bar'}] | dt untag -f '{tag}:{data}'",
                description: "Format each tag together with its data",
                result: Some(Value::test_list(vec![
                    text("2025-03-15T00-04:foo"),
                    text("2025-03-15T00+11:bar"),
                ])),
            },
            Example {
                example: "'2024-07-19T00Z 2024-07-21T00Z' | dt tag-lines --all | dt untag",
                description: "Get the original lines back from tagged lines",
                result: Some(text("2024-07-19T00Z 2024-07-21T00Z")),
            },
            Example {
                example: "'2024-07-19T00Z 2024-07-21T00Z' | dt tag-lines --all | dt in UTC | dt untag -s",
                description: "Convert every datetime in a line to UTC in place",
                result: Some(text("2024-07-19T00:00:00+00:00 2024-07-21T00:00:00+00:00")),
            },
            Example {
                example: r#"'{"tags":[{"value":"2025-03-15T00-04"}],"data":{"text":"foo\n"}}' | dt untag -f '{data}\t{tag}'"#,
                description: "Read bttf's JSON tagged data; `\\t` in the format is a tab",
                result: Some(Value::test_list(vec![text("foo\t2025-03-15T00-04")])),
            },
            Example {
                example: r"{tags: [{value: x}], data: y} | dt untag -f '\{tag\} is {tag}'",
                description: "Escape braces to print them literally",
                result: Some(Value::test_list(vec![text("{tag} is x")])),
            },
            Example {
                example: "dt untag tagged.jsonl -s",
                description: "Untag a file of bttf JSON lines output",
                result: None,
            },
        ]
    }

    fn run(
        &self,
        _plugin: &crate::DtPlugin,
        engine: &EngineInterface,
        call: &EvaluatedCall,
        input: PipelineData,
    ) -> Result<PipelineData, LabeledError> {
        let head = call.head;
        let format = match call.get_flag::<Spanned<String>>("format")? {
            Some(format) => Some(format.item.parse::<Format>().map_err(|e| {
                LabeledError::new(format!("-f/--format: {e}"))
                    .with_label("invalid format string", format.span)
            })?),
            None => None,
        };
        let options = Options {
            substitute: call.has_flag("substitute")?,
            format,
        };
        let records = match call.opt::<Spanned<String>>(0)? {
            Some(path) => {
                let cwd = tag_input::current_dir(engine, path.span)?;
                let resolved = tag_input::resolve(&path.item, &cwd);
                json_records(
                    tag_input::file_lines(&resolved, &path.item, path.span)?,
                    head,
                )
            }
            None => match input {
                PipelineData::Value(record @ Value::Record { .. }, _) => {
                    Source::one(from_value(record))
                }
                PipelineData::Value(Value::List { vals, .. }, _) => {
                    Source::many(Box::new(vals.into_iter().map(from_value)))
                }
                PipelineData::ListStream(stream, _) => {
                    Source::many(Box::new(stream.into_iter().map(from_value)))
                }
                other => json_records(tag_input::piped_lines(other, head)?, head),
            },
        };
        // With -f a record gives zero or more strings, so the output is always a list.
        let records = match options.format {
            Some(_) => records.into_items(),
            None => match records.shape() {
                Shape::One(record) => {
                    let mut values = untag(&options, record?, head)?;
                    return Ok(PipelineData::value(
                        crate::input::output(&mut values, true, head),
                        None,
                    ));
                }
                Shape::Many(records) => records,
            },
        };
        let values = records.flat_map(move |record| {
            match record.and_then(|record| untag(&options, record, head)) {
                Ok(values) => values,
                Err(error) => vec![tag_input::error_value(error, head)],
            }
        });
        Ok(tag_input::list_stream(
            tag_input::stop_after_error(values),
            engine,
            head,
        ))
    }
}

/// How each record is untagged.
#[derive(Debug)]
struct Options {
    substitute: bool,
    format: Option<Format>,
}

/// Untags one record: its data, or one formatted string per tag.
fn untag(
    options: &Options,
    tagged: Tagged<String>,
    span: Span,
) -> Result<Vec<Value>, LabeledError> {
    let (tags, data) = tagged.into_parts();
    let mut data = match data {
        Data::Text(text) => text.into_bytes(),
        Data::Bytes(bytes) => bytes,
    };
    if options.substitute {
        substitute(&mut data, &tags).map_err(|message| {
            LabeledError::new(message).with_label("while substituting tags", span)
        })?;
    }
    let Some(format) = &options.format else {
        tag_input::strip_line_terminator(&mut data);
        return Ok(vec![bytes_to_value(data, span)]);
    };
    // bttf trims every trailing `\r` and `\n` before interpolating `{data}`.
    let trimmed = data.len()
        - data
            .iter()
            .rev()
            .take_while(|&&b| b == b'\r' || b == b'\n')
            .count();
    let data = &data[..trimmed];
    Ok(tags
        .iter()
        .map(|tag| {
            let mut out = Vec::new();
            format.interpolate(tag.value().as_bytes(), data, &mut out);
            bytes_to_value(out, span)
        })
        .collect())
}

/// Replaces each tag's range of `data` with the tag value, in tag order.
///
/// Replacing a range with a value of a different length moves everything after
/// it, so later ranges are shifted by the total change so far (as in bttf).
fn substitute(data: &mut Vec<u8>, tags: &[Tag<String>]) -> Result<(), String> {
    // `isize` is a signed integer as wide as a pointer: shifts can be negative.
    let mut offset: isize = 0;
    for tag in tags {
        let Some(range) = tag.range() else { continue };
        let shift = |bound: usize| {
            isize::try_from(bound)
                .ok()
                .and_then(|bound| bound.checked_add(offset))
                .and_then(|bound| usize::try_from(bound).ok())
        };
        let (Some(start), Some(end)) = (shift(range.start), shift(range.end)) else {
            return Err(range_error(&range, data.len()));
        };
        if start > end || end > data.len() {
            return Err(range_error(&range, data.len()));
        }
        let replacement = tag.value().as_bytes();
        let growth = isize::try_from(replacement.len())
            .ok()
            .zip(isize::try_from(end - start).ok())
            .and_then(|(new, old)| new.checked_sub(old))
            .and_then(|change| offset.checked_add(change));
        offset = growth.ok_or_else(|| range_error(&range, data.len()))?;
        // `splice` swaps the range for the replacement bytes in place.
        data.splice(start..end, replacement.iter().copied());
    }
    Ok(())
}

fn range_error(range: &std::ops::Range<usize>, length: usize) -> String {
    format!(
        "tag range [{}, {}] does not fit data of {length} bytes",
        range.start, range.end
    )
}

/// Converts bytes to a string value, or a binary value if they are not UTF-8.
fn bytes_to_value(bytes: Vec<u8>, span: Span) -> Value {
    match Data::from_bytes(bytes) {
        Data::Text(text) => Value::string(text, span),
        Data::Bytes(bytes) => Value::binary(bytes, span),
    }
}

/// Reads tagged data from a record, or from a string holding one JSON line.
fn from_value(value: Value) -> Result<Tagged<String>, LabeledError> {
    match value {
        Value::Record { ref val, .. } => from_record(val, value.span()),
        Value::String {
            val, internal_span, ..
        } => from_json(val.as_bytes(), internal_span),
        Value::Error { error, .. } => Err(LabeledError::from(*error)),
        other => Err(crate::datetime::type_error("tagged data record", &other)),
    }
}

fn from_record(record: &Record, span: Span) -> Result<Tagged<String>, LabeledError> {
    Tagged::from_record(record, span, tag_text)
}

/// The text substituted or interpolated for a tag value.
///
/// Dates (what dt's datetime commands output) are written as RFC 3339, the
/// way `dt format -f rfc3339` prints them; other values use Nushell's
/// string conversion.
fn tag_text(value: &Value) -> Result<String, LabeledError> {
    match value {
        Value::Date { val, .. } => {
            let datetime = crate::datetime::from_nu(val);
            Ok(datetime
                .timestamp()
                .display_with_offset(datetime.offset())
                .to_string())
        }
        other => other.coerce_string().map_err(LabeledError::from),
    }
}

/// Parses lines of bttf's JSON tagged data, numbering lines in errors.
fn json_records(lines: Source<Vec<u8>>, span: Span) -> Source<Tagged<String>> {
    let mut number = 0;
    lines.map(move |line| {
        number += 1;
        line.and_then(|line| {
            from_json(&line, span).map_err(|error| {
                LabeledError::new(format!(
                    "line {number}: failed to parse tagged data: {}",
                    error.msg
                ))
                .with_label("while reading tagged data", span)
            })
        })
    })
}

/// Parses one JSON object of tagged data.
fn from_json(json: &[u8], span: Span) -> Result<Tagged<String>, LabeledError> {
    let parsed: serde_json::Value = serde_json::from_slice(json).map_err(|error| {
        LabeledError::new(format!("invalid JSON: {error}"))
            .with_label("while reading tagged data", span)
    })?;
    match crate::tag::json_to_value(parsed, span) {
        Value::Record { val, .. } => from_record(&val, span),
        other => Err(crate::datetime::type_error(
            "JSON object of tagged data",
            &other,
        )),
    }
}

/// A parsed `-f/--format` string: literals and `{tag}` / `{data}` directives.
#[derive(Debug, PartialEq)]
struct Format {
    items: Vec<FormatItem>,
}

#[derive(Debug, PartialEq)]
enum FormatItem {
    Literal(Vec<u8>),
    Tag,
    Data,
}

impl Format {
    /// Appends the format with `tag` and `data` interpolated to `out`.
    fn interpolate(&self, tag: &[u8], data: &[u8], out: &mut Vec<u8>) {
        for item in &self.items {
            match item {
                FormatItem::Literal(literal) => out.extend_from_slice(literal),
                FormatItem::Tag => out.extend_from_slice(tag),
                FormatItem::Data => out.extend_from_slice(data),
            }
        }
    }
}

impl std::str::FromStr for Format {
    type Err = anyhow::Error;

    /// Parses a format string exactly like bttf: escapes such as `\t`, `\n` and
    /// `\xNN` are decoded first (bstr's `unescape_bytes`, which keeps unknown
    /// escapes such as `\{` as they are), then a backslash makes the next byte
    /// literal and `{name}` must be `{tag}` or `{data}`.
    fn from_str(s: &str) -> anyhow::Result<Format> {
        enum State {
            Default,
            InBrace,
            Backslash,
            BackslashInBrace,
        }

        let mut items = Vec::new();
        let mut literal = Vec::new();
        let mut name = Vec::new();
        let mut state = State::Default;
        for byte in Vec::unescape_bytes(s) {
            state = match (state, byte) {
                (State::Default, b'{') => {
                    if !literal.is_empty() {
                        items.push(FormatItem::Literal(std::mem::take(&mut literal)));
                    }
                    State::InBrace
                }
                (State::Default, b'\\') => State::Backslash,
                (State::Default, _) => {
                    literal.push(byte);
                    State::Default
                }
                (State::InBrace, b'}') => {
                    items.push(match name.as_slice() {
                        b"tag" => FormatItem::Tag,
                        b"data" => FormatItem::Data,
                        _ => anyhow::bail!(
                            "unrecognized format directive `{{{}}}`, allowed directives are \
                             `{{tag}}` and `{{data}}`",
                            String::from_utf8_lossy(&name)
                        ),
                    });
                    name.clear();
                    State::Default
                }
                (State::InBrace, b'\\') => State::BackslashInBrace,
                (State::InBrace, _) => {
                    name.push(byte);
                    State::InBrace
                }
                (State::Backslash, _) => {
                    literal.push(byte);
                    State::Default
                }
                (State::BackslashInBrace, _) => {
                    name.push(byte);
                    State::InBrace
                }
            };
        }
        match state {
            State::Default => {
                if !literal.is_empty() {
                    items.push(FormatItem::Literal(literal));
                }
            }
            State::InBrace => anyhow::bail!(
                "found unclosed brace, which might be an invalid format directive (to write a \
                 brace literally, escape it with a backslash)"
            ),
            State::Backslash | State::BackslashInBrace => anyhow::bail!(
                "found dangling backslash (to write a backslash literally, escape it with a \
                 backslash)"
            ),
        }
        Ok(Format { items })
    }
}

#[cfg(test)]
mod tests {
    use nu_protocol::record;

    use super::*;

    fn span() -> Span {
        Span::test_data()
    }

    fn tagged(tags: &[(&str, Option<(usize, usize)>)], data: &str) -> Tagged<String> {
        tags.iter().fold(
            Tagged::new(Data::Text(data.to_string())),
            |tagged, (value, range)| {
                let tag = Tag::new(value.to_string());
                tagged.tag(match range {
                    Some((start, end)) => tag.with_range(*start..*end),
                    None => tag,
                })
            },
        )
    }

    fn run(options: &Options, tagged: Tagged<String>) -> Vec<Value> {
        untag(options, tagged, span()).expect("untag succeeds")
    }

    fn format(format: &str) -> Format {
        format.parse().expect("valid format")
    }

    #[test]
    fn plain_untag_returns_the_data() {
        let options = Options {
            substitute: false,
            format: None,
        };
        let data = "2024-07-19T00Z 2024-07-21T00Z";
        let record = tagged(&[("2024-07-19T00Z", Some((0, 14)))], data);
        assert_eq!(run(&options, record), vec![Value::test_string(data)]);
        // bttf's data keeps the line terminator; it is dropped from the output.
        let with_newline = tagged(&[], "foo\n");
        assert_eq!(run(&options, with_newline), vec![Value::test_string("foo")]);
    }

    #[test]
    fn substitution_shifts_later_ranges() {
        let options = Options {
            substitute: true,
            format: None,
        };
        let record = tagged(
            &[
                ("2024-07-19T00:00:00Z[Etc/Unknown]", Some((0, 14))),
                ("2024-07-21T00:00:00Z[Etc/Unknown]", Some((15, 29))),
            ],
            "2024-07-19T00Z 2024-07-21T00Z",
        );
        assert_eq!(
            run(&options, record),
            vec![Value::test_string(
                "2024-07-19T00:00:00Z[Etc/Unknown] 2024-07-21T00:00:00Z[Etc/Unknown]"
            )]
        );
        let shorter = tagged(&[("A", Some((0, 3))), ("B", Some((4, 7)))], "aaa bbb ccc");
        assert_eq!(run(&options, shorter), vec![Value::test_string("A B ccc")]);
        let rangeless = tagged(&[("x", None)], "keep");
        assert_eq!(run(&options, rangeless), vec![Value::test_string("keep")]);
    }

    #[test]
    fn bad_ranges_are_errors_not_panics() {
        let mut data = b"short".to_vec();
        let tags = vec![Tag::new("x".to_string()).with_range(3..40)];
        assert!(substitute(&mut data, &tags).is_err());
        assert_eq!(data, b"short");
    }

    #[test]
    fn substitution_into_bytes_can_produce_binary() {
        let options = Options {
            substitute: true,
            format: None,
        };
        let record = Tagged::new(Data::Bytes(b"\xFF 1".to_vec()))
            .tag(Tag::new("2".to_string()).with_range(2..3));
        assert_eq!(
            run(&options, record),
            vec![Value::test_binary(b"\xFF 2".to_vec())]
        );
    }

    #[test]
    fn formats_interpolate_each_tag() {
        let options = Options {
            substitute: false,
            format: Some(format("{tag}:{data}")),
        };
        let record = tagged(
            &[("2025-03-15T00-04", None), ("2024-10-01T00-04", None)],
            "foo\n",
        );
        assert_eq!(
            run(&options, record),
            vec![
                Value::test_string("2025-03-15T00-04:foo"),
                Value::test_string("2024-10-01T00-04:foo"),
            ]
        );
        assert!(run(&options, tagged(&[], "no tags")).is_empty());
    }

    #[test]
    fn formats_use_substituted_data() {
        let options = Options {
            substitute: true,
            format: Some(format("{data}")),
        };
        let record = tagged(&[("NEW", Some((0, 3)))], "old line");
        assert_eq!(run(&options, record), vec![Value::test_string("NEW line")]);
    }

    #[test]
    fn format_strings_parse_like_bttf() {
        assert_eq!(
            format(r"\{tag\}:\{data\}").items,
            vec![FormatItem::Literal(b"{tag}:{data}".to_vec())]
        );
        assert_eq!(
            format(r"{data}\t{tag}").items,
            vec![
                FormatItem::Data,
                FormatItem::Literal(b"\t".to_vec()),
                FormatItem::Tag
            ]
        );
        assert_eq!(
            format(r"a\\\\b").items,
            vec![FormatItem::Literal(br"a\b".to_vec())]
        );
        let error = |text: &str| {
            text.parse::<Format>()
                .expect_err("invalid format")
                .to_string()
        };
        assert_eq!(
            error("{tagg}:{data}"),
            "unrecognized format directive `{tagg}`, allowed directives are `{tag}` and `{data}`"
        );
        assert_eq!(
            error("{tag:{data}"),
            "unrecognized format directive `{tag:{data}`, allowed directives are `{tag}` and \
             `{data}`"
        );
        assert!(error("{tag").starts_with("found unclosed brace"));
        assert!(error(r"abc\").starts_with("found dangling backslash"));
        assert!(error(r"{abc\").starts_with("found dangling backslash"));
    }

    #[test]
    fn date_tags_are_written_as_rfc3339() {
        let date = crate::datetime::example("2025-03-15T19:53:00.5+05:30[Asia/Kolkata]");
        assert_eq!(
            tag_text(&date).expect("date tag"),
            "2025-03-15T19:53:00.5+05:30"
        );
        assert_eq!(tag_text(&Value::test_string("x")).expect("text tag"), "x");
        assert_eq!(tag_text(&Value::test_int(7)).expect("int tag"), "7");
    }

    #[test]
    fn bttf_json_lines_and_records_are_read() {
        let json = br#"{"tags":[{"value":"2025-03-15T00-04","range":[0,16]}],"data":{"text":"2025-03-15T00-04: x\n"}}"#;
        let parsed = from_json(json, span()).expect("valid tagged JSON");
        assert_eq!(parsed.tags()[0].range(), Some(0..16));
        assert_eq!(
            parsed.into_parts().1,
            Data::Text("2025-03-15T00-04: x\n".to_string())
        );
        assert!(from_json(b"not json", span()).is_err());
        assert!(from_json(b"[1, 2]", span()).is_err());

        let record = Value::test_record(record! {
            "tags" => Value::test_list(vec![Value::test_record(record! {
                "value" => Value::test_int(7),
            })]),
            "data" => Value::test_string("d"),
        });
        let parsed = from_value(record).expect("tag values are coerced to strings");
        assert_eq!(parsed.tags()[0].value(), "7");
    }

    #[test]
    fn json_lines_report_line_numbers() {
        let lines = tag_input::Source::many(Box::new(
            vec![
                Ok(br#"{"data":{"text":"ok"}}"#.to_vec()),
                Ok(b"oops".to_vec()),
            ]
            .into_iter(),
        ));
        let results: Vec<_> = json_records(lines, span()).into_items().collect();
        assert!(results[0].is_ok());
        let Err(error) = &results[1] else {
            panic!("second line is invalid");
        };
        assert!(
            error.msg.starts_with("line 2: failed to parse tagged data"),
            "{}",
            error.msg
        );
    }
}
