//! `dt since`: the span from datetimes to a relative datetime, ported
//! from bttf's `cmd/span/since.rs` (MIT OR Unlicense).
//!
//! `dt until` is the same computation in the other direction, so the
//! shared signature and implementation live here and are reused by it.

use anyhow::Context as _;
use jiff::{Unit, ZonedDateTime};
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, SyntaxShape, Type, Value,
};

use crate::context::Context;
use crate::{datetime, flags, input, round, span};

/// Calculate a span since some datetime.
///
/// The span runs from each datetime to the `--relative` datetime (default:
/// now), so a datetime in the past gives a positive span.
pub struct DtSince;

/// Which way a span between the relative datetime and a datetime is measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    /// From the datetime to the relative datetime (`span-since`).
    Since,
    /// From the relative datetime to the datetime (`span-until`).
    Until,
}

impl Direction {
    /// Computes the span between `relative` and `datetime` with units up to
    /// `largest`, counting calendar units in `relative`'s time zone.
    ///
    /// # Errors
    ///
    /// Returns an error if the span cannot be computed, e.g. it is out of range.
    fn measure(
        self,
        relative: &ZonedDateTime,
        largest: Unit,
        datetime: &ZonedDateTime,
    ) -> anyhow::Result<jiff::Span> {
        let datetime = &datetime::in_zone_of(datetime, relative);
        // A `(unit, &datetime)` tuple converts into Jiff's difference options.
        let difference = match self {
            Direction::Since => relative.since((largest, datetime)),
            Direction::Until => relative.until((largest, datetime)),
        };
        difference.with_context(|| format!("failed to find duration relative to {datetime}"))
    }
}

/// Builds the signature shared by `span-since` and `span-until`.
pub(super) fn signature(name: &str, datetimes_description: &str) -> Signature {
    Signature::build(name)
        .param(
            flags::completed_positional(
                "datetimes",
                SyntaxShape::Any,
                datetimes_description,
                datetime::KEYWORDS,
            )
            .rest(),
        )
        .param(flags::completed_flag(
            "relative",
            Some('r'),
            SyntaxShape::Any,
            "The datetime the durations are measured from or to (default: now)",
            datetime::KEYWORDS,
        ))
        .param(flags::completed_flag(
            "largest",
            Some('l'),
            SyntaxShape::String,
            "Set the largest calendar or time unit (default: hour)",
            flags::UNITS,
        ))
        .param(input::columns_flag())
        .input_output_types(input::map_types(
            &[Type::Date],
            Type::one_of([Type::Duration, Type::String]),
        ))
        .category(Category::Date)
}

/// Runs `span-since` or `span-until` over the datetimes from the arguments or pipeline.
///
/// # Errors
///
/// Returns a `LabeledError` if a flag or datetime is invalid, or a span cannot
/// be computed.
pub(super) fn run(
    direction: Direction,
    engine: &EngineInterface,
    call: &EvaluatedCall,
    input: PipelineData,
) -> Result<PipelineData, LabeledError> {
    let head = call.head;
    let keep_units = span::units_chosen(call);
    let context = Context::from_engine(engine, head)?;
    let relative = round::relative_flag(call, &context)?;
    // Hours by default keep the result reversible with `dt add`.
    let largest = flags::unit_flag(call, "largest")?.unwrap_or(Unit::Hour);
    input::datetimes(call, input, 0, &context)?
        .try_map(move |datetime| {
            direction
                .measure(&relative, largest, &datetime)
                .map_err(|e| failed(e, head))
        })
        .into_pipeline(head, engine.signals(), move |time_span| {
            span::to_value(&time_span, keep_units, head)
        })
}

/// Builds the error for a span that could not be computed.
pub(super) fn failed(error: anyhow::Error, head: Span) -> LabeledError {
    // `{:#}` prints an anyhow error together with the chain of its causes.
    LabeledError::new(format!("{error:#}")).with_label("failed here", head)
}

