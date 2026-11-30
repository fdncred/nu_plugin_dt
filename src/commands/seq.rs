//! `dt seq`: generate datetimes from RFC 5545 recurrence rules, ported
//! from bttf's `cmd/time/seq.rs` (MIT OR Unlicense).

use std::iter::Take;

use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, ListStream, PipelineData, Signature, Span, Spanned,
    SyntaxShape, Type, Value,
};

use crate::context::Context;
use crate::recurrence::{Frequency, RecurrenceIter, RecurrenceRule, RecurrenceRuleBuilder, parse};
use crate::{datetime, flags};

/// Frequency names offered as completions (abbreviations such as `mo` or `d`
/// are accepted too).
const FREQUENCIES: &[&str] = &[
    "yearly", "monthly", "weekly", "daily", "hourly", "minutely", "secondly",
];

/// Month names offered as completions for `-m/--month`.
const MONTHS: &[&str] = &[
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// A flag that takes a comma separated list and adds it to one `by_*` rule.
struct ListFlag {
    long: &'static str,
    short: Option<char>,
    description: &'static str,
    completions: Option<&'static [&'static str]>,
    /// Parses the flag's text and adds the values to the builder. A plain
    /// `fn` pointer (like a Python function object) so the table below can
    /// be a constant.
    apply: fn(&mut RecurrenceRuleBuilder, &str) -> anyhow::Result<()>,
}

/// Every list flag of bttf's `time seq`, in bttf's order. The closures don't
/// capture anything, so Rust lets them coerce to `fn` pointers.
const LIST_FLAGS: &[ListFlag] = &[
    ListFlag {
        long: "month",
        short: Some('m'),
        description: "Months of the year (1..12 or names such as `jan`); expands the set at \
                      yearly frequency and limits it otherwise",
        completions: Some(MONTHS),
        apply: |builder, text| {
            builder.by_month(parse::month_list(text)?);
            Ok(())
        },
    },
    ListFlag {
        long: "week",
        short: None,
        description: "Weeks of the year (1..53, or -53..-1 counting from the end); yearly \
                      frequency only, expands each week to all of its days",
        completions: None,
        apply: |builder, text| {
            builder.by_week(parse::week_list(text)?);
            Ok(())
        },
    },
    ListFlag {
        long: "doy",
        short: None,
        description: "Days of the year (1..366, or -366..-1 counting from the end); yearly, \
                      hourly, minutely or secondly frequency only",
        completions: None,
        apply: |builder, text| {
            builder.by_year_day(parse::year_day_list(text)?);
            Ok(())
        },
    },
    ListFlag {
        long: "day",
        short: Some('d'),
        description: "Days of the month (1..31, or -31..-1 counting from the end); not at \
                      weekly frequency",
        completions: None,
        apply: |builder, text| {
            builder.by_month_day(parse::month_day_list(text)?);
            Ok(())
        },
    },
    ListFlag {
        long: "week-day",
        short: Some('w'),
        description: "Days of the week (`fri`, `mon..wed`), or numbered days such as `1-fri` or \
                      `-1-fri` (monthly or yearly frequency only)",
        completions: Some(flags::WEEKDAYS),
        apply: |builder, text| {
            builder.by_week_day(parse::week_day_list(text)?);
            Ok(())
        },
    },
    ListFlag {
        long: "hour",
        short: Some('H'),
        description: "Hours of the day (0..23)",
        completions: None,
        apply: |builder, text| {
            builder.by_hour(parse::hour_list(text)?);
            Ok(())
        },
    },
    ListFlag {
        long: "minute",
        short: Some('M'),
        description: "Minutes of the hour (0..59)",
        completions: None,
        apply: |builder, text| {
            builder.by_minute(parse::minute_list(text)?);
            Ok(())
        },
    },
    ListFlag {
        long: "second",
        short: Some('S'),
        description: "Seconds of the minute (0..59)",
        completions: None,
        apply: |builder, text| {
            builder.by_second(parse::second_list(text)?);
            Ok(())
        },
    },
    ListFlag {
        long: "set-position",
        short: None,
        description: "Keep only these positions (1..366, or -366..-1 counting from the end) of \
                      the datetimes generated in each interval; needs another list flag",
        completions: None,
        apply: |builder, text| {
            builder.by_set_position(parse::set_position_list(text)?);
            Ok(())
        },
    },
];

