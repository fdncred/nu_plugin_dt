//! `dt sort`: sort datetimes, ported from bttf's `cmd/time/sort.rs`
//! (MIT OR Unlicense).

use std::cmp::Ordering;

use jiff::ZonedDateTime;
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, SyntaxShape, Type, Value,
};

use crate::context::Context;
use crate::input::{self, Inputs};
use crate::tag::{MaybeTagged, Tag};
use crate::{datetime, flags};

/// Sort datetimes in ascending (the default) or descending order.
///
/// Datetimes come from the arguments, or from the pipeline when there are none,
/// where tagged data is also accepted. Tagged data with several datetime tags
/// sorts lexicographically by its tags, and after plain datetimes. Datetimes
/// compare by instant, and equal ones keep their input order.
pub struct DtSort;

impl PluginCommand for DtSort {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt sort"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .param(
                flags::completed_positional(
                    "datetimes",
                    SyntaxShape::Any,
                    "Datetimes to sort; read from the pipeline when omitted",
                    datetime::KEYWORDS,
                )
                .rest(),
            )
            .switch(
                "reverse",
                "Sort datetimes in descending (newer to older) order",
                Some('r'),
            )
            .param(input::columns_flag())
            .input_output_types(input::map_types(&[Type::Date], Type::Date))
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Sort datetimes in ascending or descending order"
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["date", "time", "sort", "order", "chronological", "reverse"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::string(text, Span::unknown());
        vec![
            Example {
                example: "dt sort '2025-03-15T10:23:00-04:00' '2025-01-01T00:00:00Z' '2025-03-15T13:00:00Z' | dt format -f rfc3339",
                description: "Sort datetimes by instant, whatever their offsets",
                result: Some(Value::test_list(vec![
                    text("2025-01-01T00:00:00+00:00"),
                    text("2025-03-15T13:00:00+00:00"),
                    text("2025-03-15T10:23:00-04:00"),
                ])),
            },
            Example {
                example: "['2025-01-01T00:00:00Z' '2025-06-01T00:00:00Z'] | dt sort --reverse | dt format -f rfc3339",
                description: "Sort piped datetimes from newest to oldest",
                result: Some(Value::test_list(vec![
                    text("2025-06-01T00:00:00+00:00"),
                    text("2025-01-01T00:00:00+00:00"),
                ])),
            },
            Example {
                example: "(dt sort '2025-07-04T09:00:00-04:00' '2025-03-15T10:23:00-04:00' '2025-12-25T00:00:00Z').0",
                description: "Find the earliest of several datetimes",
                result: Some(datetime::example("2025-03-15T10:23:00-04:00")),
            },
            Example {
                example: "([{tags: [{value: '2025-03-02T00:00:00Z'}], data: 'b.txt'} {tags: [{value: '2025-03-01T00:00:00Z'}], data: 'a.txt'}] | dt sort).data",
                description: "Sort tagged data, such as files tagged with their dates, by their tags",
                result: Some(Value::test_list(vec![text("a.txt"), text("b.txt")])),
            },
            Example {
                example: "dt sort tomorrow yesterday today",
                description: "Sort relative datetimes",
                result: None,
            },
            Example {
                example: "[[id seen]; [1 '2025-06-01T00:00:00Z'] [2 '2025-01-01T00:00:00Z']] | dt sort --columns [seen]",
                description: "Sort table rows by a datetime column, keeping the rows unchanged",
                result: Some(Value::test_list(vec![
                    Value::test_record(
                        nu_protocol::record! { "id" => Value::test_int(2), "seen" => Value::test_string("2025-01-01T00:00:00Z") },
                    ),
                    Value::test_record(
                        nu_protocol::record! { "id" => Value::test_int(1), "seen" => Value::test_string("2025-06-01T00:00:00Z") },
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
        let reverse = call.has_flag("reverse")?;
        let inputs = input::datetimes(call, input, 0, &context)?;
        let single = inputs.is_single();
        let mut items = inputs.into_items()?;
        let restore_rows = |item| match item {
            MaybeTagged::Row(row) => MaybeTagged::Row(row.unchanged()),
            other => other,
        };
        // `sort_by` is stable, so equal datetimes keep their input order either way.
        if reverse {
            items.sort_by(|a, b| compare(a, b).reverse());
        } else {
            items.sort_by(compare);
        }
        let head = call.head;
        Inputs::from_items(items.into_iter().map(restore_rows).collect(), single).into_pipeline(
            head,
            engine.signals(),
            move |datetime| datetime::to_value(&datetime, head),
        )
    }
}

/// Orders like bttf: plain datetimes first by instant, then tagged data by its
/// tag values compared lexicographically.
fn compare(a: &MaybeTagged<ZonedDateTime>, b: &MaybeTagged<ZonedDateTime>) -> Ordering {
    match (a, b) {
        (MaybeTagged::Untagged(a), MaybeTagged::Untagged(b)) => a.cmp(b),
        (MaybeTagged::Untagged(_), MaybeTagged::Tagged(_)) => Ordering::Less,
        (MaybeTagged::Tagged(_), MaybeTagged::Untagged(_)) => Ordering::Greater,
        (MaybeTagged::Tagged(a), MaybeTagged::Tagged(b)) => a
            .tags()
            .iter()
            .map(Tag::value)
            .cmp(b.tags().iter().map(Tag::value)),
        (MaybeTagged::Row(a), MaybeTagged::Row(b)) => a.values().cmp(b.values()),
        (MaybeTagged::Row(_), _) => Ordering::Greater,
        (_, MaybeTagged::Row(_)) => Ordering::Less,
    }
}
