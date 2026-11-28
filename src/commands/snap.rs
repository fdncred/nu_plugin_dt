//! Calendar and time unit boundary command implementations.
//!
//! This module provides `dt start-of` and `dt end-of`, which snap
//! datetimes to the first or last instant of a unit such as a month or an hour,
//! and `dt snap`, which does either depending on its `--end` switch. Ported
//! from bttf's `cmd/time/of.rs` and the `Of` flag type (MIT OR Unlicense).

use jiff::ZonedDateTime;
use jiff::civil::Weekday;
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, Spanned, SyntaxShape, Type,
    Value,
};

use crate::context::Context;
use crate::{datetime, flags, input};

/// The units accepted by the boundary commands, for help text and errors.
const UNIT_NAMES: &str =
    "year, month, week-sunday, week-monday, day, hour, minute, second, millisecond, microsecond";

/// The same units, offered as completions.
const UNIT_COMPLETIONS: &[&str] = &[
    "year",
    "month",
    "week-sunday",
    "week-monday",
    "day",
    "hour",
    "minute",
    "second",
    "millisecond",
    "microsecond",
];

/// A calendar or time unit whose start or end can be found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoundaryUnit {
    Year,
    Month,
    /// A week running from Sunday to Saturday.
    WeekSunday,
    /// A week running from Monday to Sunday.
    WeekMonday,
    Day,
    Hour,
    Minute,
    Second,
    Millisecond,
    Microsecond,
}

impl BoundaryUnit {
    /// Parses a unit name, accepting the same spellings as bttf (case-insensitive).
    fn parse(name: &str, span: Span) -> Result<Self, LabeledError> {
        let unit = match name.to_lowercase().as_str() {
            "years" | "year" | "yrs" | "yr" | "y" => Self::Year,
            "months" | "month" | "mos" | "mo" => Self::Month,
            "week-sunday" | "wk-sunday" | "w-sunday" => Self::WeekSunday,
            "week-monday" | "wk-monday" | "w-monday" => Self::WeekMonday,
            "days" | "day" | "d" => Self::Day,
            "hours" | "hour" | "hrs" | "hr" | "h" => Self::Hour,
            "minutes" | "minute" | "mins" | "min" | "m" => Self::Minute,
            "seconds" | "second" | "secs" | "sec" | "s" => Self::Second,
            "milliseconds" | "millisecond" | "millis" | "milli" | "msecs" | "msec" | "ms" => {
                Self::Millisecond
            }
            "microseconds" | "microsecond" | "micros" | "micro" | "usecs" | "µsecs" | "usec"
            | "µsec" | "us" | "µs" => Self::Microsecond,
            _ => {
                return Err(LabeledError::new(format!(
                    "Invalid unit '{name}'. Supported units: {UNIT_NAMES}"
                ))
                .with_label("invalid unit", span));
            }
        };
        Ok(unit)
    }

    /// Returns the first instant of the unit containing `datetime`.
    fn start(self, datetime: &ZonedDateTime) -> Result<ZonedDateTime, jiff::Error> {
        match self {
            Self::Year => datetime.first_of_year()?.start_of_day(),
            Self::Month => datetime.first_of_month()?.start_of_day(),
            // `nth_weekday(-1, ...)` finds the closest such weekday strictly before
            // the date, so searching back from tomorrow includes today itself.
            Self::WeekSunday => datetime
                .tomorrow()?
                .nth_weekday(-1, Weekday::Sunday)?
                .start_of_day(),
            Self::WeekMonday => datetime
                .tomorrow()?
                .nth_weekday(-1, Weekday::Monday)?
                .start_of_day(),
            Self::Day => datetime.start_of_day(),
            Self::Hour => datetime
                .with()
                .minute(0)
                .second(0)
                .subsec_nanosecond(0)
                .build(),
            Self::Minute => datetime.with().second(0).subsec_nanosecond(0).build(),
            Self::Second => datetime.with().subsec_nanosecond(0).build(),
            Self::Millisecond => datetime.with().microsecond(0).nanosecond(0).build(),
            Self::Microsecond => datetime.with().nanosecond(0).build(),
        }
    }

