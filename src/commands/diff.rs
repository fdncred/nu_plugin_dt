//! `dt diff`: the duration from piped datetimes to another datetime, like SQL's
//! `DATEDIFF`. bttf has no such command; it is `dt until` with the operands
//! arranged for a pipeline, plus rounding.

use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, SyntaxShape, Type, Value,
};

use super::since::failed;
use crate::context::Context;
use crate::round::{self, DateTimeDifference};
use crate::{datetime, flags, input, span};

/// Measure the duration from each piped datetime to another datetime.
///
/// `'A' | dt diff B` is positive when `B` is later than `A`.
pub struct DtDiff;

impl PluginCommand for DtDiff {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt diff"
    }

    fn signature(&self) -> Signature {
        let signature = Signature::build(self.name()).param(
            flags::completed_positional(
                "datetime",
                SyntaxShape::Any,
                "The datetime to measure to; the duration is positive when it is later than \
                 the piped datetime",
                datetime::KEYWORDS,
            )
            .required(),
        );
        // The datetimes measured from can only be piped in, so unlike most dt
        // commands this one takes no `nothing` input.
        let types = input::map_types(&[Type::Date], Type::one_of([Type::Duration, Type::String]))
            .into_iter()
            .filter(|(input_type, _)| *input_type != Type::Nothing)
            .collect();
        round::difference_flags(signature)
            .param(input::columns_flag())
            .input_output_types(types)
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Measure the duration from each piped datetime to another datetime"
    }

    fn extra_description(&self) -> &str {
        "The duration runs from the piped datetime to the argument, so it is positive when the \
         argument is later, as in SQL's DATEDIFF. Units go from years (-l/--largest) down to \
         nanoseconds (-s/--smallest, rounded with -m/--mode and -i/--increment); -a/--as \
         measures in a single unit, e.g. `--as hour`, and -b/--biggest is another name for -l. \
         Calendar units count in the piped datetime's time zone. Without -l, -b or -a, \
         durations of hours and smaller units come out as Nushell durations; with one, as text \
         in exactly those units. \
         `dt since` and `dt until` measure from now, or from -r/--relative, instead."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec![
            "date",
            "time",
            "difference",
            "subtract",
            "datediff",
            "duration",
            "between",
        ]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::string(text, Span::unknown());
        vec![
            Example {
                example: "'2019-05-10T09:59:12-07:00' | dt diff '2024-08-07T09:36:42.367322100-05:00'",
                description: "Measure from one datetime to another, in years down to nanoseconds",
                result: Some(text("5y 2mo 27d 21h 37m 30s 367ms 322µs 100ns")),
            },
            Example {
                example: "'2019-05-10T09:59:12-07:00' | dt diff '2024-08-07T09:36:42.367322100-05:00' -s day",
                description: "Round to whole days",
                result: Some(text("5y 2mo 28d")),
            },
            Example {
                example: "'2019-05-10T09:59:12-07:00' | dt diff '2024-08-07T09:36:42.367322100-05:00' --as hr",
                description: "Measure in a single unit",
                result: Some(text("45982h")),
            },
            Example {
                example: "'2019-05-10T09:59:12-07:00' | dt diff '2024-08-07T09:36:42.367322100-05:00' --smallest day --biggest year",
                description: "Use the original dt's --biggest for -l/--largest",
                result: Some(text("5y 2mo 28d")),
            },
            Example {
                example: "'2017-08-25' | dt diff '2024-07-01'",
                description: "Plain dates are midnight in the system time zone",
                result: Some(text("6y 10mo 6d")),
            },
            Example {
                example: "['2025-01-01T00:00:00Z' '2025-06-01T00:00:00Z'] | dt diff '2025-03-01T00:00:00Z'",
                description: "A datetime later than the argument gives a negative duration",
                result: Some(Value::test_list(vec![text("2mo"), text("3mo ago")])),
            },
            Example {
                example: "'2025-03-15T10:23:00-04:00' | dt diff '2025-03-15T12:53:00-04:00'",
                description: "Durations of hours and smaller are Nushell durations without -l",
                result: Some(span::example("2h 30m")),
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
        let end = datetime::from_value_flexible(&call.req::<Value>(0)?, &context)?;
        let difference = DateTimeDifference::from_call(call)?;
        let keep_units = span::units_chosen(call);
        // There is no rest parameter, so the datetimes come from the pipeline.
        input::datetimes(call, input, 1, &context)?
            .try_map(move |start| {
                difference
                    .between(&start, &end)
                    .map_err(|e| failed(e, head))
            })
            .into_pipeline(head, engine.signals(), move |duration| {
                span::to_value(&duration, keep_units, head)
            })
    }
}
