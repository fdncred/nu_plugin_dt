//! `dt round`: round datetimes, ported from bttf's `cmd/time/round.rs`
//! (MIT OR Unlicense).

use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, SyntaxShape, Type, Value,
};

use crate::context::Context;
use crate::round::{self, DateTimeRound};
use crate::{datetime, flags, input};

/// Round a datetime.
///
/// Datetimes come from the arguments, or from the pipeline when there are none.
/// Rounding is time zone aware: it happens on the datetime's own clock, follows
/// daylight saving time (a 23 hour day rounds differently than a 24 hour one),
/// and keeps the offset of the given instant inside a repeated hour.
pub struct DtRound;

impl PluginCommand for DtRound {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt round"
    }

    fn signature(&self) -> Signature {
        round::datetime_round_flags(
            Signature::build(self.name()).param(
                flags::completed_positional(
                    "datetimes",
                    SyntaxShape::Any,
                    "Datetimes to round; read from the pipeline when omitted",
                    datetime::KEYWORDS,
                )
                .rest(),
            ),
        )
        .param(input::columns_flag())
        .input_output_types(input::map_types(&[Type::Date], Type::Date))
        .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Round datetimes to a calendar or time unit"
    }

    fn extra_description(&self) -> &str {
        "`--smallest` defaults to nanosecond (no rounding) and `--mode` to half-expand, which \
         rounds half away from zero as taught in school. The increment must divide the next \
         larger unit evenly. As an extension of bttf (which stops at days), `--smallest week`, \
         `month` and `year` round to the nearest Monday, first of the month or January 1st."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["date", "time", "round", "truncate", "nearest", "snap"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let date = datetime::example;
        vec![
            Example {
                example: "dt round -s day '2025-03-05T12:01'",
                description: "Round a datetime in the system time zone to the nearest day",
                result: Some(date("2025-03-06T00:00:00-05:00[America/New_York]")),
            },
            Example {
                example: "dt round -s day -m trunc '2025-03-05T12:01'",
                description: "Round down to the start of the day by truncating",
                result: Some(date("2025-03-05T00:00:00-05:00[America/New_York]")),
            },
            Example {
                example: "dt round -s minute -i 30 '2025-03-05T12:15'",
                description: "Round to the nearest half-hour",
                result: Some(date("2025-03-05T12:30:00-05:00[America/New_York]")),
            },
            Example {
                example: "dt round -s day '2025-03-09T12:15[America/New_York]'",
                description: "2025-03-09 was only 23 hours long in New York, so 12:15 rounds down",
                result: Some(date("2025-03-09T00:00:00-05:00[America/New_York]")),
            },
            Example {
                example: "dt round -s minute -i 30 '2025-11-02T01:29-04[America/New_York]' '2025-11-02T01:29-05[America/New_York]' | dt format -z America/New_York",
                description: "Round within the repeated 1am hour, keeping each instant's offset",
                result: Some(Value::test_list(vec![
                    Value::test_string("2025-11-02T01:30:00-04:00[America/New_York]"),
                    Value::test_string("2025-11-02T01:30:00-05:00[America/New_York]"),
                ])),
            },
            Example {
                example: "['2025-02-15T12:00:00Z' '2025-07-03T00:00:00Z'] | dt round -s month -m floor | dt format -f rfc3339",
                description: "Round piped datetimes down to the start of the month (an extension of bttf)",
                result: Some(Value::test_list(vec![
                    Value::test_string("2025-02-01T00:00:00+00:00"),
                    Value::test_string("2025-07-01T00:00:00+00:00"),
                ])),
            },
            Example {
                example: "[[id at]; [1 '2025-03-05T12:44:00Z'] [2 '2025-03-05T13:16:00Z']] | dt round -s hour --columns [at] | dt format -f rfc3339 --columns [at]",
                description: "Round a table column to the nearest hour",
                result: Some(Value::test_list(vec![
                    Value::test_record(
                        nu_protocol::record! { "id" => Value::test_int(1), "at" => Value::test_string("2025-03-05T13:00:00+00:00") },
                    ),
                    Value::test_record(
                        nu_protocol::record! { "id" => Value::test_int(2), "at" => Value::test_string("2025-03-05T13:00:00+00:00") },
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
        let rounder = DateTimeRound::from_call(call)?;
        let head = call.head;
        input::datetimes(call, input, 0, &context)?
            .try_map(move |datetime| {
                rounder
                    .round(&datetime)
                    .map_err(|e| datetime::invalid(&format!("rounding of {datetime}"), e, head))
            })
            .into_pipeline(head, engine.signals(), move |rounded| {
                datetime::to_value(&rounded, head)
            })
    }
}