/// Names a flag the way bttf does in its errors, e.g. `-m/--month` or `--week`.
fn flag_label(long: &str, short: Option<char>) -> String {
    match short {
        Some(short) => format!("-{short}/--{long}"),
        None => format!("--{long}"),
    }
}

/// Builds an error whose message starts with the flag, as bttf's do.
fn flag_error(label: &str, error: anyhow::Error, span: Span) -> LabeledError {
    // `{:#}` prints an anyhow error together with the chain of its causes.
    LabeledError::new(format!("{label}: {error:#}")).with_label(format!("invalid {label}"), span)
}

/// Reads the text of a list flag. Integers are accepted too, so a single
/// number such as `-d 13` or `-d $day` works however Nushell parsed it.
fn list_text(value: &Value) -> Result<String, LabeledError> {
    match value {
        Value::String { val, .. } => Ok(val.clone()),
        Value::Int { val, .. } => Ok(val.to_string()),
        other => Err(datetime::type_error("string", other)),
    }
}

/// Every value given for the flag named `long`, in the order typed.
///
/// Nushell accepts a flag more than once and passes each occurrence to the
/// plugin, but `EvaluatedCall::get_flag` only returns the first one. Reading
/// them all lets list flags add up and other flags keep their last value, as
/// in bttf. The `'a` lifetime says the returned values borrow from `call`.
fn flag_values<'a>(call: &'a EvaluatedCall, long: &'a str) -> impl Iterator<Item = &'a Value> {
    call.named
        .iter()
        .filter(move |(name, _)| name.item == long)
        .filter_map(|(_, value)| value.as_ref())
}

/// The last value given for an integer flag, with its span.
fn last_int(call: &EvaluatedCall, long: &str) -> Result<Option<Spanned<i64>>, LabeledError> {
    let Some(value) = flag_values(call, long).last() else {
        return Ok(None);
    };
    Ok(Some(Spanned {
        item: value.as_int()?,
        span: value.span(),
    }))
}

/// Reads `-u/--until` and `-c/--count`, which are mutually exclusive.
fn termination(
    call: &EvaluatedCall,
    context: &Context,
) -> Result<parse::Termination, LabeledError> {
    let until = flag_values(call, "until").last();
    let count = last_int(call, "count")?;
    // `if let` with a tuple pattern matches only when both flags are present.
    if let (Some(until), Some(count)) = (&until, &count) {
        return Err(
            LabeledError::new("the -u/--until flag cannot be used with -c/--count")
                .with_label("--until given here", until.span())
                .with_label("--count given here", count.span),
        );
    }
    // `transpose` turns an `Option<Result<T>>` into a `Result<Option<T>>`, so
    // `?` can propagate a parse error while a missing flag stays `None`.
    let until = until
        .map(|value| {
            datetime::from_value_flexible(value, context).map_err(|mut error| {
                error.msg = format!("-u/--until: {}", error.msg);
                error
            })
        })
        .transpose()?;
    let count_span = count.as_ref().map_or(call.head, |count| count.span);
    parse::Termination::new(until, count.map(|count| count.item))
        .map_err(|error| flag_error("-c/--count", error, count_span))
}