    /// Returns the last instant (to the nanosecond) of the unit containing `datetime`.
    fn end(self, datetime: &ZonedDateTime) -> Result<ZonedDateTime, jiff::Error> {
        match self {
            Self::Year => datetime.last_of_year()?.end_of_day(),
            Self::Month => datetime.last_of_month()?.end_of_day(),
            // The mirror image of `start`: search forward from yesterday so that
            // today counts when it is already the last day of the week.
            Self::WeekSunday => datetime
                .yesterday()?
                .nth_weekday(1, Weekday::Saturday)?
                .end_of_day(),
            Self::WeekMonday => datetime
                .yesterday()?
                .nth_weekday(1, Weekday::Sunday)?
                .end_of_day(),
            Self::Day => datetime.end_of_day(),
            Self::Hour => datetime
                .with()
                .minute(59)
                .second(59)
                .subsec_nanosecond(999_999_999)
                .build(),
            Self::Minute => datetime
                .with()
                .second(59)
                .subsec_nanosecond(999_999_999)
                .build(),
            Self::Second => datetime.with().subsec_nanosecond(999_999_999).build(),
            Self::Millisecond => datetime.with().microsecond(999).nanosecond(999).build(),
            Self::Microsecond => datetime.with().nanosecond(999).build(),
        }
    }
}

/// Which edge of a unit to snap to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Boundary {
    Start,
    End,
}

/// Builds the signature shared by the boundary commands.
fn boundary_signature(name: &str, edge: &str) -> Signature {
    Signature::build(name)
        .param(
            flags::completed_positional(
                "unit",
                SyntaxShape::String,
                &format!("Unit to find the {edge} of: {UNIT_NAMES}"),
                UNIT_COMPLETIONS,
            )
            .required(),
        )
        .param(
            flags::completed_positional(
                "datetimes",
                SyntaxShape::Any,
                "Datetimes to snap; read from the pipeline when omitted",
                datetime::KEYWORDS,
            )
            .rest(),
        )
        .param(input::columns_flag())
        .input_output_types(input::map_types(&[Type::Date], Type::Date))
        .category(Category::Date)
}

/// Shared implementation of the boundary commands.
///
/// Snaps every datetime (from positional arguments after the unit, or the
/// pipeline) to the given boundary of the unit, keeping its time zone.
fn snap_to_boundary(
    engine: &EngineInterface,
    call: &EvaluatedCall,
    input: PipelineData,
    boundary: Boundary,
) -> Result<PipelineData, LabeledError> {
    let context = Context::from_engine(engine, call.head)?;
    let unit_arg: Spanned<String> = call.req(0)?;
    let unit = BoundaryUnit::parse(&unit_arg.item, unit_arg.span)?;
    let head = call.head;
    input::datetimes(call, input, 1, &context)?
        .try_map(move |datetime| {
            match boundary {
                Boundary::Start => unit.start(&datetime),
                Boundary::End => unit.end(&datetime),
            }
            .map_err(|e| {
                LabeledError::new(format!("Failed to find {} boundary: {e}", unit_arg.item))
                    .with_label("calculation failed", head)
            })
        })
        .into_pipeline(head, engine.signals(), move |snapped| {
            datetime::to_value(&snapped, head)
        })
}

/// Find the first instant of a calendar or time unit.
///
/// This "snaps" datetimes to the beginning of a period such as a year, month,
/// week, day or hour. Weeks start on Sunday (`week-sunday`) or Monday
/// (`week-monday`). Time zone transitions are respected: on 2015-10-18, Sao
/// Paulo skipped the midnight hour, so that day starts at 1am.
pub struct DtStartOf;

impl PluginCommand for DtStartOf {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt start-of"
    }

    fn signature(&self) -> Signature {
        boundary_signature(self.name(), "start")
    }

    fn description(&self) -> &str {
        "Find the first instant of a calendar or time unit"
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["date", "time", "start", "beginning", "snap", "calendar"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "dt start-of week-sunday '2025-04-02T10:15-04[America/New_York]'",
                description: "Find the start of a week that begins on Sunday",
                result: Some(datetime::example(
                    "2025-03-30T00:00:00-04:00[America/New_York]",
                )),
            },
            Example {
                example: "dt start-of week-monday '2025-04-02T10:15-04[America/New_York]'",
                description: "Find the start of a week that begins on Monday",
                result: Some(datetime::example(
                    "2025-03-31T00:00:00-04:00[America/New_York]",
                )),
            },
            Example {
                example: "dt start-of day '2015-10-18T12:00[America/Sao_Paulo]'",
                description: "Find the start of a day whose midnight was skipped by daylight saving time",
                result: Some(datetime::example(
                    "2015-10-18T01:00:00-02:00[America/Sao_Paulo]",
                )),
            },
            Example {
                example: "['2025-04-02T10:15-04[America/New_York]' '2025-07-19T08:00-04[America/New_York]'] | dt start-of month",
                description: "Find the start of the month for each piped datetime",
                result: Some(Value::list(
                    vec![
                        datetime::example("2025-04-01T00:00:00-04:00[America/New_York]"),
                        datetime::example("2025-07-01T00:00:00-04:00[America/New_York]"),
                    ],
                    Span::unknown(),
                )),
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
        snap_to_boundary(engine, call, input, Boundary::Start)
    }
}

