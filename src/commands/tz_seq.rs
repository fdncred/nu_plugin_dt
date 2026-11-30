//! `dt tz-seq`, `dt tz-next` and `dt tz-prev`: time zone transitions,
//! ported from bttf's `cmd/tz/seq.rs` (MIT OR Unlicense).
//!
//! A transition is an instant at which a time zone's offset from UTC changes,
//! such as the start or end of daylight saving time.

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, ListStream, PipelineData, Signature, Span, Spanned,
    SyntaxShape, Type, Value,
};

use crate::context::Context;
use crate::tag::MaybeTagged;
use crate::{datetime, flags, input, round, timezone};

/// Which way to search for transitions from a reference instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    /// Transitions after the reference instant, earliest first.
    Following,
    /// Transitions before the reference instant, latest first.
    Preceding,
}

/// Iterates over the transitions of `time_zone` strictly after (or before)
/// `reference`, or also at it when `inclusive`, as datetimes in `time_zone`.
///
/// The iterator owns its state, so it can outlive this call inside a Nushell
/// stream. Each step asks Jiff for the next transition after the previous one.
fn transitions(
    time_zone: TimeZone,
    reference: Timestamp,
    direction: Direction,
    inclusive: bool,
) -> anyhow::Result<impl Iterator<Item = ZonedDateTime> + Send + 'static> {
    // Jiff's searches are exclusive, so an inclusive search starts one nanosecond
    // further out to let a transition at `reference` itself match.
    let nudge = SignedDuration::from_nanos(i64::from(inclusive));
    let mut cursor = match direction {
        Direction::Following => reference.checked_sub(nudge)?,
        Direction::Preceding => reference.checked_add(nudge)?,
    };
    // `from_fn` builds an iterator from a closure; `move` hands it ownership of
    // the time zone and cursor, which it updates on every call.
    Ok(std::iter::from_fn(move || {
        let transition = match direction {
            Direction::Following => time_zone.following(cursor).next(),
            Direction::Preceding => time_zone.preceding(cursor).next(),
        }?;
        cursor = transition.timestamp();
        Some(cursor.to_zoned_datetime(time_zone.clone()))
    }))
}

/// Describes a transition as a record: when it happens, the offset, abbreviation
/// and daylight saving time status it switches to, and the ones it replaces.
fn transition_record(transition: &ZonedDateTime, span: Span) -> Value {
    let time_zone = transition.time_zone();
    let after = time_zone.to_offset_info(transition.timestamp());
    // The instant just before the transition still has the previous offset.
    let before = transition
        .timestamp()
        .checked_sub(SignedDuration::from_nanos(1))
        .map(|instant| time_zone.to_offset_info(instant));
    let text = |text: String| Value::string(text, span);
    Value::record(
        nu_protocol::record! {
            "datetime" => datetime::to_value(transition, span),
            "offset" => text(timezone::offset_text(after.offset())),
            "abbreviation" => text(after.abbreviation().to_string()),
            "dst" => Value::bool(after.dst().is_dst(), span),
            "previous_offset" => before
                .as_ref()
                .map_or_else(|_| Value::nothing(span), |info| text(timezone::offset_text(info.offset()))),
            "previous_abbreviation" => before
                .as_ref()
                .map_or_else(|_| Value::nothing(span), |info| text(info.abbreviation().to_string())),
        },
        span,
    )
}

/// Builds a `--detailed` transition record for command examples.
fn detailed(
    datetime: &str,
    offset: &str,
    abbreviation: &str,
    dst: bool,
    previous_offset: &str,
    previous_abbreviation: &str,
) -> Value {
    Value::test_record(nu_protocol::record! {
        "datetime" => Value::test_string(datetime),
        "offset" => Value::test_string(offset),
        "abbreviation" => Value::test_string(abbreviation),
        "dst" => Value::test_bool(dst),
        "previous_offset" => Value::test_string(previous_offset),
        "previous_abbreviation" => Value::test_string(previous_abbreviation),
    })
}

/// The `-d/--detailed` switch shared by the transition commands.
const DETAILED_DESCRIPTION: &str = "Show each transition as a record with the offset, abbreviation \
     and daylight saving time status it switches to and from";

/// Reads the time zone given as the first positional argument.
fn time_zone_arg(call: &EvaluatedCall, context: &Context) -> Result<TimeZone, LabeledError> {
    let value: Value = call.req(0)?;
    timezone::from_value(&value, context)
}

