//! `dt parse`: parse strings as datetimes in a format, ported from
//! bttf's `cmd/time/parse.rs` (MIT OR Unlicense).

use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, SyntaxShape, Type, Value,
};

use crate::context::Context;
use crate::format::{self, Format};
use crate::input::{self, Inputs};
use crate::{datetime, flags, round};

/// Parse a datetime in a particular format.
///
/// Strings come from the arguments, or from the pipeline when there are none
/// (where tagged data has its tags parsed). By default only RFC 9557 timestamps
/// are accepted; `-f flexible` accepts bttf's flexible syntax, including
/// relative datetimes such as `1 hour ago`.
pub struct DtParse;

impl PluginCommand for DtParse {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt parse"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .rest(
                "strings",
                SyntaxShape::String,
                "Strings to parse; read from the pipeline when omitted",
            )
            .param(flags::completed_flag(
                "format",
                Some('f'),
                SyntaxShape::String,
                "Parse datetimes in this format: rfc9557 (default), rfc3339, rfc2822, rfc9110, \
                 flexible or a strptime-style string such as '%m/%d/%y'",
                format::PARSE_COMPLETIONS,
            ))
            .switch(
                "ignore-invalid",
                "Drop strings that don't parse in the requested format instead of failing",
                Some('i'),
            )
            .param(flags::completed_flag(
                "relative",
                Some('r'),
                SyntaxShape::Any,
                "The datetime that `-f flexible` resolves relative datetimes against (default: now)",
                datetime::KEYWORDS,
            ))
            .param(input::columns_flag()).input_output_types(input::map_types(&[], Type::Date)).category(Category::Date)
    }

    fn description(&self) -> &str {
        "Parse strings as datetimes in a particular format"
    }

    fn extra_description(&self) -> &str {
        "When a strptime-style format yields no offset or time zone, the parsed time is \
         interpreted in the system time zone (`$env.TZ` overrides it). Directives match \
         `dt format`, except that %c, %r, %X, %x and %Z can only be formatted, and %n/%t \
         match arbitrary whitespace."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["date", "time", "parse", "strptime", "convert", "read"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let date = datetime::example;
        vec![
            Example {
                example: "dt parse -f '%m/%d/%y' 03/15/25",
                description: "Parse an American date with the month first and a two digit year",
                result: Some(date("2025-03-15T00:00:00-04:00[America/New_York]")),
            },
            Example {
                example: "dt parse -f '%Y-%m-%d %Q' '2025-03-15 Australia/Tasmania'",
                description: "Parse a datetime with an IANA time zone identifier",
                result: Some(date("2025-03-15T00:00:00+11:00[Australia/Tasmania]")),
            },
            Example {
                example: "dt parse -f '%s' 999999999",
                description: "Parse a Unix timestamp, in seconds",
                result: Some(date("2001-09-09T01:46:39Z[Etc/Unknown]")),
            },
            Example {
                example: "dt parse -f '%G-W%V-%u' 2025-W12-1",
                description: "Parse an ISO 8601 week date in the system time zone",
                result: Some(date("2025-03-17T00:00:00-04:00[America/New_York]")),
            },
            Example {
                example: "'1 hour ago' | dt parse -f flexible -r '2025-03-15T10:23:00-04:00[America/New_York]'",
                description: "Parse a relative datetime from the pipeline",
                result: Some(date("2025-03-15T09:23:00-04:00[America/New_York]")),
            },
            Example {
                example: "['2025-03-15T10:23:00-04:00[America/New_York]' 'garbage'] | dt parse --ignore-invalid | dt format -z America/New_York",
                description: "Drop strings that are not RFC 9557 timestamps",
                result: Some(Value::test_list(vec![Value::test_string(
                    "2025-03-15T10:23:00-04:00[America/New_York]",
                )])),
            },
            Example {
                example: "dt parse -f rfc2822 'Sat, 15 Mar 2025 10:23:00 -0400'",
                description: "Parse an RFC 2822 timestamp",
                result: Some(date("2025-03-15T10:23:00-04:00[-04:00]")),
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
        let format = flags::parsed_flag(call, "format", Format::parse_name)?.unwrap_or_default();
        let ignore_invalid = call.has_flag("ignore-invalid")?;
        let relative = round::relative_flag(call, &context)?;
        let head = call.head;

        let as_string = |value: &Value| match value {
            Value::String { val, .. } => Ok((val.clone(), value.span())),
            other => Err(datetime::type_error("string", other)),
        };
        let system = context.time_zone().clone();
        let parse = move |(text, span): (String, Span)| {
            format
                .parse(&text, &relative, &system)
                .map_err(|e| datetime::invalid("datetime", e, span))
        };
        Inputs::collect(call, input, 0, as_string, as_string)?
            .filter_map(move |item| match item.try_map(&parse) {
                Ok(item) => Ok(Some(item)),
                // As in bttf, a tagged item is dropped whole when any of its tags fails.
                Err(_) if ignore_invalid => Ok(None),
                Err(error) => Err(error),
            })
            .into_pipeline(head, engine.signals(), move |datetime| {
                datetime::to_value(&datetime, head)
            })
    }
}