/// Builds the recurrence rule the call describes and returns its datetimes,
/// already limited by `--count`.
///
/// The iterator owns the rule, so it can outlive this call inside a Nushell
/// stream; without `--count` or `--until` it runs to Jiff's maximum datetime.
fn sequence(call: &EvaluatedCall, context: &Context) -> Result<Take<RecurrenceIter>, LabeledError> {
    let frequency: Spanned<String> = call.req(0)?;
    let frequency: Frequency = frequency.item.parse().map_err(|error: anyhow::Error| {
        LabeledError::new(format!("{error:#}")).with_label("invalid frequency", frequency.span)
    })?;
    let start = match call.opt::<Value>(1)? {
        Some(value) => datetime::from_value_flexible(&value, context)?,
        None => context.now().clone(),
    };
    let termination = termination(call, context)?;

    let mut builder = RecurrenceRule::builder(frequency, start);
    if let Some(interval) = last_int(call, "interval")? {
        let increment = parse::interval(interval.item)
            .map_err(|error| flag_error("-i/--interval", error, interval.span))?;
        builder.interval(increment);
    }
    for flag in LIST_FLAGS {
        let label = flag_label(flag.long, flag.short);
        for value in flag_values(call, flag.long) {
            (flag.apply)(&mut builder, &list_text(value)?)
                .map_err(|error| flag_error(&label, error, value.span()))?;
        }
    }
    if let Some(week_start) = flag_values(call, "week-start").last() {
        let weekday = parse::weekday(week_start.as_str()?)
            .map_err(|error| flag_error("--week-start", error, week_start.span()))?;
        builder.week_start(weekday);
    }
    if let Some(until) = termination.until() {
        builder.until(until.clone());
    }
    let rule = builder.build().map_err(|error| {
        LabeledError::new(format!("{error:#}")).with_label("invalid recurrence rule", call.head)
    })?;
    Ok(rule.into_iter().take(termination.count()))
}

/// Generate a sequence of datetimes using RFC 5545 recurrence rules.
///
/// Datetimes are generated in chronological order at the given frequency from
/// the starting point (the current time when omitted). The result is a stream:
/// unless `-c/--count` or `-u/--until` is given it runs to Jiff's maximum
/// datetime, and `| first N` stops it early.
pub struct DtSeq;