/// Reads `-c/--count` as a non-negative number.
fn count_flag(call: &EvaluatedCall) -> Result<Option<Spanned<usize>>, LabeledError> {
    let Some(count) = call.get_flag::<Spanned<i64>>("count")? else {
        return Ok(None);
    };
    let item = usize::try_from(count.item).map_err(|_| {
        LabeledError::new("-c/--count must not be negative")
            .with_label("negative count", count.span)
    })?;
    Ok(Some(Spanned {
        item,
        span: count.span,
    }))
}

/// Builds the time zone argument shared by the three commands.
fn time_zone_param(description: &str) -> nu_protocol::Parameter {
    flags::completed_positional(
        "time-zone",
        SyntaxShape::String,
        description,
        timezone::completions(),
    )
    .required()
}

/// Shared implementation of `dt tz-next` and `dt tz-prev`.
///
/// Finds the `--count`th transition (default the first) from each datetime.
/// Plain datetimes without one are dropped; tagged data keeps only the tags that
/// have one, replaced by their transition, and is always kept (as in bttf).
fn nth_transition(
    engine: &EngineInterface,
    call: &EvaluatedCall,
    input: PipelineData,
    direction: Direction,
) -> Result<PipelineData, LabeledError> {
    let context = Context::from_engine(engine, call.head)?;
    let time_zone = time_zone_arg(call, &context)?;
    let inclusive = call.has_flag("inclusive")?;
    let detailed = call.has_flag("detailed")?;
    // `--count 1` means the first transition, which is index 0 for `nth`.
    let index = match count_flag(call)? {
        Some(count) => count.item.checked_sub(1).ok_or_else(|| {
            LabeledError::new("-c/--count must be greater than zero")
                .with_label("zero count", count.span)
        })?,
        None => 0,
    };
    let head = call.head;
    let find = move |datetime: &ZonedDateTime| {
        transitions(
            time_zone.clone(),
            datetime.timestamp(),
            direction,
            inclusive,
        )
        .map(|mut found| found.nth(index))
    };

    input::datetimes(call, input, 1, &context)?
        .filter_map(move |item| match item {
            MaybeTagged::Untagged(datetime) => Ok(find(&datetime)
                .map_err(|e| datetime::invalid("datetime", e, head))?
                .map(MaybeTagged::Untagged)),
            MaybeTagged::Tagged(mut tagged) => {
                tagged.retain(|datetime| match find(datetime) {
                    Ok(Some(transition)) => {
                        *datetime = transition;
                        true
                    }
                    _ => false,
                });
                Ok(Some(MaybeTagged::Tagged(tagged)))
            }
            // A cell without a transition becomes null, keeping the row's shape.
            MaybeTagged::Row(mut row) => {
                row.update(|datetime| find(datetime).ok().flatten());
                Ok(Some(MaybeTagged::Row(row)))
            }
        })
        .into_pipeline(head, engine.signals(), move |transition| {
            if detailed {
                transition_record(&transition, head)
            } else {
                datetime::to_value(&transition, head)
            }
        })
}

/// Builds the signature shared by `dt tz-next` and `dt tz-prev`.
fn next_or_prev_signature(name: &str, relation: &str) -> Signature {
    Signature::build(name)
        .param(time_zone_param("The time zone whose transitions to find"))
        .param(
            flags::completed_positional(
                "datetimes",
                SyntaxShape::Any,
                &format!("Datetimes to search {relation}; read from the pipeline when omitted"),
                datetime::KEYWORDS,
            )
            .rest(),
        )
        .switch(
            "inclusive",
            format!(
                "Include time zone transitions equal to the given datetimes, not only {relation} them"
            ),
            Some('i'),
        )
        .named(
            "count",
            SyntaxShape::Int,
            format!(
                "Return the nth time zone transition {relation} the given datetimes (default: 1)"
            ),
            Some('c'),
        )
        .switch("detailed", DETAILED_DESCRIPTION, Some('d'))
        .param(input::columns_flag()).input_output_types(input::map_types(&[Type::Date], Type::Any)).category(Category::Date)
}

/// Emit a sequence of time zone transitions following a datetime.
///
/// The sequence may be empty, for example for fixed offset time zones or time
/// zones without daylight saving time. Transitions after the current time are
/// shown unless `-r/--relative` gives another reference point. The result is a
/// stream, so without `--count` it runs to Jiff's maximum datetime (or back to
/// the earliest transition with `--past`) and `| first N` stops it early.
pub struct DtTzSeq;

