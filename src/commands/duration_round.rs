//! `dt duration-round`: round spans, ported from bttf's `cmd/span/round.rs`
//! (MIT OR Unlicense).

use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, SyntaxShape, Type, Value,
};

use super::since::failed;
use crate::context::Context;
use crate::round::{self, TimeSpanRound};
use crate::{input, span};

/// Round spans to a smallest unit, optionally balancing them up to a largest unit.
pub struct DtDurationRound;

impl PluginCommand for DtDurationRound {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt duration-round"
    }

    fn signature(&self) -> Signature {
        round::span_round_flags(Signature::build(self.name()))
            .rest(
                "durations",
                SyntaxShape::Any,
                "Durations to round (e.g. `2h30m10s`, `PT2H30M`, or a Nushell duration); read from \
                 the pipeline when omitted",
            )
            .param(input::columns_flag())
            .input_output_types(input::map_types(
                &[Type::Duration],
                Type::one_of([Type::Duration, Type::String]),
            ))
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Round a duration"
    }

    fn extra_description(&self) -> &str {
        "The smallest unit defaults to nanoseconds (no rounding) and the largest unit defaults \
         to the largest non-zero unit in the duration. When a duration has calendar units, or rounds \
         to them, a relative datetime is needed to know how long they are (months and days \
         vary in length), which is -r/--relative (default: now). Rounding is time zone aware: \
         a day is 23 hours long when daylight saving time begins. \
         Quote durations such as `'2h30m'` or `'-1d'`: Nushell reads a leading `-` as a flag, and \
         reads some bare durations as its own exact durations, which balance to hours (`1wk` is \
         `168h`). \
         Without -l/--largest, durations of hours and smaller units come out as Nushell durations \
         (displayed in Nushell's own units), and durations with years, months, weeks or days, \
         which vary in length, come out as text in the friendly format. With -l/--largest, \
         durations are always text in exactly the units asked for, e.g. `638h 3m`."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["truncate", "nearest", "duration", "precision", "balance"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "dt duration-round '2h30m10s' -s minute",
                description: "Round a duration to the nearest minute",
                result: Some(span::example("2h 30m")),
            },
            Example {
                example: "dt duration-round '2h30m10s' -s minute -m expand",
                description: "Use a different rounding mode",
                result: Some(span::example("2h 31m")),
            },
            Example {
                example: "dt duration-round '2h37m' -s minute -i 15",
                description: "Round to the nearest quarter hour",
                result: Some(span::example("2h 30m")),
            },
            Example {
                example: "dt duration-round '4000h' -l year -s day -r '2025-01-01'",
                description: "Balance up to years and round to days in one go",
                result: Some(span::example("5mo 16d")),
            },
            Example {
                example: "dt duration-round '11.75h' -s day -r '2025-03-10[America/New_York]'",
                description: "Most days are 24 hours, so 11.75 hours rounds down to zero days",
                result: Some(span::example("0s")),
            },
            Example {
                example: "dt duration-round '11.75h' -s day -r '2025-03-09[America/New_York]'",
                description: "But 2025-03-09 in New York was 23 hours long, so it rounds up",
                result: Some(span::example("1d")),
            },
            Example {
                example: "[90sec 150sec] | dt duration-round -s minute -m trunc",
                description: "Truncate piped Nushell durations to whole minutes",
                result: Some(Value::test_list(vec![
                    span::example("1m"),
                    span::example("2m"),
                ])),
            },
            Example {
                example: "dt since '2025-03-01' | dt duration-round -s minute -l year",
                description: "Make the duration since a date friendlier",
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
        let keep_units = span::units_chosen(call);
        let context = Context::from_engine(engine, head)?;
        let rounder = TimeSpanRound::from_call(call, &context)?;
        input::spans(call, input, 0)?
            .try_map(move |time_span| rounder.round(&time_span).map_err(|e| failed(e, head)))
            .into_pipeline(head, engine.signals(), move |time_span| {
                span::to_value(&time_span, keep_units, head)
            })
    }
}