impl PluginCommand for DtSeq {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt seq"
    }

    fn signature(&self) -> Signature {
        let mut signature = Signature::build(self.name())
            .param(
                flags::completed_positional(
                    "frequency",
                    SyntaxShape::String,
                    "How often the sequence repeats: yearly, monthly, weekly, daily, hourly, \
                     minutely or secondly (abbreviations such as `mo`, `d` or `h` work too)",
                    FREQUENCIES,
                )
                .required(),
            )
            .param(
                flags::completed_positional(
                    "datetime",
                    SyntaxShape::Any,
                    "The first datetime of the sequence (default: now)",
                    datetime::KEYWORDS,
                )
                .optional(),
            )
            .named(
                "interval",
                SyntaxShape::Int,
                "Repeat every N frequency units, e.g. `-i 2` with monthly is every other \
                 month (default: 1)",
                Some('i'),
            )
            .param(flags::completed_flag(
                "until",
                Some('u'),
                SyntaxShape::Any,
                "Repeat the sequence until this datetime (inclusive); conflicts with -c/--count",
                datetime::KEYWORDS,
            ))
            .named(
                "count",
                SyntaxShape::Int,
                "Generate this many datetimes; zero gives an empty sequence; conflicts with \
                 -u/--until",
                Some('c'),
            )
            .param(flags::completed_flag(
                "week-start",
                None,
                SyntaxShape::String,
                "The weekday on which weeks start (default: Monday)",
                flags::WEEKDAYS,
            ));
        for flag in LIST_FLAGS {
            // String first, so `5..7` and `-1-fri` stay text; `Int` lets an
            // integer variable such as `-d $day` through the parser.
            let shape = SyntaxShape::OneOf(vec![SyntaxShape::String, SyntaxShape::Int]);
            signature = match flag.completions {
                Some(completions) => signature.param(flags::completed_flag(
                    flag.long,
                    flag.short,
                    shape,
                    flag.description,
                    completions,
                )),
                None => signature.named(flag.long, shape, flag.description, flag.short),
            };
        }
        signature
            .input_output_types(vec![(Type::Nothing, Type::List(Box::new(Type::Date)))])
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Generate a sequence of datetimes using RFC 5545 recurrence rules"
    }

    fn extra_description(&self) -> &str {
        "List flags take one value, a range such as `5..7` or `mon..fri`, or a comma separated \
         mix such as `2,5..7,12`; one comma separated list is the clearest way to give several \
         values. As in bttf, a list flag may also be repeated (`-m 2 -m 5`) and its values add \
         up, while a repeated non-list flag keeps its last value. Depending on the frequency a \
         list either expands the datetimes generated in each interval (e.g. `--day` at monthly \
         frequency) or limits them (e.g. `--day` at daily frequency). Dates that do not exist, \
         such as February 30, are skipped, as are local times that fall in a daylight saving \
         gap; a local time that occurs twice is emitted at both offsets. Datetimes accept the \
         same flexible forms as other dt commands, so `--until 3mo` means three months from \
         now. Quote datetimes such as `'2025-03-09T00:00'`: unquoted, Nushell reads them as its \
         own date values, which carry only a fixed offset (UTC when none is written), so the \
         system time zone and its daylight saving rules are lost."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec![
            "sequence",
            "recurrence",
            "rrule",
            "rfc5545",
            "ical",
            "repeat",
            "schedule",
            "calendar",
        ]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let list = |texts: &[&str]| {
            Value::test_list(texts.iter().map(|text| Value::test_string(*text)).collect())
        };
        vec![
            Example {
                example: "dt seq monthly '2025-04-15T12:00' --week-day fri --day 13 \
                          --count 5 | dt format -z system -f '%a %F %T %:z %Q'",
                description: "Find the next five Friday the 13ths",
                result: Some(list(&[
                    "Fri 2025-06-13 12:00:00 -04:00 America/New_York",
                    "Fri 2026-02-13 12:00:00 -05:00 America/New_York",
                    "Fri 2026-03-13 12:00:00 -04:00 America/New_York",
                    "Fri 2026-11-13 12:00:00 -05:00 America/New_York",
                    "Fri 2027-08-13 12:00:00 -04:00 America/New_York",
                ])),
            },
            Example {
                example: "dt seq daily '2025-04-18' -w mon,wed,fri -H 8 -M 30 \
                          --until '2025-05-01' | dt format -z system -f '%a %F %T %:z %Q'",
                description: "Schedule something every Monday, Wednesday and Friday at 8:30 \
                              until May",
                result: Some(list(&[
                    "Fri 2025-04-18 08:30:00 -04:00 America/New_York",
                    "Mon 2025-04-21 08:30:00 -04:00 America/New_York",
                    "Wed 2025-04-23 08:30:00 -04:00 America/New_York",
                    "Fri 2025-04-25 08:30:00 -04:00 America/New_York",
                    "Mon 2025-04-28 08:30:00 -04:00 America/New_York",
                    "Wed 2025-04-30 08:30:00 -04:00 America/New_York",
                ])),
            },
            Example {
                example: "dt seq monthly '2025-04-15T12:00' -w mon..fri \
                          --set-position -1 -c 3 | dt format -z system -f '%a %F %T %:z %Q'",
                description: "Find the last workday of each month",
                result: Some(list(&[
                    "Wed 2025-04-30 12:00:00 -04:00 America/New_York",
                    "Fri 2025-05-30 12:00:00 -04:00 America/New_York",
                    "Mon 2025-06-30 12:00:00 -04:00 America/New_York",
                ])),
            },
            Example {
                example: "dt seq monthly '2025-04-15T12:00' --interval 2 -w -1-sat -c 4 | dt format -z system -f '%a %F %T %:z %Q'",
                description: "Find the last Saturday of every other month",
                result: Some(list(&[
                    "Sat 2025-04-26 12:00:00 -04:00 America/New_York",
                    "Sat 2025-06-28 12:00:00 -04:00 America/New_York",
                    "Sat 2025-08-30 12:00:00 -04:00 America/New_York",
                    "Sat 2025-10-25 12:00:00 -04:00 America/New_York",
                ])),
            },
            Example {
                example: "dt seq yearly '2025-01-01' -m jan..mar -d 1,-1 -c 4 | dt format -z system -f '%a %F %T %:z %Q'",
                description: "Find the first and last day of each month in the first quarter",
                result: Some(list(&[
                    "Wed 2025-01-01 00:00:00 -05:00 America/New_York",
                    "Fri 2025-01-31 00:00:00 -05:00 America/New_York",
                    "Sat 2025-02-01 00:00:00 -05:00 America/New_York",
                    "Fri 2025-02-28 00:00:00 -05:00 America/New_York",
                ])),
            },
            Example {
                example: "dt seq yearly '2024-02-29' -c 3 | dt format -z system -f '%a %F %T %:z %Q'",
                description: "Repeat a leap day, skipping years without one",
                result: Some(list(&[
                    "Thu 2024-02-29 00:00:00 -05:00 America/New_York",
                    "Tue 2028-02-29 00:00:00 -05:00 America/New_York",
                    "Sun 2032-02-29 00:00:00 -05:00 America/New_York",
                ])),
            },
            Example {
                example: "dt seq hourly '2025-03-09T00:00' -c 4 | dt format -z system -f '%a %F %T %:z %Q'",
                description: "Skip the hour that daylight saving time removes",
                result: Some(list(&[
                    "Sun 2025-03-09 00:00:00 -05:00 America/New_York",
                    "Sun 2025-03-09 01:00:00 -05:00 America/New_York",
                    "Sun 2025-03-09 03:00:00 -04:00 America/New_York",
                    "Sun 2025-03-09 04:00:00 -04:00 America/New_York",
                ])),
            },
            Example {
                example: "(dt seq yearly '2025-01-01' -m nov -w 4-thu -c 1).0",
                description: "Find the next US Thanksgiving, the fourth Thursday of November",
                result: Some(datetime::example(
                    "2025-11-27T00:00:00-05:00[America/New_York]",
                )),
            },
            Example {
                example: "dt seq daily | first 3",
                description: "Take the first three days of an unbounded sequence starting now",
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
        let head = call.head;
        // `move` hands `head` to the closure, which the stream keeps after `run` returns.
        let datetimes =
            sequence(call, &context)?.map(move |datetime| datetime::to_value(&datetime, head));
        Ok(PipelineData::list_stream(
            ListStream::new(datetimes, head, engine.signals().clone()),
            None,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        let now = "2025-04-15T12:00:00-04:00[America/New_York]"
            .parse()
            .expect("valid datetime");
        Context::new(now)
    }

    fn call(frequency: &str, start: Option<&str>) -> EvaluatedCall {
        let mut call = EvaluatedCall::new(Span::test_data());
        call.add_positional(Value::test_string(frequency));
        if let Some(start) = start {
            call.add_positional(Value::test_string(start));
        }
        call
    }

    fn with(mut call: EvaluatedCall, flag: &str, value: Value) -> EvaluatedCall {
        call.add_named(
            Spanned {
                item: flag,
                span: Span::test_data(),
            },
            value,
        );
        call
    }

    fn render(call: &EvaluatedCall) -> Vec<String> {
        sequence(call, &context())
            .expect("valid rule")
            .map(|datetime| datetime.to_string())
            .collect()
    }

    fn error(call: &EvaluatedCall) -> String {
        match sequence(call, &context()) {
            Ok(_) => panic!("expected an error"),
            Err(error) => error.msg,
        }
    }

    #[test]
    fn flag_labels_match_bttf() {
        assert_eq!(flag_label("month", Some('m')), "-m/--month");
        assert_eq!(flag_label("week", None), "--week");
        let labels: Vec<String> = LIST_FLAGS
            .iter()
            .map(|flag| flag_label(flag.long, flag.short))
            .collect();
        assert_eq!(
            labels,
            [
                "-m/--month",
                "--week",
                "--doy",
                "-d/--day",
                "-w/--week-day",
                "-H/--hour",
                "-M/--minute",
                "-S/--second",
                "--set-position",
            ]
        );
    }

    #[test]
    fn list_text_accepts_strings_and_integers() {
        assert_eq!(
            list_text(&Value::test_string("1..3")).ok(),
            Some("1..3".into())
        );
        assert_eq!(list_text(&Value::test_int(-1)).ok(), Some("-1".into()));
        assert!(list_text(&Value::test_bool(true)).is_err());
    }

    #[test]
    fn friday_the_13th() {
        let call = with(
            call("monthly", Some("2025-04-15T12:00")),
            "week-day",
            Value::test_string("fri"),
        );
        let call = with(call, "day", Value::test_int(13));
        let call = with(call, "count", Value::test_int(2));
        assert_eq!(
            render(&call),
            [
                "2025-06-13T12:00:00-04:00[America/New_York]",
                "2026-02-13T12:00:00-05:00[America/New_York]",
            ]
        );
    }

    #[test]
    fn start_defaults_to_now_and_is_unbounded() {
        let first: Vec<String> = sequence(&call("daily", None), &context())
            .expect("valid rule")
            .take(2)
            .map(|datetime| datetime.to_string())
            .collect();
        assert_eq!(
            first,
            [
                "2025-04-15T12:00:00-04:00[America/New_York]",
                "2025-04-16T12:00:00-04:00[America/New_York]",
            ]
        );
    }

    #[test]
    fn until_is_inclusive_and_relative_to_now() {
        let call = with(call("daily", None), "until", Value::test_string("2d"));
        assert_eq!(
            render(&call),
            [
                "2025-04-15T12:00:00-04:00[America/New_York]",
                "2025-04-16T12:00:00-04:00[America/New_York]",
                "2025-04-17T12:00:00-04:00[America/New_York]",
            ]
        );
    }

    #[test]
    fn errors_name_the_flag_like_bttf() {
        let bad_month = with(call("monthly", None), "month", Value::test_string("13"));
        assert_eq!(
            error(&bad_month),
            "-m/--month: failed to parse `13` within sequence `13`: \
             failed to parse `13` as a single signed integer"
        );
        let bad_week_start = with(
            call("monthly", None),
            "week-start",
            Value::test_string("foo"),
        );
        assert_eq!(
            error(&bad_week_start),
            "--week-start: unrecognized weekday: `foo`"
        );
        let bad_until = with(call("daily", None), "until", Value::test_string("foo"));
        assert_eq!(
            error(&bad_until),
            "-u/--until: Invalid datetime: unrecognized datetime `foo`"
        );
        let negative_count = with(call("daily", None), "count", Value::test_int(-1));
        assert_eq!(
            error(&negative_count),
            "-c/--count: count value of `-1` is invalid (count must be greater than or equal to 0)"
        );
        assert_eq!(
            error(&call("bogus", None)),
            "unrecognized frequency: `bogus`"
        );
    }

    #[test]
    fn repeated_flags_behave_like_bttf() {
        // `yearly -m 5 -m 2 -c 4` in bttf: list values add up.
        let months = with(call("yearly", None), "month", Value::test_int(5));
        let months = with(months, "month", Value::test_string("2"));
        let months = with(months, "count", Value::test_int(4));
        assert_eq!(
            render(&months),
            [
                "2025-05-15T12:00:00-04:00[America/New_York]",
                "2026-02-15T12:00:00-05:00[America/New_York]",
                "2026-05-15T12:00:00-04:00[America/New_York]",
                "2027-02-15T12:00:00-05:00[America/New_York]",
            ]
        );
        // `daily -c 2 -c 3` in bttf: the last value wins.
        let counts = with(call("daily", None), "count", Value::test_int(2));
        let counts = with(counts, "count", Value::test_int(3));
        assert_eq!(render(&counts).len(), 3);
    }

    #[test]
    fn until_and_count_conflict() {
        let both = with(call("daily", None), "until", Value::test_string("2d"));
        let both = with(both, "count", Value::test_int(1));
        assert_eq!(
            error(&both),
            "the -u/--until flag cannot be used with -c/--count"
        );
    }

    #[test]
    fn rule_errors_come_from_the_builder() {
        let zero = with(call("monthly", None), "interval", Value::test_int(0));
        assert_eq!(
            error(&zero),
            "interval value of `0` is invalid (interval must be greater than or equal to 1)"
        );
        let numbered = with(call("daily", None), "week-day", Value::test_string("1-fri"));
        assert_eq!(
            error(&numbered),
            "numbered weekday `1-Fri` is only allowed at yearly or monthly frequencies"
        );
    }
}
