//! `dt compare`: keep only datetimes satisfying an inequality, ported from
//! bttf's `cmd/time/cmp.rs` (MIT OR Unlicense).

use jiff::ZonedDateTime;
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, Spanned, SyntaxShape, Type,
    Value,
};

use crate::context::Context;
use crate::tag::MaybeTagged;
use crate::{datetime, flags, input};

/// The comparison operators, offered as completions.
const OPERATORS: &[&str] = &["eq", "ne", "lt", "gt", "le", "ge"];

/// A comparison between each datetime and the reference datetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

impl Op {
    /// Parses `eq`, `ne`, `lt`, `gt`, `le` or `ge`.
    fn parse(name: &str) -> anyhow::Result<Op> {
        Ok(match name {
            "eq" => Op::Eq,
            "ne" => Op::Ne,
            "lt" => Op::Lt,
            "gt" => Op::Gt,
            "le" => Op::Le,
            "ge" => Op::Ge,
            unknown => anyhow::bail!("unknown comparison operator `{unknown}`"),
        })
    }

    /// Reports whether `datetime <op> reference` holds. Datetimes compare by
    /// instant, so the same moment in two time zones is equal.
    fn holds(self, datetime: &ZonedDateTime, reference: &ZonedDateTime) -> bool {
        match self {
            Op::Eq => datetime == reference,
            Op::Ne => datetime != reference,
            Op::Lt => datetime < reference,
            Op::Gt => datetime > reference,
            Op::Le => datetime <= reference,
            Op::Ge => datetime >= reference,
        }
    }
}

/// Print only datetimes that satisfy an inequality.
///
/// This is useful for filtering datetimes according to whether they are older
/// or newer than a reference time. Each datetime is compared as
/// `<datetime> <op> <reference>`. Tagged data keeps only the tags satisfying the
/// inequality and is dropped when none do (or, with `--all`, unless all do).
pub struct DtCompare;

