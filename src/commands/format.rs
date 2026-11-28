//! `dt format`: print datetimes in a format, ported from bttf's
//! `cmd/time/fmt.rs` (MIT OR Unlicense).

use jiff::ZonedDateTime;
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, SyntaxShape, Type, Value,
    record,
};

use crate::context::Context;
use crate::format::{self, Format};
use crate::locale::StrtimeConfig;
use crate::{datetime, flags, input, locale, timezone};

/// Builds the `--list` table: each named format and `strftime` directive, its
/// text for `now`, and its description.
///
/// Control characters such as `%n` show escaped (`\n`) so the table stays
/// readable. A directive that cannot format `now` (`%Z` in a zone with no
/// abbreviation) shows `null` rather than failing the whole table.
fn format_table(config: &StrtimeConfig, now: &ZonedDateTime, span: Span) -> Value {
    let rows = format::FORMAT_LIST
        .iter()
        .map(|(name, description)| {
            let now_text = Format::parse_name(name)
                .and_then(|format| format.format(config, now))
                .map_or_else(
                    |_| Value::nothing(span),
                    |text| Value::string(escape_control(text), span),
                );
            Value::record(
                record! {
                    "format" => Value::string(*name, span),
                    "now" => now_text,
                    "description" => Value::string(*description, span),
                },
                span,
            )
        })
        .collect();
    Value::list(rows, span)
}

/// Reads the format from `-f`, or else from the first argument when that is a
/// format (`%A`, `rfc2822`), as in Nushell's `format date`. No datetime
/// contains `%` or is a format name, so the two cannot be confused.
///
/// Returns the format and the index of the first datetime argument.
///
/// # Errors
///
/// Returns a `LabeledError` if `-f` is not a format.
fn format_and_first_datetime(call: &EvaluatedCall) -> Result<(Format, usize), LabeledError> {
    if let Some(format) = flags::parsed_flag(call, "format", Format::parse_name)? {
        return Ok((format, 0));
    }
    // The `?` inside the closure returns `None` from it when the argument is not a string.
    let positional = call
        .nth(0)
        .and_then(|value| Format::parse_name(value.as_str().ok()?).ok());
    Ok(match positional {
        Some(format) => (format, 1),
        None => (Format::default(), 0),
    })
}

/// Escapes control characters (the newline from `%n`, the tab from `%t`) so a
/// table cell stays on one line. Other characters are kept as they are, such as
/// the narrow no-break space some locales put before AM and PM.
fn escape_control(text: String) -> String {
    if !text.contains(char::is_control) {
        return text;
    }
    let mut escaped = String::with_capacity(text.len() + 2);
    for character in text.chars() {
        if character.is_control() {
            escaped.extend(character.escape_default());
        } else {
            escaped.push(character);
        }
    }
    escaped
}

/// Print a datetime in a particular format.
///
/// Datetimes come from the arguments, or from the pipeline when there are none
/// (where tagged data keeps its data and has its tags formatted).
pub struct DtFormat;