impl PluginCommand for DtSince {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt since"
    }

    fn signature(&self) -> Signature {
        signature(
            self.name(),
            "Datetimes to measure the duration since; read from the pipeline when omitted",
        )
    }

    fn description(&self) -> &str {
        "Calculate the duration since some datetime"
    }

    fn extra_description(&self) -> &str {
        "By default, the largest non-zero units of the duration returned are hours, which makes \
         the operation reversible: adding the duration to the datetime gives back the relative \
         datetime. Use -l/--largest to get calendar units, which are computed relative to \
         -r/--relative (default: now). This is `dt until` with the result negated. \
         Datetimes may be given as arguments (flexible formats such as `2025-01-01` or \
         `1 week ago`, quoted so Nushell does not read a bare date as UTC midnight) or piped \
         in (RFC 9557, RFC 3339 or RFC 2822 strings, plain dates and datetimes such as \
         `2025-01-01` in the system time zone, Nushell dates, or tagged data). \
         Without -l/--largest, durations of hours and smaller units come out as Nushell durations \
         (displayed in Nushell's own units), and durations with years, months, weeks or days, \
         which vary in length, come out as text in the friendly format. With -l/--largest, \
         durations are always text in exactly the units asked for, e.g. `638h 3m`."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["elapsed", "ago", "duration", "difference", "between"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::string(text, Span::unknown());
        vec![
            Example {
                example: "dt since -r '2025-03-15T10:23:00-04:00[America/New_York]' '2019-02-03T22:30-05[America/New_York]'",
                description: "Time elapsed since the New England Patriots' 2019 Super Bowl win",
                result: Some(span::example("53554h 53m")),
            },
            Example {
                example: "dt since -l year -r '2025-03-15T10:23:00-04:00[America/New_York]' '2019-02-03T22:30-05[America/New_York]'",
                description: "Ask for calendar units up to years",
                result: Some(span::example("6y 1mo 11d 11h 53m")),
            },
            Example {
                example: "dt since -r '2024-04-30' '2024-05-31' '2024-03-31'",
                description: "Measure several datetimes; hours keep the durations reversible",
                result: Some(Value::test_list(vec![
                    span::example("744h ago"),
                    span::example("720h"),
                ])),
            },
            Example {
                example: "dt since -l month -r '2024-05-31' '2024-04-30'",
                description: "Calendar units are no longer reversible (2024-04-30 plus 1mo is 2024-05-30)",
                result: Some(span::example("1mo")),
            },
            Example {
                example: "['2025-01-01T00:00:00Z' '2025-02-01T00:00:00Z'] | dt since -l day -r '2025-03-01T00:00:00Z'",
                description: "Measure piped datetimes",
                result: Some(Value::test_list(vec![
                    span::example("59d"),
                    span::example("28d"),
                ])),
            },
            Example {
                example: "{tags: [{value: '2025-03-14T10:23:00-04:00'}], data: 'last deploy'} | dt since -r '2025-03-15T10:23:00-04:00'",
                description: "Replace tagged datetimes with the duration since each one",
                result: Some(Value::test_record(nu_protocol::record! {
                    "tags" => Value::test_list(vec![Value::test_record(nu_protocol::record! {
                        "value" => span::example("24h"),
                    })]),
                    "data" => text("last deploy"),
                })),
            },
            Example {
                example: "dt since '2025-01-01'",
                description: "Time elapsed since the start of 2025",
                result: None,
            },
            Example {
                example: "[[event at]; [deploy '2025-03-14T10:23:00-04:00']] | dt since -r '2025-03-15T10:23:00-04:00' --columns [at]",
                description: "Replace a datetime column with the duration since each value",
                result: Some(Value::test_list(vec![Value::test_record(
                    nu_protocol::record! { "event" => Value::test_string("deploy"), "at" => span::example("24h") },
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
        run(Direction::Since, engine, call, input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zoned(text: &str) -> ZonedDateTime {
        datetime::parse_strict(text).expect("valid datetime")
    }

    #[test]
    fn directions_are_negations_of_each_other() {
        let relative = zoned("2024-04-30T00:00:00-04:00[America/New_York]");
        let datetime = zoned("2024-05-31T00:00:00-04:00[America/New_York]");
        let since = Direction::Since
            .measure(&relative, Unit::Hour, &datetime)
            .expect("duration since");
        let until = Direction::Until
            .measure(&relative, Unit::Hour, &datetime)
            .expect("duration until");
        assert_eq!(span::to_string(&since), "744h ago");
        assert_eq!(span::to_string(&until), "744h");
    }

    #[test]
    fn calendar_units_respect_largest() {
        let relative = zoned("2025-02-28T00:00:00-05:00[America/New_York]");
        let datetime = zoned("2025-03-31T00:00:00-04:00[America/New_York]");
        let since = Direction::Since
            .measure(&relative, Unit::Month, &datetime)
            .expect("duration since");
        assert_eq!(span::to_string(&since), "1mo 3d ago");
    }

    #[test]
    fn calendar_units_across_time_zones_count_in_the_relative_zone() {
        let relative = zoned("2025-01-01T00:00:00-05:00[America/New_York]");
        // 2025-06-29T11:00:00-04:00 in New York.
        let datetime = zoned("2025-06-30T00:00:00+09:00[Asia/Tokyo]");
        let until = Direction::Until
            .measure(&relative, Unit::Year, &datetime)
            .expect("duration until");
        assert_eq!(span::to_string(&until), "5mo 28d 11h");
        // A fixed offset, like a Nushell date literal, works the same way.
        let utc_midnight = zoned("2026-12-25T00:00:00+00:00");
        let relative = zoned("2026-11-28T10:00:00-06:00[America/Chicago]");
        let until = Direction::Until
            .measure(&relative, Unit::Day, &utc_midnight)
            .expect("duration until");
        assert_eq!(span::to_string(&until), "26d 8h");
    }
}