impl PluginCommand for DtCompare {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt compare"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .param(
                flags::completed_positional(
                    "op",
                    SyntaxShape::String,
                    "A comparison operator: eq, ne, lt, gt, le or ge",
                    OPERATORS,
                )
                .required(),
            )
            .param(
                flags::completed_positional(
                    "reference",
                    SyntaxShape::Any,
                    "The datetime every other datetime is compared with",
                    datetime::KEYWORDS,
                )
                .required(),
            )
            .param(
                flags::completed_positional(
                    "datetimes",
                    SyntaxShape::Any,
                    "Datetimes to filter; read from the pipeline when omitted",
                    datetime::KEYWORDS,
                )
                .rest(),
            )
            .switch(
                "all",
                "Require all tags of tagged data to satisfy the inequality",
                None,
            )
            .param(input::columns_flag())
            .input_output_types(input::map_types(&[Type::Date], Type::Any))
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Print only datetimes that satisfy an inequality with a reference datetime"
    }

    fn extra_description(&self) -> &str {
        "For tagged data on the pipeline, every datetime tag is compared with the reference \
         and tags failing the inequality are removed. By default the tagged data is kept when \
         at least one tag remains. With `--all`, it is kept only when every tag satisfies the \
         inequality, so the default may give false positives but never false negatives."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec![
            "date", "time", "compare", "filter", "older", "newer", "before", "after",
        ]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::string(text, Span::unknown());
        let tagged = |values: &[&str], data: &str| {
            Value::test_record(nu_protocol::record! {
                "tags" => Value::test_list(values.iter().map(|value| {
                    Value::test_record(nu_protocol::record! { "value" => text(value) })
                }).collect()),
                "data" => text(data),
            })
        };
        vec![
            Example {
                example: "dt compare gt '2025-03-01' '2025-02-28' '2025-03-02' | dt format -z system",
                description: "Print only the datetimes more recent than 2025-03-01 (in the system time zone)",
                result: Some(Value::test_list(vec![text(
                    "2025-03-02T00:00:00-05:00[America/New_York]",
                )])),
            },
            Example {
                example: "'2025-03-02T09:00:00Z' | dt compare gt '2025-03-01T00:00:00Z'",
                description: "Get a single datetime back when it satisfies the inequality",
                result: Some(datetime::example("2025-03-02T09:00:00Z")),
            },
            Example {
                example: "['2025-03-01T05:00:00Z' '2025-03-01T00:00:00-05:00' '2025-02-28T00:00:00Z'] | dt compare eq '2025-03-01T00:00:00-05:00[America/New_York]' | dt format -f rfc3339",
                description: "Keep piped datetimes at the same instant as the reference, in any time zone",
                result: Some(Value::test_list(vec![
                    text("2025-03-01T05:00:00+00:00"),
                    text("2025-03-01T00:00:00-05:00"),
                ])),
            },
            Example {
                example: "{tags: [{value: '2025-03-10T09:00:00Z'} {value: '2025-03-12T09:00:00Z'}], data: 'log line'} | dt compare lt '2025-03-11T00:00:00Z' | dt format -f rfc3339",
                description: "Keep only the tags of tagged data that are older than the reference",
                result: Some(tagged(&["2025-03-10T09:00:00+00:00"], "log line")),
            },
            Example {
                example: "{tags: [{value: '2025-03-10T09:00:00Z'} {value: '2025-03-12T09:00:00Z'}], data: 'log line'} | dt compare lt '2025-03-11T00:00:00Z' --all",
                description: "With --all, drop tagged data unless every tag satisfies the inequality",
                result: Some(Value::test_list(vec![])),
            },
            Example {
                example: "dt compare le now '1 week ago' 'tomorrow'",
                description: "Keep the datetimes that are not in the future",
                result: None,
            },
            Example {
                example: "[[id seen]; [1 '2025-01-01T00:00:00Z'] [2 '2025-06-01T00:00:00Z']] | dt compare gt '2025-03-01T00:00:00Z' --columns [seen]",
                description: "Keep the table rows whose column satisfies the inequality, unchanged",
                result: Some(Value::test_list(vec![Value::test_record(
                    nu_protocol::record! { "id" => Value::test_int(2), "seen" => Value::test_string("2025-06-01T00:00:00Z") },
                )])),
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
        let op_arg: Spanned<String> = call.req(0)?;
        let op = Op::parse(&op_arg.item)
            .map_err(|e| datetime::invalid("comparison operator", e, op_arg.span))?;
        let reference_arg: Value = call.req(1)?;
        let reference = datetime::from_value_flexible(&reference_arg, &context)?;
        let all = call.has_flag("all")?;
        let head = call.head;

        input::datetimes(call, input, 2, &context)?
            .filter_map(move |item| {
                Ok(match item {
                    MaybeTagged::Untagged(datetime) => op
                        .holds(&datetime, &reference)
                        .then_some(MaybeTagged::Untagged(datetime)),
                    MaybeTagged::Tagged(mut tagged) => {
                        let original_len = tagged.tags().len();
                        tagged.retain(|datetime| op.holds(datetime, &reference));
                        let remaining = tagged.tags().len();
                        let keep = if all {
                            remaining == original_len
                        } else {
                            remaining > 0
                        };
                        keep.then_some(MaybeTagged::Tagged(tagged))
                    }
                    // Rows are kept or dropped whole and come out exactly as they went in.
                    MaybeTagged::Row(row) => {
                        let passing = row
                            .values()
                            .filter(|datetime| op.holds(datetime, &reference))
                            .count();
                        let keep = if all {
                            passing == row.len()
                        } else {
                            passing > 0
                        };
                        keep.then(|| MaybeTagged::Row(row.unchanged()))
                    }
                })
            })
            .into_pipeline(head, engine.signals(), move |datetime| {
                datetime::to_value(&datetime, head)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operators_compare_datetime_against_reference() {
        let earlier: ZonedDateTime = "2025-03-01T00:00:00Z[UTC]".parse().expect("valid");
        let later: ZonedDateTime = "2025-03-02T00:00:00Z[UTC]".parse().expect("valid");
        let holds = |name: &str, a: &ZonedDateTime, b: &ZonedDateTime| {
            Op::parse(name).expect("valid operator").holds(a, b)
        };
        assert!(holds("lt", &earlier, &later));
        assert!(!holds("gt", &earlier, &later));
        assert!(holds("le", &earlier, &earlier));
        assert!(holds("ge", &later, &earlier));
        assert!(holds("eq", &later, &later));
        assert!(holds("ne", &earlier, &later));
        assert!(Op::parse("<").is_err());
    }
}
