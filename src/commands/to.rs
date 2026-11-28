//! `dt to`: print datetimes in every standard format at once.

use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Record, Signature, Span, Type, Value, record,
};

use crate::context::Context;
use crate::format::Format;
use crate::locale::{self, Locale};
use crate::{datetime, input};

/// The formats `dt to` prints, as record column names and formats.
const FORMATS: [(&str, Format); 4] = [
    ("rfc9557", Format::Rfc9557),
    ("rfc3339", Format::Rfc3339),
    ("rfc2822", Format::Rfc2822),
    ("rfc9110", Format::Rfc9110),
];

/// Print datetimes in every standard format at once, as a record each.
pub struct DtTo;

impl PluginCommand for DtTo {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt to"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .rest(
                "datetimes",
                nu_protocol::SyntaxShape::Any,
                "Datetimes to print; read from the pipeline when omitted",
            )
            .param(input::columns_flag())
            .input_output_types(input::map_types(&[Type::Date], Type::record()))
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Print datetimes in every standard format at once"
    }

    fn extra_description(&self) -> &str {
        "Gives a record per datetime with RFC 9557 (which keeps the time zone name), RFC 3339, \
         RFC 2822 and RFC 9110 text. Use `dt format -f` for one format, or a strftime string."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec![
            "date", "time", "format", "rfc3339", "rfc9557", "rfc2822", "rfc9110", "iso8601",
        ]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::string(text, Span::unknown());
        vec![
            Example {
                example: "dt to '2025-03-15T10:23:00-04:00[America/New_York]'",
                description: "Print a datetime in every standard format",
                result: Some(Value::test_record(record! {
                    "rfc9557" => text("2025-03-15T10:23:00-04:00[America/New_York]"),
                    "rfc3339" => text("2025-03-15T10:23:00-04:00"),
                    "rfc2822" => text("Sat, 15 Mar 2025 10:23:00 -0400"),
                    "rfc9110" => text("Sat, 15 Mar 2025 14:23:00 GMT"),
                })),
            },
            Example {
                example: "'07/09/24' | dt to",
                description: "Read a US month-first date in the system time zone",
                result: Some(Value::test_record(record! {
                    "rfc9557" => text("2024-07-09T00:00:00-04:00[America/New_York]"),
                    "rfc3339" => text("2024-07-09T00:00:00-04:00"),
                    "rfc2822" => text("Tue, 9 Jul 2024 00:00:00 -0400"),
                    "rfc9110" => text("Tue, 09 Jul 2024 04:00:00 GMT"),
                })),
            },
            Example {
                example: "dt now | dt to",
                description: "Print the current datetime in every standard format",
                result: None,
            },
            Example {
                example: "('2025-03-15T14:23:00Z' | dt to).rfc2822",
                description: "Pick one format from the record",
                result: Some(text("Sat, 15 Mar 2025 14:23:00 +0000")),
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
        let context = Context::from_engine(engine, head)?;
        input::datetimes(call, input, 0, &context)?
            .try_map(move |datetime| {
                // None of these formats has locale directives, so the unknown
                // locale's configuration is only there to satisfy the formatter.
                locale::with_strtime_config(&Locale::unknown(), |config| {
                    FORMATS
                        .iter()
                        .map(|(name, format)| {
                            let text = format.format(config, &datetime)?;
                            Ok((name.to_string(), Value::string(text, head)))
                        })
                        .collect::<anyhow::Result<Record>>()
                })
                // The outer error is building the configuration, the inner one formatting.
                .and_then(|formatted| formatted)
                .map_err(|e| datetime::invalid("datetime format", e, head))
            })
            .into_pipeline(head, engine.signals(), move |formats| {
                Value::record(formats, head)
            })
    }
}
