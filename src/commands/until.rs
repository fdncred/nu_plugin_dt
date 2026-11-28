//! `dt until`: the span from a relative datetime to datetimes, ported
//! from bttf's `cmd/span/until.rs` (MIT OR Unlicense).

use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{Example, LabeledError, PipelineData, Signature, Value};

use super::since::{self, Direction};
use crate::span;

/// Calculate a span until some datetime.
///
/// The span runs from the `--relative` datetime (default: now) to each
/// datetime, so a datetime in the future gives a positive span.
pub struct DtUntil;

impl PluginCommand for DtUntil {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt until"
    }

    fn signature(&self) -> Signature {
        since::signature(
            self.name(),
            "Datetimes to measure the duration until; read from the pipeline when omitted",
        )
    }

    fn description(&self) -> &str {
        "Calculate the duration until some datetime"
    }

    fn extra_description(&self) -> &str {
        "By default, the largest non-zero units of the duration returned are hours, which makes \
         the operation reversible: adding the duration to the relative datetime gives back the \
         datetime. Use -l/--largest to get calendar units, which are computed relative to \
         -r/--relative (default: now). This is `dt since` with the result negated. \
         Datetimes may be given as arguments (flexible formats such as `2025-06-30` or \
         `next friday`, quoted so Nushell does not read a bare date as UTC midnight) or piped \
         in (RFC 9557, RFC 3339 or RFC 2822 strings, plain dates and datetimes such as \
         `2025-01-01` in the system time zone, Nushell dates, or tagged data). \
         Durations of hours and smaller units come out as Nushell durations; durations with years, \
         months, weeks or days, which vary in length, come out as text in the friendly format."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec![
            "remaining",
            "countdown",
            "duration",
            "difference",
            "between",
        ]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "dt until -r '2025-03-15T10:23:00-04:00[America/New_York]' '2038-01-19T03:14:08Z'",
                description: "Time left until a signed 32-bit Unix timestamp overflows",
                result: Some(span::example("112620h 51m 8s")),
            },
            Example {
                example: "dt until -r '2025-03-15T10:23:00-04:00[America/New_York]' '2038-01-19T03:14:08Z' | dt duration-round -l year -s day -r '2025-03-15T10:23:00-04:00[America/New_York]'",
                description: "Round it to something more meaningful to a human",
                result: Some(span::example("12y 10mo 3d")),
            },
            Example {
                example: "dt until -r '2024-04-30' '2024-05-31'",
                description: "Hours by default keep the duration reversible",
                result: Some(span::example("744h")),
            },
            Example {
                example: "dt until -l month -r '2024-05-31' '2024-04-30'",
                description: "Calendar units are no longer reversible (2024-04-30 plus 1mo is 2024-05-30)",
                result: Some(span::example("1mo ago")),
            },
            Example {
                example: "dt until -l year -r '2025-01-01' '2025-06-30' '2026-01-01'",
                description: "Measure until several datetimes at once",
                result: Some(Value::test_list(vec![
                    span::example("5mo 29d"),
                    span::example("1y"),
                ])),
            },
            Example {
                example: "dt until 2026-12-25 -l day -r '2026-11-28T10:00:00-06:00[America/Chicago]'",
                description: "Days count in the reference's time zone; a bare date literal is UTC midnight",
                result: Some(Value::test_string("26d 8h")),
            },
            Example {
                example: "dt until 'next friday' | dt duration-round -s day",
                description: "Days left until next Friday",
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
        since::run(Direction::Until, engine, call, input)
    }
}