/// Find the last instant of a calendar or time unit.
///
/// This "snaps" datetimes to the end of a period such as a year, month, week,
/// day or hour. The end is the last nanosecond in the period. Weeks start on
/// Sunday (`week-sunday`) or Monday (`week-monday`).
pub struct DtEndOf;

impl PluginCommand for DtEndOf {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt end-of"
    }

    fn signature(&self) -> Signature {
        boundary_signature(self.name(), "end")
    }

    fn description(&self) -> &str {
        "Find the last instant of a calendar or time unit"
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["date", "time", "end", "last", "snap", "calendar"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "dt end-of month '2024-02-10T08:00-05[America/New_York]'",
                description: "Find the end of a month in a leap year",
                result: Some(datetime::example(
                    "2024-02-29T23:59:59.999999999-05:00[America/New_York]",
                )),
            },
            Example {
                example: "dt end-of week-sunday '2025-04-02T10:15-04[America/New_York]'",
                description: "Find the end of a week that begins on Sunday",
                result: Some(datetime::example(
                    "2025-04-05T23:59:59.999999999-04:00[America/New_York]",
                )),
            },
            Example {
                example: "dt end-of hour '2025-04-02T10:15:30-04[America/New_York]'",
                description: "Find the end of an hour",
                result: Some(datetime::example(
                    "2025-04-02T10:59:59.999999999-04:00[America/New_York]",
                )),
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
        snap_to_boundary(engine, call, input, Boundary::End)
    }
}

/// Find the first, or with `--end` the last, instant of a calendar or time unit.
///
/// This is `dt start-of` and `dt end-of` combined into one
/// command, selected with the `--end` switch.
pub struct DtSnap;

impl PluginCommand for DtSnap {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt snap"
    }

    fn signature(&self) -> Signature {
        boundary_signature(self.name(), "start (or end)").switch(
            "end",
            "Find the end of the unit instead of the start",
            Some('e'),
        )
    }

    fn description(&self) -> &str {
        "Find the start or end of a calendar or time unit for a datetime"
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["date", "time", "start", "end", "of", "unit", "calendar"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "dt snap day '2024-01-15T12:30:00Z'",
                description: "Find start of day",
                result: Some(datetime::example("2024-01-15T00:00:00Z[Etc/Unknown]")),
            },
            Example {
                example: "dt snap day '2024-01-15T12:30:00Z' --end",
                description: "Find end of day",
                result: Some(datetime::example(
                    "2024-01-15T23:59:59.999999999Z[Etc/Unknown]",
                )),
            },
            Example {
                example: "dt snap year '2024-07-04T09:00-04[America/New_York]'",
                description: "Find the start of a year",
                result: Some(datetime::example(
                    "2024-01-01T00:00:00-05:00[America/New_York]",
                )),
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
        let boundary = if call.has_flag("end")? {
            Boundary::End
        } else {
            Boundary::Start
        };
        snap_to_boundary(engine, call, input, boundary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_accept_bttf_spellings() {
        let span = Span::test_data();
        let parse = |name| BoundaryUnit::parse(name, span).ok();
        assert_eq!(parse("YRS"), Some(BoundaryUnit::Year));
        assert_eq!(parse("w-monday"), Some(BoundaryUnit::WeekMonday));
        assert_eq!(parse("wk-sunday"), Some(BoundaryUnit::WeekSunday));
        assert_eq!(parse("µsec"), Some(BoundaryUnit::Microsecond));
        assert_eq!(parse("week"), None);
    }

    #[test]
    fn week_boundaries_include_the_current_day() {
        let sunday: ZonedDateTime = "2025-03-30T12:00-04[America/New_York]"
            .parse()
            .expect("valid datetime");
        let start = BoundaryUnit::WeekSunday
            .start(&sunday)
            .expect("start of week");
        assert_eq!(
            start.to_string(),
            "2025-03-30T00:00:00-04:00[America/New_York]"
        );
        let end = BoundaryUnit::WeekMonday.end(&sunday).expect("end of week");
        assert_eq!(
            end.to_string(),
            "2025-03-30T23:59:59.999999999-04:00[America/New_York]"
        );
    }
}
