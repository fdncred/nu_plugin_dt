//! `dt add`: add a span to datetimes, ported from bttf's
//! `cmd/time/add.rs` (MIT OR Unlicense).

use anyhow::Context as _;
use jiff::ZonedDateTime;
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, SyntaxShape, Type, Value,
};

use crate::context::Context;
use crate::{datetime, flags, input};

/// Add a time span to datetimes, or several spans to one datetime.
///
/// The first argument is either a span, followed by the datetimes to add it
/// to, or a datetime, followed by the spans to add to it. The remaining values
/// come from the pipeline when no further arguments are given.
pub struct DtAdd;

/// The first argument of `dt add`, which decides how the rest are read.
enum DateTimeOrSpan {
    DateTime(ZonedDateTime),
    Span(jiff::Span),
}

impl PluginCommand for DtAdd {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt add"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .param(
                flags::completed_positional(
                    "duration-or-datetime",
                    SyntaxShape::Any,
                    "A duration (e.g. `1d`, `-1mo`, `P1DT2H`, `T1h`, a Nushell duration) to add \
                     to the datetimes, or a datetime to add the durations to",
                    datetime::KEYWORDS,
                )
                .required(),
            )
            .param(
                flags::completed_positional(
                    "values",
                    SyntaxShape::Any,
                    "Datetimes (after a duration) or durations (after a datetime); read from the \
                     pipeline when omitted",
                    datetime::KEYWORDS,
                )
                .rest(),
            )
            .param(input::columns_flag())
            .input_output_types(input::map_types(&[Type::Date, Type::Duration], Type::Date))
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Add a duration to datetimes, or several durations to a datetime"
    }

    fn extra_description(&self) -> &str {
        "Arithmetic is time zone aware: adding calendar units (years, months, weeks, days) \
         keeps the wall clock time across daylight saving time changes, while adding time \
         units (hours and smaller) adds exact elapsed time. Subtract with a negative duration such \
         as `'-1d'` (quoted, since Nushell reads a leading `-` as a flag) or `1d ago`."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec![
            "date",
            "time",
            "add",
            "subtract",
            "arithmetic",
            "span",
            "duration",
        ]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let date = datetime::example;
        vec![
            Example {
                example: "'2017-08-25' | dt add 1d",
                description: "Add a day to a piped plain date, which is in the system time zone",
                result: Some(date("2017-08-26T00:00:00-04:00[America/New_York]")),
            },
            Example {
                example: "'2017-08-25T12:00:00' | dt add T1h",
                description: "A leading T is ISO 8601's time part, so T1h is PT1H, one hour",
                result: Some(date("2017-08-25T13:00:00-04:00[America/New_York]")),
            },
            Example {
                example: "dt add 1mo '2024-01-31T00:00:00-05:00[America/New_York]'",
                description: "Add 1 month, clamping to the last day of February",
                result: Some(date("2024-02-29T00:00:00-05:00[America/New_York]")),
            },
            Example {
                example: "dt add '2024-01-31T00:00:00-05:00[America/New_York]' 1w '1 year 2 days' | dt format -z America/New_York",
                description: "Give a datetime first to add several durations to it",
                result: Some(Value::test_list(vec![
                    Value::test_string("2024-02-07T00:00:00-05:00[America/New_York]"),
                    Value::test_string("2025-02-02T00:00:00-05:00[America/New_York]"),
                ])),
            },
            Example {
                example: "dt add '-1d' '2024-03-10T12:00:00-04:00[America/New_York]'",
                description: "Subtract a day across a daylight saving time change, keeping the wall clock time",
                result: Some(date("2024-03-09T12:00:00-05:00[America/New_York]")),
            },
            Example {
                example: "dt add '2011-12-31[Pacific/Apia]' '-1ns' | dt format -z Pacific/Apia",
                description: "Time zone aware even when a day is skipped: Apia had no 2011-12-30",
                result: Some(Value::test_string(
                    "2011-12-29T23:59:59.999999999-10:00[Pacific/Apia]",
                )),
            },
            Example {
                example: "['2025-03-15T10:23:00-04:00[America/New_York]' '2025-07-04T09:00:00-04:00[America/New_York]'] | dt add 90min | dt format -z America/New_York",
                description: "Add a Nushell duration to piped datetimes",
                result: Some(Value::test_list(vec![
                    Value::test_string("2025-03-15T11:53:00-04:00[America/New_York]"),
                    Value::test_string("2025-07-04T10:30:00-04:00[America/New_York]"),
                ])),
            },
            Example {
                example: "dt add 1d now",
                description: "Add 1 day to the current time",
                result: None,
            },
            Example {
                example: "{name: renewal, due: '2025-01-31T00:00:00Z'} | dt add 1mo --columns [due] | dt format -f rfc3339 --columns [due]",
                description: "Add a duration to a record field",
                result: Some(Value::test_record(
                    nu_protocol::record! { "name" => Value::test_string("renewal"), "due" => Value::test_string("2025-02-28T00:00:00+00:00") },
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
        let context = Context::from_engine(engine, call.head)?;
        let first: Value = call.req(0)?;
        let head = call.head;
        let label = first.span();
        let sums = match span_or_datetime(&first, &context)? {
            DateTimeOrSpan::Span(span) => input::datetimes(call, input, 1, &context)?
                .try_map(move |datetime| add(&datetime, span, label)),
            DateTimeOrSpan::DateTime(datetime) => {
                input::spans(call, input, 1)?.try_map(move |span| add(&datetime, span, head))
            }
        };
        sums.into_pipeline(head, engine.signals(), move |sum| {
            datetime::to_value(&sum, head)
        })
    }
}

/// Adds `span` to `datetime`, labeling overflow errors at `label`.
fn add(
    datetime: &ZonedDateTime,
    span: jiff::Span,
    label: Span,
) -> Result<ZonedDateTime, LabeledError> {
    datetime
        .checked_add(span)
        .with_context(|| format!("failed to add {span:#} to {datetime}"))
        .map_err(|e| datetime::invalid("duration addition", e, label))
}

/// Reads the first argument as a span if possible, else as a datetime, like bttf.
fn span_or_datetime(value: &Value, context: &Context) -> Result<DateTimeOrSpan, LabeledError> {
    match value {
        Value::String { val, .. } => match crate::span::parse(val) {
            Ok(span) => Ok(DateTimeOrSpan::Span(span)),
            Err(_) => datetime::parse_flexible(val, context)
                .map(DateTimeOrSpan::DateTime)
                .context("failed to parse as datetime or as duration")
                .map_err(|e| datetime::invalid("datetime or duration", e, value.span())),
        },
        Value::Duration { .. } => crate::span::from_value(value).map(DateTimeOrSpan::Span),
        other => datetime::from_value_flexible(other, context).map(DateTimeOrSpan::DateTime),
    }
}
