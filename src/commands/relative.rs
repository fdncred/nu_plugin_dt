//! `dt relative`: resolve a relative description against datetimes,
//! ported from bttf's `cmd/time/relative.rs` (MIT OR Unlicense).

use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Spanned, SyntaxShape, Type, Value,
};

use crate::context::Context;
use crate::input::{self, Inputs};
use crate::tag::MaybeTagged;
use crate::{datetime, flags};

/// Common relative descriptions, offered as completions.
const DESCRIPTIONS: &[&str] = &[
    "now",
    "today",
    "yesterday",
    "tomorrow",
    "this monday",
    "next monday",
    "last monday",
    "next friday",
    "last friday",
    "5pm",
    "5pm tomorrow",
    "9am next monday",
    "1 week",
    "1 week ago",
    "1 month ago",
];

/// Interpret a relative description of a datetime with one or more datetimes
/// given as reference points.
///
/// The description can be a time span (`1 day`, `1d`, `1 day ago`, `-1d`,
/// `1y1s`), `now`, `today`, `yesterday` or `tomorrow`, a time of day (`17:30`,
/// `5pm`), a weekday (`thurs`, `this thurs`, `last FRIDAY`, `next saturday`,
/// `2 mondays`), or a time combined with a day, span or weekday (`5pm tomorrow`,
/// `5pm 1 week`, `5pm next Wed`).
pub struct DtRelative;

impl PluginCommand for DtRelative {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt relative"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .param(
                flags::completed_positional(
                    "relative-description",
                    SyntaxShape::String,
                    "A relative description of a datetime, e.g. `this monday`, `5pm tomorrow`, \
                     `1 week ago`",
                    DESCRIPTIONS,
                )
                .required(),
            )
            .param(
                flags::completed_positional(
                    "datetimes",
                    SyntaxShape::Any,
                    "Reference datetimes; read from the pipeline when omitted, and now when \
                     there is no input at all",
                    datetime::KEYWORDS,
                )
                .rest(),
            )
            .param(input::columns_flag())
            .input_output_types(input::map_types(&[Type::Date], Type::Date))
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Resolve a relative datetime description against reference datetimes"
    }

    fn extra_description(&self) -> &str {
        "`this <weekday>` is the reference day if it is that weekday, otherwise the next one. \
         `last <weekday>` and `next <weekday>` look up to one week back or forward. Keywords \
         (`today`, `tomorrow`, ...) give the first instant of the day. Unlike bttf, which reads \
         stdin, the current time is used when no datetimes are given at all."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec![
            "date", "time", "relative", "next", "last", "ago", "weekday", "natural",
        ]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let date = datetime::example;
        vec![
            Example {
                example: "dt relative 'this monday' '2025-04-22'",
                description: "Get the first Monday on or after a particular date",
                result: Some(date("2025-04-28T00:00:00-04:00[America/New_York]")),
            },
            Example {
                example: "dt relative '5pm next wed' '2025-03-15T10:23:00-04:00[America/New_York]'",
                description: "Get 5pm on the following Wednesday",
                result: Some(date("2025-03-19T17:00:00-04:00[America/New_York]")),
            },
            Example {
                example: "['2025-03-15T10:23:00-04:00[America/New_York]' '2025-12-31T23:00:00-05:00[America/New_York]'] | dt relative tomorrow | dt format -z America/New_York",
                description: "Get the start of the next day for each piped datetime",
                result: Some(Value::test_list(vec![
                    Value::test_string("2025-03-16T00:00:00-04:00[America/New_York]"),
                    Value::test_string("2026-01-01T00:00:00-05:00[America/New_York]"),
                ])),
            },
            Example {
                example: "dt relative '1 month ago' '2025-03-31T12:00:00-04:00[America/New_York]'",
                description: "Subtract a month, clamping to the end of February",
                result: Some(date("2025-02-28T12:00:00-05:00[America/New_York]")),
            },
            Example {
                example: "dt relative 'last friday'",
                description: "Resolve against the current time when no datetimes are given",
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
        let context = Context::from_engine(engine, call.head)?;
        let description: Spanned<String> = call.req(0)?;
        let head = call.head;
        let no_input = matches!(input, PipelineData::Empty)
            || matches!(input, PipelineData::Value(Value::Nothing { .. }, _));
        let references = if call.rest::<Value>(1)?.is_empty() && no_input {
            Inputs::from_items(vec![MaybeTagged::Untagged(context.now().clone())], true)
        } else {
            input::datetimes(call, input, 1, &context)?
        };
        references
            .try_map(move |reference| {
                datetime::parse_only_relative(&description.item, &reference)
                    .map_err(|e| datetime::invalid("relative description", e, description.span))
            })
            .into_pipeline(head, engine.signals(), move |resolved| {
                datetime::to_value(&resolved, head)
            })
    }
}
