//! `dt in`: convert datetimes to a time zone, ported from bttf's
//! `cmd/time/inn.rs` (MIT OR Unlicense).

use jiff::ZonedDateTime;
use jiff::tz::TimeZone;
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, SyntaxShape, Type, Value,
};

use crate::context::Context;
use crate::format::{self, Format};
use crate::{datetime, flags, input, locale, timezone};

/// Convert a datetime to be in a particular time zone.
///
/// The first argument is either one time zone, followed by the datetimes to
/// convert into it, or one datetime, followed by the time zones to convert it
/// into. The remaining values come from the pipeline when no further arguments
/// are given, and may be tagged data.
pub struct DtIn;

/// The first argument of `dt in`, which decides how the rest are read.
enum DateTimeOrTimeZone {
    DateTime(ZonedDateTime),
    TimeZone(TimeZone),
}

impl PluginCommand for DtIn {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt in"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .param(
                flags::completed_positional(
                    "datetime-or-time-zone",
                    SyntaxShape::Any,
                    "A time zone (e.g. `Australia/Sydney`, `+11:00`, `system`) to convert the \
                     datetimes into, or a datetime to convert into the time zones",
                    timezone::datetime_or_zone_completions(),
                )
                .required(),
            )
            .param(
                flags::completed_positional(
                    "values",
                    SyntaxShape::Any,
                    "Datetimes to convert (after a time zone) or time zones to convert into \
                     (after a datetime); read from the pipeline when omitted",
                    timezone::datetime_or_zone_completions(),
                )
                .rest(),
            )
            .param(input::columns_flag())
            .param(flags::completed_flag(
                "format",
                Some('f'),
                SyntaxShape::String,
                "Format each converted datetime as text, like `dt format -f`, while its time \
                 zone name is still known (Nushell dates only keep an offset)",
                format::PRINT_COMPLETIONS,
            ))
            .input_output_types(input::map_types(&[Type::Date], Type::Any))
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Convert datetimes into a time zone, or a datetime into several time zones"
    }

    fn extra_description(&self) -> &str {
        "Time zones may be IANA identifiers (`America/New_York`), fixed offsets (`-05:00`), \
         POSIX TZ rules (`EST5EDT,M3.2.0,M11.1.0`) or `system` (the system time zone, which \
         `$env.TZ` overrides). Results are Nushell dates, which keep the instant and the new \
         offset but not the zone's name; for text that names the zone (`%Z`, `%Q`, rfc9557), \
         format with `dt format -z <zone>`."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["timezone", "tz", "convert", "zone", "offset"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::string(text, Span::unknown());
        let date = datetime::example;
        vec![
            Example {
                example: "dt in Pacific/Honolulu '2025-03-29T12:33:00-04:00[America/New_York]'",
                description: "Print a New York datetime in Hawaii",
                result: Some(date("2025-03-29T06:33:00-10:00[Pacific/Honolulu]")),
            },
            Example {
                example: "dt in '2025-03-29T12:33:00-04:00[America/New_York]' Pacific/Honolulu Israel Asia/Kolkata -f rfc9557",
                description: "Give a datetime first to see it in several time zones, as text naming each zone",
                result: Some(Value::test_list(vec![
                    text("2025-03-29T06:33:00-10:00[Pacific/Honolulu]"),
                    text("2025-03-29T19:33:00+03:00[Israel]"),
                    text("2025-03-29T22:03:00+05:30[Asia/Kolkata]"),
                ])),
            },
            Example {
                example: "['2025-03-29T16:33:00Z' '2025-12-01T00:00:00Z'] | dt in America/New_York -f rfc9557",
                description: "Convert piped datetimes, following daylight saving time",
                result: Some(Value::test_list(vec![
                    text("2025-03-29T12:33:00-04:00[America/New_York]"),
                    text("2025-11-30T19:00:00-05:00[America/New_York]"),
                ])),
            },
            Example {
                example: "dt in '-05:00' '2025-03-29T12:33:00-04:00[America/New_York]'",
                description: "Convert to a fixed offset (quote it, or Nushell reads a leading - as a flag)",
                result: Some(date("2025-03-29T11:33:00-05:00[-05:00]")),
            },
            Example {
                example: "dt in '2025-03-29T12:33:00-04:00[America/New_York]' Asia/Kolkata Europe/London -f '%H:%M %Z'",
                description: "Format the converted times with each zone's abbreviation",
                result: Some(Value::test_list(vec![
                    Value::test_string("22:03 IST"),
                    Value::test_string("16:33 GMT"),
                ])),
            },
            Example {
                example: "{tags: [{value: '2025-03-29T16:33:00Z'}], data: 'deploy finished'} | dt in Asia/Kolkata -f rfc9557",
                description: "Convert the datetimes tagged in data, keeping the data",
                result: Some(Value::test_record(nu_protocol::record! {
                    "tags" => Value::test_list(vec![Value::test_record(nu_protocol::record! {
                        "value" => text("2025-03-29T22:03:00+05:30[Asia/Kolkata]"),
                    })]),
                    "data" => text("deploy finished"),
                })),
            },
            Example {
                example: "dt in now UTC",
                description: "Print the current time in UTC",
                result: None,
            },
            Example {
                example: "[[task due]; [ship '2025-03-15T14:23:00Z'] [demo '2025-07-01T09:00:00Z']] | dt in Asia/Tokyo --columns [due] -f rfc9557",
                description: "Convert a table column to another time zone in place",
                result: Some(Value::test_list(vec![
                    Value::test_record(
                        nu_protocol::record! { "task" => text("ship"), "due" => text("2025-03-15T23:23:00+09:00[Asia/Tokyo]") },
                    ),
                    Value::test_record(
                        nu_protocol::record! { "task" => text("demo"), "due" => text("2025-07-01T18:00:00+09:00[Asia/Tokyo]") },
                    ),
                ])),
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
        let first: Value = call.req(0)?;
        let head = call.head;
        // The locale (and its formatters) only matter when formatting.
        let format = match flags::parsed_flag(call, "format", Format::parse_name)? {
            Some(format) => Some((format, locale::from_env(engine, head)?)),
            None => None,
        };
        // Turns each converted datetime into the output value: a Nushell date, or
        // text in `--format` (formatted here, before the zone name is lost).
        let finish = move |datetime: ZonedDateTime| -> Result<Value, LabeledError> {
            let Some((format, locale)) = &format else {
                return Ok(datetime::to_value(&datetime, head));
            };
            locale::with_strtime_config(locale, |config| format.format(config, &datetime))
                .and_then(|formatted| formatted)
                .map(|formatted| Value::string(formatted, head))
                .map_err(|e| datetime::invalid("datetime format", e, head))
        };
        let converted = match datetime_or_time_zone(&first, &context)? {
            DateTimeOrTimeZone::TimeZone(time_zone) => input::datetimes(call, input, 1, &context)?
                // `TimeZone` is reference counted, so cloning it per datetime is cheap.
                .try_map(move |datetime| finish(datetime.with_time_zone(time_zone.clone()))),
            DateTimeOrTimeZone::DateTime(datetime) => input::time_zones(call, input, 1, &context)?
                .try_map(move |time_zone| finish(datetime.with_time_zone(time_zone))),
        };
        converted.into_pipeline(head, engine.signals(), |value| value)
    }
}

/// Reads the first argument as a datetime if possible, else as a time zone.
///
/// When both fail, the error shown is the one for whichever the input looks
/// more like, using bttf's heuristics.
fn datetime_or_time_zone(
    value: &Value,
    context: &Context,
) -> Result<DateTimeOrTimeZone, LabeledError> {
    let Value::String { val: text, .. } = value else {
        return datetime::from_value_flexible(value, context).map(DateTimeOrTimeZone::DateTime);
    };
    let datetime_error = match datetime::parse_flexible(text, context) {
        Ok(datetime) => return Ok(DateTimeOrTimeZone::DateTime(datetime)),
        Err(error) => error,
    };
    let time_zone_error = match timezone::parse(text, context) {
        Ok(time_zone) => return Ok(DateTimeOrTimeZone::TimeZone(time_zone)),
        Err(error) => error,
    };
    if text.is_empty() {
        return Err(LabeledError::new(
            "An empty string is neither a valid time zone nor a valid datetime",
        )
        .with_label("empty argument", value.span()));
    }
    let looks_like_time_zone = (text.contains('/') && !text.contains('['))
        || text.starts_with('+')
        || text.starts_with('-')
        || (text.starts_with(|c: char| c.is_ascii_uppercase())
            && text.chars().all(|c| c.is_ascii_alphabetic()));
    let (what, error) = if looks_like_time_zone {
        ("time zone", time_zone_error)
    } else {
        ("datetime", datetime_error)
    };
    Err(datetime::invalid(what, error, value.span()))
}