impl PluginCommand for DtFormat {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt format"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .param(
                flags::completed_positional(
                    "datetimes",
                    SyntaxShape::Any,
                    "Datetimes to format (e.g. `now`, `'-1d'`, `2025-03-15T00:00Z`); read from \
                     the pipeline when omitted. Without -f, a first argument that is a format \
                     (`%A`, `rfc2822`) is the format, as in `format date`",
                    datetime::KEYWORDS,
                )
                .rest(),
            )
            .param(flags::completed_flag(
                "format",
                Some('f'),
                SyntaxShape::String,
                "Print datetimes in this format: rfc9557 (default), rfc3339, rfc2822, rfc9110 \
                 or a strftime-style string such as '%Y-%m-%d %H:%M:%S %Z'",
                format::PRINT_COMPLETIONS,
            ))
            .param(flags::completed_flag(
                "time-zone",
                Some('z'),
                SyntaxShape::String,
                "Convert each datetime to this time zone before formatting, so `%Z`, `%Q` and \
                 rfc9557 show its name (Nushell dates only keep an offset)",
                timezone::completions(),
            ))
            .switch(
                "list",
                "List every named format and strftime directive with its text now, instead of \
                 formatting",
                Some('l'),
            )
            .param(input::columns_flag())
            .input_output_types(input::map_types(&[Type::Date], Type::String))
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Print datetimes in a particular format"
    }

    fn extra_description(&self) -> &str {
        "Formats: rfc9557 `2025-03-15T10:23:00-04:00[America/New_York]` (default), rfc3339 \
         `2025-03-15T10:23:00-04:00`, rfc2822 `Sat, 15 Mar 2025 10:23:00 -0400`, rfc9110 \
         `Sat, 15 Mar 2025 14:23:00 GMT`, or a strftime-style string (any string containing `%`). \
         The format goes in -f, or first among the arguments as in `format date`. \
         `dt format --list` shows every format and directive with its text now (in the -z \
         time zone when given). Directives take padding flags `_`, `-`, `0`, `^`, `#` and \
         widths such as %3f. The locale directives %c, %x, %X and %r \
         use the same locale as Nushell's `format date`: `$env.LC_ALL`, then `$env.LC_TIME`, \
         then `$env.LANG`, then the system locale."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec![
            "date", "time", "format", "strftime", "print", "rfc3339", "rfc2822",
        ]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::string(text, Span::unknown());
        vec![
            Example {
                example: "dt format -f '%B %d, %Y' '2025-03-15T10:23:00-04:00[America/New_York]'",
                description: "Format a datetime as a date with the month written out",
                result: Some(text("March 15, 2025")),
            },
            Example {
                example: "dt format -f rfc2822 '2025-03-15T14:23:00Z' '2025-07-04T16:00:00Z'",
                description: "Format several datetimes as RFC 2822 timestamps",
                result: Some(Value::test_list(vec![
                    text("Sat, 15 Mar 2025 14:23:00 +0000"),
                    text("Fri, 4 Jul 2025 16:00:00 +0000"),
                ])),
            },
            Example {
                example: "'07/09/24' | dt format %A",
                description: "Give the format as the first argument, as in `format date`",
                result: Some(text("Tuesday")),
            },
            Example {
                example: "dt format rfc2822 '2025-03-15T14:23:00Z'",
                description: "Give a named format first, then the datetimes",
                result: Some(text("Sat, 15 Mar 2025 14:23:00 +0000")),
            },
            Example {
                example: "dt format -f rfc9557 '2025-03-15'",
                description: "Print the first instant of a date in the system time zone",
                result: Some(text("2025-03-15T00:00:00-04:00[America/New_York]")),
            },
            Example {
                example: "dt format -f '%A %Y-%m-%d %H:%M:%S %:z %Z %Q' '2025-03-15T10:23:00-04:00[America/New_York]'",
                description: "Show the weekday, offset, abbreviation and time zone name",
                result: Some(text(
                    "Saturday 2025-03-15 10:23:00 -04:00 EDT America/New_York",
                )),
            },
            Example {
                example: "'2025-03-15T10:23:00-04:00[America/New_York]' | dt format -z Asia/Kolkata -f '%Y-%m-%d %H:%M %Z'",
                description: "Format a datetime in another time zone, with its abbreviation",
                result: Some(text("2025-03-15 19:53 IST")),
            },
            Example {
                example: "{tags: [{value: '2025-03-15T14:23:00Z', range: [4, 24]}], data: 'at 2025-03-15T14:23:00Z'} | dt format -f '%s'",
                description: "Format the datetimes tagged in data as Unix timestamps",
                result: Some(Value::test_record(nu_protocol::record! {
                    "tags" => Value::test_list(vec![Value::test_record(nu_protocol::record! {
                        "value" => text("1742048580"),
                        "range" => Value::test_list(vec![Value::test_int(4), Value::test_int(24)]),
                    })]),
                    "data" => text("at 2025-03-15T14:23:00Z"),
                })),
            },
            Example {
                example: "dt format --list",
                description: "List every format and directive with its text now",
                result: None,
            },
            Example {
                example: "dt format --list -z Asia/Tokyo | where format =~ 'z|Q|Z'",
                description: "See the time zone directives for another zone",
                result: None,
            },
            Example {
                example: "with-env {LC_ALL: de_DE} { dt format -f '%c' now }",
                description: "Format the current time in a locale",
                result: None,
            },
            Example {
                example: "[[file changed]; [a.txt '2025-03-15T14:23:00Z']] | dt format -f '%Y-%m-%d' --columns [changed]",
                description: "Format a table column, e.g. the `modified` column of `ls`",
                result: Some(Value::test_list(vec![Value::test_record(
                    nu_protocol::record! { "file" => Value::test_string("a.txt"), "changed" => Value::test_string("2025-03-15") },
                )])),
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
        let context = Context::from_engine(engine, call.head)?;
        let (format, first_datetime) = format_and_first_datetime(call)?;
        let locale = locale::from_env(engine, call.head)?;
        let time_zone = match call.get_flag::<Value>("time-zone")? {
            Some(value) => Some(timezone::from_value(&value, &context)?),
            None => None,
        };
        let head = call.head;
        if call.has_flag("list")? {
            let now = match &time_zone {
                Some(time_zone) => context.now().with_time_zone(time_zone.clone()),
                None => context.now().clone(),
            };
            let table =
                locale::with_strtime_config(&locale, |config| format_table(config, &now, head))
                    .map_err(|e| datetime::invalid("locale", e, head))?;
            return Ok(PipelineData::value(table, None));
        }
        input::datetimes(call, input, first_datetime, &context)?
            .try_map(move |datetime| {
                let datetime = match &time_zone {
                    Some(time_zone) => datetime.with_time_zone(time_zone.clone()),
                    None => datetime,
                };
                locale::with_strtime_config(&locale, |config| format.format(config, &datetime))
                    // The outer error is building the locale, the inner one formatting.
                    .and_then(|formatted| formatted)
                    .map_err(|e| datetime::invalid("datetime format", e, head))
            })
            .into_pipeline(head, engine.signals(), move |formatted| {
                Value::string(formatted, head)
            })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use nu_protocol::IntoSpanned;

    use super::*;
    use crate::locale::Locale;

    #[test]
    fn a_first_argument_that_is_a_format_is_the_format() {
        let span = Span::test_data();
        let read = |call: EvaluatedCall| format_and_first_datetime(&call).expect("valid format");
        let strftime = Format::Strtime("%A".to_string());
        assert_eq!(
            read(EvaluatedCall::new(span).with_positional(Value::test_string("%A"))),
            (strftime.clone(), 1)
        );
        assert_eq!(
            read(EvaluatedCall::new(span).with_positional(Value::test_string("rfc2822"))),
            (Format::Rfc2822, 1)
        );
        assert_eq!(
            read(EvaluatedCall::new(span).with_positional(Value::test_string("2025-03-15"))),
            (Format::default(), 0)
        );
        assert_eq!(read(EvaluatedCall::new(span)), (Format::default(), 0));
        let with_flag = EvaluatedCall::new(span)
            .with_named("format".into_spanned(span), Value::test_string("%A"))
            .with_positional(Value::test_string("rfc2822"));
        assert_eq!(read(with_flag), (strftime, 0), "-f wins over arguments");
    }

    #[test]
    fn only_control_characters_are_escaped() {
        assert_eq!(escape_control("a\nb\tc".to_string()), "a\\nb\\tc");
        assert_eq!(
            escape_control("12:31\u{202f}PM".to_string()),
            "12:31\u{202f}PM"
        );
        assert_eq!(escape_control("Sa., 28.11.".to_string()), "Sa., 28.11.");
    }

    #[test]
    fn format_table_formats_every_entry_once() {
        let now: ZonedDateTime = "2025-03-15T10:23:00.5-04:00[America/New_York]"
            .parse()
            .expect("valid datetime");
        let table = locale::with_strtime_config(&Locale::unknown(), |config| {
            format_table(config, &now, Span::test_data())
        })
        .expect("root locale");
        let Value::List { vals: rows, .. } = table else {
            panic!("--list gives a list");
        };
        assert_eq!(rows.len(), format::FORMAT_LIST.len());
        let mut seen = HashSet::new();
        for row in &rows {
            let name = row.get_data_by_key("format").expect("format column");
            let name = name.as_str().expect("format name").to_string();
            assert!(seen.insert(name.clone()), "{name} is listed twice");
            let now_text = row.get_data_by_key("now").expect("now column");
            assert!(now_text.as_str().is_ok(), "{name} failed to format");
        }
        let now_of = |name: &str| {
            rows.iter()
                .find(|row| row.get_data_by_key("format") == Some(Value::test_string(name)))
                .and_then(|row| row.get_data_by_key("now"))
                .expect("row for format")
        };
        assert_eq!(now_of("%q"), Value::test_string("1"));
        assert_eq!(now_of("%.f"), Value::test_string(".5"));
        assert_eq!(now_of("%n"), Value::test_string("\\n"));
        assert_eq!(now_of("%Q"), Value::test_string("America/New_York"));
        assert_eq!(
            now_of("rfc9557"),
            Value::test_string("2025-03-15T10:23:00.5-04:00[America/New_York]")
        );
    }
}
