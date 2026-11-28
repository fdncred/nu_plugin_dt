//! `dt duration-iso8601`: format spans as ISO 8601 durations, ported from bttf's
//! `cmd/span/iso8601.rs` (MIT OR Unlicense).

use jiff::fmt::temporal::SpanPrinter;
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, SyntaxShape, Type, Value,
};

use crate::input;

/// Format spans as ISO 8601 durations, such as `P1Y2M3DT4H5M6S`.
pub struct DtDurationIso8601;

impl PluginCommand for DtDurationIso8601 {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt duration-iso8601"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .rest(
                "durations",
                SyntaxShape::Any,
                "Durations to format (e.g. `75y5mo22d`, `1 hour ago`, or a Nushell duration); read \
                 from the pipeline when omitted",
            )
            .switch(
                "lowercase",
                "Use lowercase unit designators instead of uppercase (a non-standard extension)",
                Some('l'),
            )
            .param(input::columns_flag())
            .input_output_types(input::map_types(&[Type::Duration], Type::String))
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Format a duration as ISO 8601 text, e.g. `PT1H30M`"
    }

    fn extra_description(&self) -> &str {
        "Weeks may be combined with other units, which Temporal's extension of ISO 8601 allows \
         but strict ISO 8601 does not; use `dt duration-balance` or `dt duration-round` to remove \
         weeks first if needed. ISO 8601 durations have no units below seconds, so smaller \
         units become fractional seconds. Use `dt duration-format` for the friendly format. \
         Quote durations such as `'2h30m'` or `'-1d'`: Nushell reads a leading `-` as a flag, and \
         reads some bare durations as its own exact durations, which balance to hours (`1wk` is \
         `168h`)."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["iso", "8601", "duration", "temporal", "format"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::string(text, Span::unknown());
        vec![
            Example {
                example: "dt duration-iso8601 '75y5mo22d5h30m12s'",
                description: "Format a duration as an ISO 8601 duration",
                result: Some(text("P75Y5M22DT5H30M12S")),
            },
            Example {
                example: "dt duration-iso8601 -l '75y5mo22d5h30m12s'",
                description: "Use lowercase unit designators for readability",
                result: Some(text("P75y5m22dT5h30m12s")),
            },
            Example {
                example: "dt duration-iso8601 '123ms456us789ns'",
                description: "Units below seconds become fractional seconds",
                result: Some(text("PT0.123456789S")),
            },
            Example {
                example: "dt duration-iso8601 '2000ms' '1 week, 2 days ago'",
                description: "Format several durations; how the duration was expressed is not always kept",
                result: Some(Value::test_list(vec![text("PT2S"), text("-P1W2D")])),
            },
            Example {
                example: "[90min 1day] | dt duration-iso8601",
                description: "Format piped Nushell durations",
                result: Some(Value::test_list(vec![text("PT1H30M"), text("PT24H")])),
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
        let printer = SpanPrinter::new().lowercase(call.has_flag("lowercase")?);
        input::spans(call, input, 0)?.into_pipeline(head, engine.signals(), move |time_span| {
            Value::string(printer.span_to_string(&time_span), head)
        })
    }
}
