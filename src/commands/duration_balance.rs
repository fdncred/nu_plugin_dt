//! `dt duration-balance`: change the largest unit of spans, ported from bttf's
//! `cmd/span/balance.rs` (MIT OR Unlicense).

use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, SyntaxShape, Type, Value,
};

use super::since::failed;
use crate::context::Context;
use crate::round::{self, TimeSpanBalance};
use crate::{input, span};

/// Balance spans to a largest unit, without rounding.
///
/// Balancing either collapses bigger units into smaller ones (when `--largest`
/// is smaller than the span's largest non-zero unit) or lets overflowing units
/// spill into bigger ones (when it is bigger).
pub struct DtDurationBalance;

impl PluginCommand for DtDurationBalance {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt duration-balance"
    }

    fn signature(&self) -> Signature {
        round::span_balance_flags(Signature::build(self.name()))
            .rest(
                "durations",
                SyntaxShape::Any,
                "Durations to balance (e.g. `2h30m`, `P1DT2H`, `366d`, or a Nushell duration); \
                 read from the pipeline when omitted",
            )
            .param(input::columns_flag())
            .input_output_types(input::map_types(
                &[Type::Duration],
                Type::one_of([Type::Duration, Type::String]),
            ))
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Change the largest non-zero unit in a duration"
    }

    fn extra_description(&self) -> &str {
        "The largest unit defaults to years. When a duration has calendar units, a relative \
         datetime is needed to know how long they are (months and days vary in length), which \
         is -r/--relative (default: now). This never rounds: units smaller than the result's \
         smallest are kept. `dt duration-round` does everything this does, and rounds too. \
         Quote durations such as `'2h30m'` or `'-1d'`: Nushell reads a leading `-` as a flag, and \
         reads some bare durations as its own exact durations, which balance to hours (`1wk` is \
         `168h`). \
         Without -l/--largest, durations of hours and smaller units come out as Nushell durations \
         (displayed in Nushell's own units), and durations with years, months, weeks or days, \
         which vary in length, come out as text in the friendly format. With -l/--largest, \
         durations are always text in exactly the units asked for, e.g. `638h 3m`."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["normalize", "convert", "duration", "units", "carry"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::string(text, Span::unknown());
        vec![
            Example {
                example: "dt duration-balance '2h30m10s' -l seconds",
                description: "Convert a duration to units no bigger than seconds",
                result: Some(text("9010s")),
            },
            Example {
                example: "dt duration-balance '2h30m10.123s' -l seconds",
                description: "Units smaller than the largest unit are kept",
                result: Some(text("9010s 123ms")),
            },
            Example {
                example: "dt duration-balance '366d' -r '2025-01-15'",
                description: "Let overflowing days spill into years",
                result: Some(span::example("1y 1d")),
            },
            Example {
                example: "dt duration-balance '366d' -r '2024-01-15'",
                description: "Calendar units depend on the relative date (2024 is a leap year)",
                result: Some(span::example("1y")),
            },
            Example {
                example: "dt duration-balance '1d' -l hour -r '2025-03-09T00-05[America/New_York]'",
                description: "Days depend on the time zone too (New York sprang forward that day)",
                result: Some(text("23h")),
            },
            Example {
                example: "[1day 90min] | dt duration-balance -l minute",
                description: "Balance piped Nushell durations",
                result: Some(Value::test_list(vec![text("1440m"), text("90m")])),
            },
            Example {
                example: "{tags: [{value: '36h'}], data: 'build took 36h'} | dt duration-balance -l day -r '2025-01-15'",
                description: "Balance the durations tagged in data, keeping the data",
                result: Some(Value::test_record(nu_protocol::record! {
                    "tags" => Value::test_list(vec![Value::test_record(nu_protocol::record! {
                        "value" => span::example("1d 12h"),
                    })]),
                    "data" => text("build took 36h"),
                })),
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
        let balancer = TimeSpanBalance::from_call(call, &context)?;
        input::spans(call, input, 0)?
            .try_map(move |time_span| balancer.balance(&time_span).map_err(|e| failed(e, head)))
            .into_pipeline(head, engine.signals(), move |time_span| {
                span::to_value(&time_span, keep_units, head)
            })
    }
}