impl PluginCommand for DtTzSeq {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt tz-seq"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .param(time_zone_param("The time zone whose transitions to list"))
            .param(flags::completed_flag(
                "relative",
                Some('r'),
                SyntaxShape::Any,
                "List transitions relative to this datetime instead of now",
                datetime::KEYWORDS,
            ))
            .switch(
                "inclusive",
                "Include a transition at exactly the relative datetime",
                Some('i'),
            )
            .named(
                "count",
                SyntaxShape::Int,
                "Show only the next (or previous) N transitions; may be zero",
                Some('c'),
            )
            .switch(
                "past",
                "Show time zone transitions before the relative datetime, latest first",
                Some('p'),
            )
            .switch("detailed", DETAILED_DESCRIPTION, Some('d'))
            .input_output_types(vec![(Type::Nothing, Type::List(Box::new(Type::Any)))])
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "List the time zone transitions after (or before) a datetime"
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["timezone", "tz", "transition", "dst", "daylight", "offset"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::string(text, Span::unknown());
        vec![
            Example {
                example: "dt tz-seq -c 5 Australia/Sydney -r '2025-06-01T00:00:00Z' | dt format -z Australia/Sydney",
                description: "Show the next 5 time zone transitions in Sydney",
                result: Some(Value::test_list(vec![
                    text("2025-10-05T03:00:00+11:00[Australia/Sydney]"),
                    text("2026-04-05T02:00:00+10:00[Australia/Sydney]"),
                    text("2026-10-04T03:00:00+11:00[Australia/Sydney]"),
                    text("2027-04-04T02:00:00+10:00[Australia/Sydney]"),
                    text("2027-10-03T03:00:00+11:00[Australia/Sydney]"),
                ])),
            },
            Example {
                example: "dt tz-seq America/New_York --past -c 2 -r '2025-06-01T00:00:00Z' | dt format -z America/New_York",
                description: "Show the two most recent transitions in New York",
                result: Some(Value::test_list(vec![
                    text("2025-03-09T03:00:00-04:00[America/New_York]"),
                    text("2024-11-03T01:00:00-05:00[America/New_York]"),
                ])),
            },
            Example {
                example: "(dt tz-seq America/New_York -i -c 1 -r '2025-03-09T03:00-04').0",
                description: "Include a transition at exactly the reference datetime",
                result: Some(datetime::example(
                    "2025-03-09T03:00:00-04:00[America/New_York]",
                )),
            },
            Example {
                example: "dt tz-seq Australia/Sydney -c 2 -r '2025-06-01T00:00:00Z' --detailed | dt format -z Australia/Sydney --columns [datetime]",
                description: "Show what changes at each transition",
                result: Some(Value::test_list(vec![
                    detailed(
                        "2025-10-05T03:00:00+11:00[Australia/Sydney]",
                        "+11:00",
                        "AEDT",
                        true,
                        "+10:00",
                        "AEST",
                    ),
                    detailed(
                        "2026-04-05T02:00:00+10:00[Australia/Sydney]",
                        "+10:00",
                        "AEST",
                        false,
                        "+11:00",
                        "AEDT",
                    ),
                ])),
            },
            Example {
                example: "dt tz-seq Asia/Kolkata -r '2025-06-01T00:00:00Z'",
                description: "Zones without daylight saving time have no future transitions",
                result: Some(Value::test_list(vec![])),
            },
            Example {
                example: "dt tz-seq Australia/Sydney | first 4 | dt in system",
                description: "Show upcoming Sydney transitions in the system time zone",
                result: None,
            },
        ]
    }

    fn run(
        &self,
        _plugin: &crate::DtPlugin,
        engine: &EngineInterface,
        call: &EvaluatedCall,
        _input: PipelineData,
    ) -> Result<PipelineData, LabeledError> {
        let context = Context::from_engine(engine, call.head)?;
        let time_zone = time_zone_arg(call, &context)?;
        let relative = round::relative_flag(call, &context)?;
        let inclusive = call.has_flag("inclusive")?;
        let count = count_flag(call)?.map_or(usize::MAX, |count| count.item);
        let detailed = call.has_flag("detailed")?;
        let direction = if call.has_flag("past")? {
            Direction::Preceding
        } else {
            Direction::Following
        };
        let head = call.head;
        let stream = transitions(time_zone, relative.timestamp(), direction, inclusive)
            .map_err(|e| datetime::invalid("relative datetime", e, head))?
            .take(count)
            .map(move |transition| {
                if detailed {
                    transition_record(&transition, head)
                } else {
                    datetime::to_value(&transition, head)
                }
            });
        Ok(PipelineData::list_stream(
            ListStream::new(stream, head, engine.signals().clone()),
            None,
        ))
    }
}

/// Find next time zone transitions following one or more datetimes.
///
/// If there is no next transition (e.g. for a fixed offset zone), nothing is
/// emitted for that datetime; tagged data keeps only the tags that have one.
pub struct DtTzNext;

impl PluginCommand for DtTzNext {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt tz-next"
    }

    fn signature(&self) -> Signature {
        next_or_prev_signature(self.name(), "after")
    }

    fn description(&self) -> &str {
        "Find the next time zone transition after one or more datetimes"
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["timezone", "tz", "transition", "dst", "next", "following"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let date = datetime::example;
        vec![
            Example {
                example: "dt tz-next America/New_York '2025-03-09T03:00-04'",
                description: "Find the next time the offset changes in New York",
                result: Some(date("2025-11-02T01:00:00-05:00[America/New_York]")),
            },
            Example {
                example: "dt tz-next -i America/New_York '2025-03-09T03:00-04'",
                description: "Find transitions after or at a datetime",
                result: Some(date("2025-03-09T03:00:00-04:00[America/New_York]")),
            },
            Example {
                example: "dt tz-next -c 2 America/New_York '2025-03-09T03:00-04'",
                description: "Find the second transition after a datetime",
                result: Some(date("2026-03-08T03:00:00-04:00[America/New_York]")),
            },
            Example {
                example: "['2025-01-01T00:00Z' '2025-06-01T00:00Z'] | dt tz-next Europe/Berlin | dt format -z Europe/Berlin",
                description: "Find the next transition after each piped datetime",
                result: Some(Value::test_list(vec![
                    Value::test_string("2025-03-30T03:00:00+02:00[Europe/Berlin]"),
                    Value::test_string("2025-10-26T02:00:00+01:00[Europe/Berlin]"),
                ])),
            },
            Example {
                example: "dt tz-next --detailed America/New_York '2025-03-09T03:00-04' | dt format -z America/New_York --columns [datetime]",
                description: "Show the offset and abbreviation the next transition switches to",
                result: Some(detailed(
                    "2025-11-02T01:00:00-05:00[America/New_York]",
                    "-05:00",
                    "EST",
                    false,
                    "-04:00",
                    "EDT",
                )),
            },
            Example {
                example: "[[event when]; [launch '2025-01-15T12:00Z'] [review '2025-07-01T12:00Z']] | dt tz-next Europe/London --columns [when] | dt format -z Europe/London --columns [when]",
                description: "Replace a table column with the next transition after each value",
                result: Some(Value::test_list(vec![
                    Value::test_record(nu_protocol::record! {
                        "event" => Value::test_string("launch"),
                        "when" => Value::test_string("2025-03-30T02:00:00+01:00[Europe/London]"),
                    }),
                    Value::test_record(nu_protocol::record! {
                        "event" => Value::test_string("review"),
                        "when" => Value::test_string("2025-10-26T01:00:00+00:00[Europe/London]"),
                    }),
                ])),
            },
            Example {
                example: "dt tz-next America/New_York now",
                description: "Find the next time the offset changes in New York",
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
        nth_transition(engine, call, input, Direction::Following)
    }
}

/// Find previous time zone transitions preceding one or more datetimes.
///
/// If there is no previous transition (e.g. for a fixed offset zone), nothing is
/// emitted for that datetime; tagged data keeps only the tags that have one.
pub struct DtTzPrev;

impl PluginCommand for DtTzPrev {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt tz-prev"
    }

    fn signature(&self) -> Signature {
        next_or_prev_signature(self.name(), "before")
    }

    fn description(&self) -> &str {
        "Find the previous time zone transition before one or more datetimes"
    }

    fn search_terms(&self) -> Vec<&str> {
        vec![
            "timezone",
            "tz",
            "transition",
            "dst",
            "previous",
            "preceding",
        ]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::string(text, Span::unknown());
        let date = datetime::example;
        vec![
            Example {
                example: "dt tz-prev America/New_York '2025-03-09T03:00-04'",
                description: "Find the previous time the offset changed in New York",
                result: Some(date("2024-11-03T01:00:00-05:00[America/New_York]")),
            },
            Example {
                example: "dt tz-prev -i America/New_York '2025-03-09T03:00-04'",
                description: "Find transitions before or at a datetime",
                result: Some(date("2025-03-09T03:00:00-04:00[America/New_York]")),
            },
            Example {
                example: "{tags: [{value: '2025-06-01T00:00Z'} {value: '2025-12-01T00:00Z'}], data: 'x'} | dt tz-prev America/New_York | dt format -z America/New_York",
                description: "Replace each tagged datetime with the transition before it",
                result: Some(Value::test_record(nu_protocol::record! {
                    "tags" => Value::test_list(vec![
                        Value::test_record(nu_protocol::record! {
                            "value" => text("2025-03-09T03:00:00-04:00[America/New_York]"),
                        }),
                        Value::test_record(nu_protocol::record! {
                            "value" => text("2025-11-02T01:00:00-05:00[America/New_York]"),
                        }),
                    ]),
                    "data" => text("x"),
                })),
            },
            Example {
                example: "dt tz-prev -d Europe/Berlin '2025-06-01T00:00Z' | dt format -z Europe/Berlin --columns [datetime]",
                description: "Show what changed at the previous transition",
                result: Some(detailed(
                    "2025-03-30T03:00:00+02:00[Europe/Berlin]",
                    "+02:00",
                    "CEST",
                    true,
                    "+01:00",
                    "CET",
                )),
            },
            Example {
                example: "dt tz-prev America/New_York now",
                description: "Find the previous time the offset changed in New York",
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
        nth_transition(engine, call, input, Direction::Preceding)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(direction: Direction, inclusive: bool) -> String {
        let new_york = TimeZone::get("America/New_York").expect("known zone");
        let spring_forward: Timestamp = "2025-03-09T07:00:00Z".parse().expect("valid timestamp");
        transitions(new_york, spring_forward, direction, inclusive)
            .expect("reference in range")
            .next()
            .expect("New York has transitions")
            .to_string()
    }

    #[test]
    fn searches_exclude_the_reference_unless_inclusive() {
        let at_reference = "2025-03-09T03:00:00-04:00[America/New_York]";
        assert_eq!(
            first(Direction::Following, false),
            "2025-11-02T01:00:00-05:00[America/New_York]"
        );
        assert_eq!(
            first(Direction::Preceding, false),
            "2024-11-03T01:00:00-05:00[America/New_York]"
        );
        assert_eq!(first(Direction::Following, true), at_reference);
        assert_eq!(first(Direction::Preceding, true), at_reference);
    }

    #[test]
    fn detailed_records_describe_both_sides_of_a_transition() {
        let new_york = TimeZone::get("America/New_York").expect("known zone");
        let start: Timestamp = "2025-06-01T00:00:00Z".parse().expect("valid timestamp");
        let fall_back = transitions(new_york, start, Direction::Following, false)
            .expect("reference in range")
            .next()
            .expect("a transition");
        let record = transition_record(&fall_back, Span::test_data());
        let field = |name: &str| record.get_data_by_key(name).expect("field present");
        assert_eq!(field("offset"), Value::test_string("-05:00"));
        assert_eq!(field("abbreviation"), Value::test_string("EST"));
        assert_eq!(field("dst"), Value::test_bool(false));
        assert_eq!(field("previous_offset"), Value::test_string("-04:00"));
        assert_eq!(field("previous_abbreviation"), Value::test_string("EDT"));
        assert_eq!(field("datetime"), datetime::example("2025-11-02T06:00:00Z"));
    }

    #[test]
    fn successive_transitions_advance() {
        let new_york = TimeZone::get("America/New_York").expect("known zone");
        let start: Timestamp = "2025-01-01T00:00:00Z".parse().expect("valid timestamp");
        let next_three: Vec<String> = transitions(new_york, start, Direction::Following, false)
            .expect("reference in range")
            .take(3)
            .map(|transition| transition.to_string())
            .collect();
        assert_eq!(
            next_three,
            [
                "2025-03-09T03:00:00-04:00[America/New_York]",
                "2025-11-02T01:00:00-05:00[America/New_York]",
                "2026-03-08T03:00:00-04:00[America/New_York]",
            ]
        );
    }
}
