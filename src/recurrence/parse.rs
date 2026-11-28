// Ported from bttf (https://github.com/BurntSushi/bttf): the value parsers in
// `src/args/flags.rs` (`Month`, `Weekday`, `CommaSequence`, `NumberRange`,
// `ByWeekdays`), the `FromStr` impls in `src/ical.rs` and `Termination` in
// `src/cmd/time/seq.rs`. Copyright (c) Andrew Gallant, dual-licensed
// MIT OR Unlicense.

//! Parsers for the values of `time seq` flags.
//!
//! Each function turns the text a user typed for one flag into a value that
//! can be passed straight to the matching [`RecurrenceRuleBuilder`] method.
//! The syntax and error messages are the same as bttf's `time seq`, except
//! that messages do not start with the flag name (bttf prints
//! `-m/--month: ...`). Callers should attach the flag name or its span.
//!
//! List flags all share one syntax: comma separated items, where each item is
//! a single value or an inclusive `start..end` range with `start <= end`.
//! For example, `2,5..7,12` means 2, 5, 6, 7 and 12. Values are only checked
//! against their legal range (e.g. hours `0..=23`) later, by
//! [`RecurrenceRuleBuilder::build`].
//!
//! [`RecurrenceRuleBuilder`]: super::RecurrenceRuleBuilder
//! [`RecurrenceRuleBuilder::build`]: super::RecurrenceRuleBuilder::build

use std::{ops::RangeInclusive, str::FromStr};

use {
    anyhow::Context,
    jiff::{ZonedDateTime, civil::Weekday},
};

use super::{ByWeekday, Either, Frequency, IntoByWeekdayIter};

// `FromStr` is Rust's equivalent of a `from_string` class method; it is what
// `"monthly".parse::<Frequency>()` calls.
impl FromStr for Frequency {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> anyhow::Result<Frequency> {
        // This is what's recognized by the friendly duration format.
        let unit = match &*s.to_lowercase() {
            "yearly" | "year" | "yr" | "y" => Frequency::Yearly,
            "monthly" | "month" | "mo" => Frequency::Monthly,
            "weekly" | "week" | "wk" | "w" => Frequency::Weekly,
            "daily" | "day" | "d" => Frequency::Daily,
            "hourly" | "hour" | "hr" | "h" => Frequency::Hourly,
            "minutely" | "minute" | "min" | "m" => Frequency::Minutely,
            "secondly" | "second" | "sec" | "s" => Frequency::Secondly,
            unk => anyhow::bail!("unrecognized frequency: `{unk}`"),
        };
        Ok(unit)
    }
}

impl FromStr for ByWeekday {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> anyhow::Result<ByWeekday> {
        // Split on the *last* `-`, so `-1-fri` becomes `("-1", "fri")`.
        let Some((nth, name)) = s.rsplit_once("-") else {
            return Ok(ByWeekday::Any(weekday(s)?));
        };
        let nth = nth
            .parse()
            .with_context(|| format!("failed to parse `{nth}` as integer weekday number"))?;
        Ok(ByWeekday::Numbered {
            nth,
            weekday: weekday(name)?,
        })
    }
}

/// Parses a single day of the week, ignoring case. This is the value of
/// `--week-start`.
///
/// # Arguments
///
/// * `s` - One of `sunday`/`sun`/`su`, `monday`/`mon`/`mo`,
///   `tuesday`/`tues`/`tue`/`tu`, `wednesday`/`wed`/`we`,
///   `thursday`/`thurs`/`thu`/`th`, `friday`/`fri`/`fr` or
///   `saturday`/`sat`/`sa`.
///
/// # Returns
///
/// The matching Jiff weekday, ready for
/// [`RecurrenceRuleBuilder::week_start`](super::RecurrenceRuleBuilder::week_start).
///
/// # Errors
///
/// Returns an "unrecognized weekday" error, quoting `s` in lowercase, for
/// anything else.
pub fn weekday(s: &str) -> anyhow::Result<Weekday> {
    let weekday = match &*s.to_ascii_lowercase() {
        "sunday" | "sun" | "su" => Weekday::Sunday,
        "monday" | "mon" | "mo" => Weekday::Monday,
        "tuesday" | "tues" | "tue" | "tu" => Weekday::Tuesday,
        "wednesday" | "wed" | "we" => Weekday::Wednesday,
        "thursday" | "thurs" | "thu" | "th" => Weekday::Thursday,
        "friday" | "fri" | "fr" => Weekday::Friday,
        "saturday" | "sat" | "sa" => Weekday::Saturday,
        unk => anyhow::bail!("unrecognized weekday: `{unk}`"),
    };
    Ok(weekday)
}

/// Parses the value of `-m/--month`: a list of months of the year.
///
/// Each month is an integer (`1..=12`, leading zeros allowed) or an English
/// name or abbreviation ignoring case (`jan`, `February`, `sept`, ...).
/// Ranges may mix the two, e.g. `jan..3`.
///
/// # Returns
///
/// Inclusive ranges of month numbers for
/// [`RecurrenceRuleBuilder::by_month`](super::RecurrenceRuleBuilder::by_month).
///
/// # Errors
///
/// Returns an error when an item is not a month, or a range has its start
/// after its end.
///
/// # Examples
///
/// ```
/// use nu_plugin_dt::recurrence::parse::month_list;
///
/// assert_eq!(month_list("2,may..7,Dec")?, vec![2..=2, 5..=7, 12..=12]);
/// # Ok::<(), anyhow::Error>(())
/// ```
pub fn month_list(s: &str) -> anyhow::Result<Vec<RangeInclusive<i8>>> {
    let ranges = comma_sequence(s, number_range::<Month, _>)?;
    // `.0` reads the `i8` inside the `Month` newtype.
    Ok(ranges
        .into_iter()
        .map(|r| r.start().0..=r.end().0)
        .collect())
}

/// Parses the value of `--week`: a list of week numbers (`1..=53` or
/// `-53..=-1`, where negative weeks count back from the end of the year).
///
/// # Returns
///
/// Inclusive ranges for
/// [`RecurrenceRuleBuilder::by_week`](super::RecurrenceRuleBuilder::by_week).
///
/// # Errors
///
/// Returns an error when an item is not an `i8` or a range is reversed.
pub fn week_list(s: &str) -> anyhow::Result<Vec<RangeInclusive<i8>>> {
    number_list(s)
}

/// Parses the value of `--doy`: a list of days of the year (`1..=366` or
/// `-366..=-1`).
///
/// # Returns
///
/// Inclusive ranges for
/// [`RecurrenceRuleBuilder::by_year_day`](super::RecurrenceRuleBuilder::by_year_day).
///
/// # Errors
///
/// Returns an error when an item is not an `i16` or a range is reversed.
pub fn year_day_list(s: &str) -> anyhow::Result<Vec<RangeInclusive<i16>>> {
    number_list(s)
}

/// Parses the value of `-d/--day`: a list of days of the month (`1..=31` or
/// `-31..=-1`).
///
/// # Returns
///
/// Inclusive ranges for
/// [`RecurrenceRuleBuilder::by_month_day`](super::RecurrenceRuleBuilder::by_month_day).
///
/// # Errors
///
/// Returns an error when an item is not an `i8` or a range is reversed.
pub fn month_day_list(s: &str) -> anyhow::Result<Vec<RangeInclusive<i8>>> {
    number_list(s)
}

/// Parses the value of `-w/--week-day`: a list of days of the week.
///
/// Each item is a weekday (see [`weekday`]), a range of weekdays such as
/// `mon..fri` or `fri..mon` (which wraps around the weekend), or a single
/// numbered weekday such as `1-fri` (first Friday) or `-1-fri` (last
/// Friday). Numbered weekdays cannot appear in a range.
///
/// # Returns
///
/// Every weekday named, with ranges expanded, for
/// [`RecurrenceRuleBuilder::by_week_day`](super::RecurrenceRuleBuilder::by_week_day).
///
/// # Errors
///
/// Returns an error when an item is not a weekday, its number is not an
/// `i8`, or a range uses a numbered weekday.
///
/// # Examples
///
/// ```
/// use jiff::civil::Weekday;
/// use nu_plugin_dt::recurrence::{ByWeekday, parse::week_day_list};
///
/// assert_eq!(
///     week_day_list("sat..sun,-1-fri")?,
///     vec![
///         ByWeekday::Any(Weekday::Saturday),
///         ByWeekday::Any(Weekday::Sunday),
///         ByWeekday::Numbered { nth: -1, weekday: Weekday::Friday },
///     ],
/// );
/// # Ok::<(), anyhow::Error>(())
/// ```
pub fn week_day_list(s: &str) -> anyhow::Result<Vec<ByWeekday>> {
    let items = comma_sequence(s, ByWeekdays::parse)?;
    // `flat_map` is like a nested comprehension: each item yields one or
    // more weekdays and they are concatenated into one `Vec`.
    Ok(items
        .into_iter()
        .flat_map(ByWeekdays::into_by_weekday_iter)
        .collect())
}

/// Parses the value of `-H/--hour`: a list of hours of the day (`0..=23`).
///
/// # Returns
///
/// Inclusive ranges for
/// [`RecurrenceRuleBuilder::by_hour`](super::RecurrenceRuleBuilder::by_hour).
///
/// # Errors
///
/// Returns an error when an item is not an `i8` or a range is reversed.
pub fn hour_list(s: &str) -> anyhow::Result<Vec<RangeInclusive<i8>>> {
    number_list(s)
}

/// Parses the value of `-M/--minute`: a list of minutes of the hour
/// (`0..=59`).
///
/// # Returns
///
/// Inclusive ranges for
/// [`RecurrenceRuleBuilder::by_minute`](super::RecurrenceRuleBuilder::by_minute).
///
/// # Errors
///
/// Returns an error when an item is not an `i8` or a range is reversed.
pub fn minute_list(s: &str) -> anyhow::Result<Vec<RangeInclusive<i8>>> {
    number_list(s)
}

/// Parses the value of `-S/--second`: a list of seconds of the minute
/// (`0..=59`).
///
/// # Returns
///
/// Inclusive ranges for
/// [`RecurrenceRuleBuilder::by_second`](super::RecurrenceRuleBuilder::by_second).
///
/// # Errors
///
/// Returns an error when an item is not an `i8` or a range is reversed.
pub fn second_list(s: &str) -> anyhow::Result<Vec<RangeInclusive<i8>>> {
    number_list(s)
}

/// Parses the value of `--set-position`: a list of positions within each
/// interval's set of datetimes (`1..=366` or `-366..=-1`).
///
/// # Returns
///
/// Inclusive ranges for
/// [`RecurrenceRuleBuilder::by_set_position`](super::RecurrenceRuleBuilder::by_set_position).
///
/// # Errors
///
/// Returns an error when an item is not an `i32` or a range is reversed.
pub fn set_position_list(s: &str) -> anyhow::Result<Vec<RangeInclusive<i32>>> {
    number_list(s)
}

/// Converts the value of `-i/--interval` to the type the builder takes.
///
/// Values that fit are passed through unchanged; whether they are at least
/// `1` is checked by [`RecurrenceRuleBuilder::build`](super::RecurrenceRuleBuilder::build).
///
/// # Errors
///
/// Returns an error when `value` does not fit in an `i32`.
pub fn interval(value: i64) -> anyhow::Result<i32> {
    i32::try_from(value).map_err(|_| {
        anyhow::anyhow!(
            "interval value of `{value}` is invalid \
             (interval must be in range 1..={max})",
            max = i32::MAX,
        )
    })
}

/// When a `time seq` sequence stops: never, after a datetime, or after a
/// number of datetimes.
#[derive(Clone, Debug, PartialEq)]
pub enum Termination {
    /// Neither `--until` nor `--count` was given: generate datetimes up to
    /// Jiff's maximum.
    Never,
    /// Stop after this datetime (inclusive).
    Until(ZonedDateTime),
    /// Stop after this many datetimes.
    Count(usize),
}

impl Termination {
    /// Combines the `-u/--until` and `-c/--count` flags.
    ///
    /// # Arguments
    ///
    /// * `until` - The already parsed `--until` datetime, if given.
    /// * `count` - The `--count` value, if given. Zero is allowed and yields
    ///   an empty sequence.
    ///
    /// # Returns
    ///
    /// The termination condition. Pass [`Termination::until`] to
    /// [`RecurrenceRuleBuilder::until`](super::RecurrenceRuleBuilder::until)
    /// and [`Termination::count`] to `Iterator::take`.
    ///
    /// # Errors
    ///
    /// Returns an error when both flags are given, or `count` is negative.
    pub fn new(until: Option<ZonedDateTime>, count: Option<i64>) -> anyhow::Result<Termination> {
        match (until, count) {
            (Some(_), Some(_)) => {
                anyhow::bail!("the -u/--until flag cannot be used with -c/--count",)
            }
            (Some(until), None) => Ok(Termination::Until(until)),
            (None, Some(count)) => {
                let count = usize::try_from(count).map_err(|_| {
                    anyhow::anyhow!(
                        "count value of `{count}` is invalid \
                         (count must be greater than or equal to 0)",
                    )
                })?;
                Ok(Termination::Count(count))
            }
            (None, None) => Ok(Termination::Never),
        }
    }

    /// Returns the datetime to stop after, if this is
    /// [`Termination::Until`].
    pub fn until(&self) -> Option<&ZonedDateTime> {
        match self {
            Termination::Until(until) => Some(until),
            Termination::Never | Termination::Count(_) => None,
        }
    }

    /// Returns a finite count on how many datetimes should be emitted.
    ///
    /// If no finite count can be determined then `usize::MAX` is returned.
    pub fn count(&self) -> usize {
        match *self {
            Termination::Never | Termination::Until(_) => usize::MAX,
            Termination::Count(count) => count,
        }
    }
}

/// A month number in `1..=12`, parsed from digits or an English name.
///
/// This is a "newtype": a one-field struct that gives an `i8` its own
/// parsing rules. It derives `PartialOrd` so ranges can check
/// `start <= end`.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
struct Month(i8);

impl FromStr for Month {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> anyhow::Result<Month> {
        if s.chars().all(|c| c.is_ascii_digit()) {
            let month = s
                .parse::<i8>()
                .with_context(|| format!("failed to parse `{s}` as an integer month"))?;
            anyhow::ensure!(
                (1..=12).contains(&month),
                "parsed `{month}` as an integer month, but it's not \
                 in the required range of `1..=12`",
            );
            return Ok(Month(month));
        }
        let month = match &*s.to_lowercase() {
            "january" | "jan" => 1,
            "february" | "feb" => 2,
            "march" | "mar" => 3,
            "april" | "apr" => 4,
            "may" => 5,
            "june" | "jun" => 6,
            "july" | "jul" => 7,
            "august" | "aug" => 8,
            "september" | "sept" | "sep" => 9,
            "october" | "oct" => 10,
            "november" | "nov" => 11,
            "december" | "dec" => 12,
            unk => anyhow::bail!("unrecognized month name/number: `{unk}`"),
        };
        Ok(Month(month))
    }
}

/// One item of a `-w/--week-day` list.
///
/// Specifically, a range of weekdays is allowed, but a ranged of *numbered*
/// weekdays is not. For numbered weekdays, only a singleton is allowed.
///
/// Also, this doesn't have any restrictions on the ranges parsed since any
/// day of the week might be the "start."
#[derive(Clone, Copy, Debug)]
enum ByWeekdays {
    /// A range implies that the start/end points *must* not be numbered.
    Range { start: Weekday, end: Weekday },
    /// A singleton weekday, which may be numbered.
    Singleton(ByWeekday),
}

impl ByWeekdays {
    /// Parses `start[..end]`, where `start` and `end` are weekdays, or a
    /// single (possibly numbered) weekday.
    fn parse(s: &str) -> anyhow::Result<ByWeekdays> {
        let Some((start, end)) = s.split_once("..") else {
            let singleton = s.parse::<ByWeekday>().with_context(|| {
                format!(
                    "failed to parse `{s}` as a \
                     single weekday or numbered weekday"
                )
            })?;
            return Ok(ByWeekdays::Singleton(singleton));
        };

        let start = start.parse::<ByWeekday>().with_context(|| {
            format!(
                "failed to parse `{start}` \
                 as a single weekday within the range `{s}`"
            )
        })?;
        let end = end.parse::<ByWeekday>().with_context(|| {
            format!(
                "failed to parse `{end}` \
                 as a single weekday within the range `{s}`"
            )
        })?;

        let start = match start {
            ByWeekday::Any(weekday) => weekday,
            ByWeekday::Numbered { .. } => {
                anyhow::bail!("numbered weekday `{start}` is not allowed in a range",)
            }
        };
        let end = match end {
            ByWeekday::Any(weekday) => weekday,
            ByWeekday::Numbered { .. } => {
                anyhow::bail!("numbered weekday `{end}` is not allowed in a range",)
            }
        };

        Ok(ByWeekdays::Range { start, end })
    }
}

impl IntoByWeekdayIter for ByWeekdays {
    fn into_by_weekday_iter(self) -> impl Iterator<Item = ByWeekday> {
        match self {
            ByWeekdays::Range { start, end } => Either::Left((start..=end).into_by_weekday_iter()),
            ByWeekdays::Singleton(singleton) => Either::Right(std::iter::once(singleton)),
        }
    }
}

/// Parses a comma separated list of integer items or ranges.
fn number_list<T, E>(s: &str) -> anyhow::Result<Vec<RangeInclusive<T>>>
where
    T: FromStr<Err = E> + Copy + PartialOrd,
    Result<T, E>: Context<T, E>,
{
    comma_sequence(s, number_range::<T, E>)
}

/// Splits `s` on `,` and parses every item with `parse_item`.
///
/// There is no support for quoting or escaping commas. An empty `s` is a
/// single empty item, so it is reported as a failed item rather than as an
/// empty list.
fn comma_sequence<T>(
    s: &str,
    parse_item: impl Fn(&str) -> anyhow::Result<T>,
) -> anyhow::Result<Vec<T>> {
    // Collecting an iterator of `Result`s into `Result<Vec<_>, _>` stops at
    // the first error, the way a loop with an early `return` would.
    s.split(',')
        .map(|item| {
            // `{err}` (not `{err:#}`) deliberately shows only the outermost
            // message of the item's error, matching upstream's output.
            parse_item(item).map_err(|err| {
                anyhow::anyhow!("failed to parse `{item}` within sequence `{s}`: {err}",)
            })
        })
        .collect()
}

/// Parses `start[..end]` as an inclusive range, or a single value `v` as
/// `v..=v`.
///
/// The `where` clause reads: `T` can be parsed from a string with error type
/// `E`, and anyhow's `.with_context()` is available on `Result<T, E>` (true
/// for standard library errors and for `anyhow::Error`).
fn number_range<T, E>(s: &str) -> anyhow::Result<RangeInclusive<T>>
where
    T: FromStr<Err = E> + Copy + PartialOrd,
    Result<T, E>: Context<T, E>,
{
    let Some((start, end)) = s.split_once("..") else {
        let start = s
            .parse::<T>()
            .with_context(|| format!("failed to parse `{s}` as a single signed integer"))?;
        return Ok(start..=start);
    };
    let start = start.parse::<T>().with_context(|| {
        format!(
            "failed to parse `{start}` \
             as a single signed integer within the range `{s}`"
        )
    })?;
    let end = end.parse::<T>().with_context(|| {
        format!(
            "failed to parse `{end}` \
             as a single signed integer within the range `{s}`"
        )
    })?;
    anyhow::ensure!(
        start <= end,
        "parsed ranges must have start <= end, but \
         `{s}` has start > end",
    );
    Ok(start..=end)
}

#[cfg(test)]
mod tests {
    use jiff::civil::Weekday::{Friday, Monday, Saturday, Sunday, Thursday, Tuesday, Wednesday};

    use super::*;
    use crate::recurrence::{RecurrenceRule, RecurrenceRuleBuilder};

    // Unless noted otherwise, expected error strings are what bttf's
    // `time seq` printed for the same value, minus its `-x/--flag: ` prefix.

    #[test]
    fn frequency_accepts_every_alias_in_any_case() {
        let cases = [
            (Frequency::Yearly, ["yearly", "year", "yr", "y"].as_slice()),
            (Frequency::Monthly, &["monthly", "month", "mo"]),
            (Frequency::Weekly, &["weekly", "week", "wk", "w"]),
            (Frequency::Daily, &["daily", "day", "d"]),
            (Frequency::Hourly, &["hourly", "hour", "hr", "h"]),
            (Frequency::Minutely, &["minutely", "minute", "min", "m"]),
            (Frequency::Secondly, &["secondly", "second", "sec", "s"]),
        ];
        for (expected, names) in cases {
            for name in names {
                assert_eq!(name.parse::<Frequency>().unwrap(), expected);
                let upper = name.to_uppercase();
                assert_eq!(upper.parse::<Frequency>().unwrap(), expected);
            }
        }
    }

    #[test]
    fn frequency_errors() {
        assert_eq!(
            err_text("FOO".parse::<Frequency>()),
            "unrecognized frequency: `foo`",
        );
        assert_eq!(
            err_text("".parse::<Frequency>()),
            "unrecognized frequency: ``",
        );
    }

    #[test]
    fn weekday_accepts_every_alias_in_any_case() {
        let cases = [
            (Sunday, ["sunday", "sun", "su"].as_slice()),
            (Monday, &["monday", "mon", "mo"]),
            (Tuesday, &["tuesday", "tues", "tue", "tu"]),
            (Wednesday, &["wednesday", "wed", "we"]),
            (Thursday, &["thursday", "thurs", "thu", "th"]),
            (Friday, &["friday", "fri", "fr"]),
            (Saturday, &["saturday", "sat", "sa"]),
        ];
        for (expected, names) in cases {
            for name in names {
                assert_eq!(weekday(name).unwrap(), expected);
                assert_eq!(weekday(&name.to_uppercase()).unwrap(), expected);
            }
        }
    }

    #[test]
    fn weekday_errors() {
        assert_eq!(err_text(weekday("foo")), "unrecognized weekday: `foo`");
        assert_eq!(err_text(weekday("FOO")), "unrecognized weekday: `foo`");
        assert_eq!(err_text(weekday("")), "unrecognized weekday: ``");
    }

    #[test]
    fn month_list_values() {
        assert_eq!(
            month_list("2,5..7,12").unwrap(),
            vec![2..=2, 5..=7, 12..=12],
        );
        assert_eq!(month_list("jan..mar").unwrap(), vec![1..=3]);
        assert_eq!(month_list("jan..3").unwrap(), vec![1..=3]);
        assert_eq!(month_list("DEC").unwrap(), vec![12..=12]);
        assert_eq!(month_list("Sept").unwrap(), vec![9..=9]);
        assert_eq!(month_list("00012").unwrap(), vec![12..=12]);
        let names = "january,february,march,april,may,june,july,august,\
                     september,october,november,december";
        let expected: Vec<_> = (1..=12).map(|m| m..=m).collect();
        assert_eq!(month_list(names).unwrap(), expected);
    }

    #[test]
    fn month_list_errors() {
        let cases = [
            (
                "13",
                "failed to parse `13` within sequence `13`: \
                 failed to parse `13` as a single signed integer",
            ),
            (
                "0",
                "failed to parse `0` within sequence `0`: \
                 failed to parse `0` as a single signed integer",
            ),
            (
                "foo",
                "failed to parse `foo` within sequence `foo`: \
                 failed to parse `foo` as a single signed integer",
            ),
            (
                "+5",
                "failed to parse `+5` within sequence `+5`: \
                 failed to parse `+5` as a single signed integer",
            ),
            (
                " 5",
                "failed to parse ` 5` within sequence ` 5`: \
                 failed to parse ` 5` as a single signed integer",
            ),
            (
                "2,x",
                "failed to parse `x` within sequence `2,x`: \
                 failed to parse `x` as a single signed integer",
            ),
            (
                "7..5",
                "failed to parse `7..5` within sequence `7..5`: parsed \
                 ranges must have start <= end, but `7..5` has start > end",
            ),
            (
                "mar..jan",
                "failed to parse `mar..jan` within sequence `mar..jan`: \
                 parsed ranges must have start <= end, but `mar..jan` has \
                 start > end",
            ),
            (
                "jan..13",
                "failed to parse `jan..13` within sequence `jan..13`: failed \
                 to parse `13` as a single signed integer within the range \
                 `jan..13`",
            ),
            (
                "5..",
                "failed to parse `5..` within sequence `5..`: failed to parse \
                 `` as a single signed integer within the range `5..`",
            ),
            (
                "..5",
                "failed to parse `..5` within sequence `..5`: failed to parse \
                 `` as a single signed integer within the range `..5`",
            ),
            (
                "1..2..3",
                "failed to parse `1..2..3` within sequence `1..2..3`: failed \
                 to parse `2..3` as a single signed integer within the range \
                 `1..2..3`",
            ),
            (
                ",",
                "failed to parse `` within sequence `,`: \
                 failed to parse `` as a single signed integer",
            ),
            (
                "",
                "failed to parse `` within sequence ``: \
                 failed to parse `` as a single signed integer",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(err_text(month_list(input)), expected, "input: {input}");
        }
    }

    #[test]
    fn number_lists_values() {
        assert_eq!(week_list("2,5..7,-1").unwrap(), vec![2..=2, 5..=7, -1..=-1],);
        assert_eq!(
            year_day_list("1,100..102,-1").unwrap(),
            vec![1..=1, 100..=102, -1..=-1],
        );
        assert_eq!(
            month_day_list("1,13..15,-1").unwrap(),
            vec![1..=1, 13..=15, -1..=-1],
        );
        assert_eq!(
            hour_list("0,13..15,23").unwrap(),
            vec![0..=0, 13..=15, 23..=23],
        );
        assert_eq!(
            minute_list("0,13..15,59").unwrap(),
            vec![0..=0, 13..=15, 59..=59],
        );
        assert_eq!(
            second_list("0,13..15,59").unwrap(),
            vec![0..=0, 13..=15, 59..=59],
        );
        assert_eq!(
            set_position_list("1,100..102,-1").unwrap(),
            vec![1..=1, 100..=102, -1..=-1],
        );
        assert_eq!(week_list("-3..-1").unwrap(), vec![-3..=-1]);
        // Legal ranges are enforced by the builder, not the parser.
        assert_eq!(hour_list("99").unwrap(), vec![99..=99]);
    }

    #[test]
    fn number_lists_errors() {
        assert_eq!(
            err_text(hour_list("200")),
            "failed to parse `200` within sequence `200`: \
             failed to parse `200` as a single signed integer",
        );
        assert_eq!(
            err_text(month_day_list("999")),
            "failed to parse `999` within sequence `999`: \
             failed to parse `999` as a single signed integer",
        );
        assert_eq!(
            err_text(month_day_list("1..x")),
            "failed to parse `1..x` within sequence `1..x`: failed to parse \
             `x` as a single signed integer within the range `1..x`",
        );
        assert_eq!(
            err_text(year_day_list("40000")),
            "failed to parse `40000` within sequence `40000`: \
             failed to parse `40000` as a single signed integer",
        );
        assert_eq!(
            err_text(set_position_list("1..x")),
            "failed to parse `1..x` within sequence `1..x`: failed to parse \
             `x` as a single signed integer within the range `1..x`",
        );
        assert_eq!(
            err_text(set_position_list("-2147483649")),
            "failed to parse `-2147483649` within sequence `-2147483649`: \
             failed to parse `-2147483649` as a single signed integer",
        );
        assert_eq!(
            err_text(week_list("5..2")),
            "failed to parse `5..2` within sequence `5..2`: parsed ranges \
             must have start <= end, but `5..2` has start > end",
        );
    }

    #[test]
    fn week_day_list_values() {
        let any = ByWeekday::Any;
        let nth = |nth, weekday| ByWeekday::Numbered { nth, weekday };
        assert_eq!(
            week_day_list("mon..wed").unwrap(),
            vec![any(Monday), any(Tuesday), any(Wednesday)],
        );
        assert_eq!(
            week_day_list("sun,tue..thu,sat").unwrap(),
            vec![
                any(Sunday),
                any(Tuesday),
                any(Wednesday),
                any(Thursday),
                any(Saturday),
            ],
        );
        assert_eq!(
            week_day_list("fri..mon").unwrap(),
            vec![any(Friday), any(Saturday), any(Sunday), any(Monday)],
        );
        assert_eq!(week_day_list("FRIDAY").unwrap(), vec![any(Friday)]);
        assert_eq!(week_day_list("1-fri").unwrap(), vec![nth(1, Friday)]);
        assert_eq!(week_day_list("-1-fri").unwrap(), vec![nth(-1, Friday)]);
        assert_eq!(
            week_day_list("3-tue,sat").unwrap(),
            vec![nth(3, Tuesday), any(Saturday)],
        );
        // `0` is rejected later, by the builder.
        assert_eq!(week_day_list("0-fri").unwrap(), vec![nth(0, Friday)]);
    }

    #[test]
    fn week_day_list_errors() {
        let cases = [
            (
                "1-fri..2-sat",
                "failed to parse `1-fri..2-sat` within sequence \
                 `1-fri..2-sat`: numbered weekday `1-Fri` is not allowed in \
                 a range",
            ),
            (
                "fri..1-sat",
                "failed to parse `fri..1-sat` within sequence `fri..1-sat`: \
                 numbered weekday `1-Sat` is not allowed in a range",
            ),
            (
                "x-fri",
                "failed to parse `x-fri` within sequence `x-fri`: failed to \
                 parse `x-fri` as a single weekday or numbered weekday",
            ),
            (
                "fri..x",
                "failed to parse `fri..x` within sequence `fri..x`: failed \
                 to parse `x` as a single weekday within the range `fri..x`",
            ),
            (
                "funday",
                "failed to parse `funday` within sequence `funday`: failed \
                 to parse `funday` as a single weekday or numbered weekday",
            ),
            (
                "1--fri",
                "failed to parse `1--fri` within sequence `1--fri`: failed \
                 to parse `1--fri` as a single weekday or numbered weekday",
            ),
            (
                "Tue-Thu",
                "failed to parse `Tue-Thu` within sequence `Tue-Thu`: failed \
                 to parse `Tue-Thu` as a single weekday or numbered weekday",
            ),
            (
                "",
                "failed to parse `` within sequence ``: failed to parse `` \
                 as a single weekday or numbered weekday",
            ),
            (
                ",",
                "failed to parse `` within sequence `,`: failed to parse `` \
                 as a single weekday or numbered weekday",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(err_text(week_day_list(input)), expected, "input: {input}",);
        }
    }

    #[test]
    fn interval_conversion() {
        assert_eq!(interval(2).unwrap(), 2);
        // Passed through; `build` rejects it with upstream's message.
        assert_eq!(interval(0).unwrap(), 0);
        assert_eq!(interval(-1).unwrap(), -1);
        // Not upstream's text: bttf parsed `-i` itself and reported
        // "number too large to fit in target type".
        assert_eq!(
            err_text(interval(99_999_999_999)),
            "interval value of `99999999999` is invalid \
             (interval must be in range 1..=2147483647)",
        );
    }

    #[test]
    fn termination_from_flags() {
        let never = Termination::new(None, None).unwrap();
        assert_eq!(never, Termination::Never);
        assert_eq!(never.count(), usize::MAX);
        assert_eq!(never.until(), None);

        let until = Termination::new(Some(start()), None).unwrap();
        assert_eq!(until, Termination::Until(start()));
        assert_eq!(until.count(), usize::MAX);
        assert_eq!(until.until(), Some(&start()));

        let count = Termination::new(None, Some(5)).unwrap();
        assert_eq!(count, Termination::Count(5));
        assert_eq!(count.count(), 5);
        assert_eq!(count.until(), None);

        assert_eq!(Termination::new(None, Some(0)).unwrap().count(), 0);
    }

    #[test]
    fn termination_errors() {
        // Upstream words this one by flag order; this is its `-c` first form.
        assert_eq!(
            err_text(Termination::new(Some(start()), Some(3))),
            "the -u/--until flag cannot be used with -c/--count",
        );
        // Not upstream's text: bttf parsed `-c` itself and reported
        // "invalid digit found in string".
        assert_eq!(
            err_text(Termination::new(None, Some(-1))),
            "count value of `-1` is invalid \
             (count must be greater than or equal to 0)",
        );
    }

    /// Builder errors for parsed values match bttf's output.
    #[test]
    fn parsed_values_rejected_by_builder() {
        let mut b = RecurrenceRule::builder(Frequency::Daily, start());
        b.by_week_day(week_day_list("1-fri").unwrap());
        assert_eq!(
            err_text(b.build()),
            "numbered weekday `1-Fri` is only allowed at yearly or monthly \
             frequencies",
        );

        let mut b = RecurrenceRule::builder(Frequency::Monthly, start());
        b.by_week_day(week_day_list("0-fri").unwrap());
        assert_eq!(
            err_text(b.build()),
            "invalid numbered 'by week day' value `0-Fri` \
             (values must be in range 1..=5 or -5..=-1)",
        );

        let mut b = RecurrenceRule::builder(Frequency::Yearly, start());
        b.by_week_day(week_day_list("54-fri").unwrap());
        assert_eq!(
            err_text(b.build()),
            "invalid numbered 'by week day' value `54-Fri` \
             (values must be in range 1..=53 or -53..=-1)",
        );

        let mut b = RecurrenceRule::builder(Frequency::Monthly, start());
        b.by_hour(hour_list("99").unwrap());
        assert_eq!(
            err_text(b.build()),
            "invalid 'by hour' value `99` (values must be in range 0..=23)",
        );

        let mut b = RecurrenceRule::builder(Frequency::Yearly, start());
        b.by_year_day(year_day_list("400").unwrap());
        assert_eq!(
            err_text(b.build()),
            "invalid 'by day of the year' value `400` \
             (values must be in range 1..=366 or -366..=-1)",
        );

        let mut b = RecurrenceRule::builder(Frequency::Monthly, start());
        b.by_week(week_list("1").unwrap());
        assert_eq!(
            err_text(b.build()),
            "'by week' cannot be used with any frequency except yearly",
        );

        let mut b = RecurrenceRule::builder(Frequency::Monthly, start());
        b.by_set_position(set_position_list("0").unwrap());
        assert_eq!(
            err_text(b.build()),
            "invalid 'by set position' value `0` \
             (values must be in range 1..=366 or -366..=-1)",
        );

        let mut b = RecurrenceRule::builder(Frequency::Monthly, start());
        b.interval(interval(0).unwrap());
        assert_eq!(
            err_text(b.build()),
            "interval value of `0` is invalid \
             (interval must be greater than or equal to 1)",
        );

        let mut b = RecurrenceRule::builder(Frequency::Yearly, start());
        b.interval(interval(2_147_483_647).unwrap());
        assert_eq!(
            err_text(b.build()),
            "could not convert yearly interval of `2147483647` to duration: \
             parameter 'years' is not in the required range of \
             -19998..=19998",
        );
    }

    /// Sequences built from parsed values match bttf's output for the same
    /// flags, all starting from 2025-04-15T12:00:00-04:00[America/New_York].
    #[test]
    fn parsed_values_drive_the_builder() {
        let mut b = RecurrenceRule::builder(Frequency::Yearly, start());
        b.by_month(month_list("feb..apr").unwrap());
        assert_eq!(
            take(&b, Termination::new(None, Some(3)).unwrap()),
            [
                "2025-04-15T12:00:00-04:00[America/New_York]",
                "2026-02-15T12:00:00-05:00[America/New_York]",
                "2026-03-15T12:00:00-04:00[America/New_York]",
            ],
        );

        let mut b = RecurrenceRule::builder(Frequency::Monthly, start());
        b.by_month(month_list("jan..mar").unwrap());
        assert_eq!(
            take(&b, Termination::Count(1)),
            ["2026-01-15T12:00:00-05:00[America/New_York]"],
        );

        let mut b = RecurrenceRule::builder(Frequency::Yearly, start());
        b.by_week(week_list("2,5..7,-1").unwrap());
        assert_eq!(
            take(&b, Termination::Count(2)),
            [
                "2025-12-22T12:00:00-05:00[America/New_York]",
                "2025-12-23T12:00:00-05:00[America/New_York]",
            ],
        );

        let mut b = RecurrenceRule::builder(Frequency::Monthly, start());
        b.by_week_day(week_day_list("sun,tue..thu,sat").unwrap());
        assert_eq!(
            take(&b, Termination::Count(2)),
            [
                "2025-04-15T12:00:00-04:00[America/New_York]",
                "2025-04-16T12:00:00-04:00[America/New_York]",
            ],
        );

        let mut b = RecurrenceRule::builder(Frequency::Monthly, start());
        b.by_week_day(week_day_list("fri..mon").unwrap());
        assert_eq!(
            take(&b, Termination::Count(1)),
            ["2025-04-18T12:00:00-04:00[America/New_York]"],
        );

        let mut b = RecurrenceRule::builder(Frequency::Monthly, start());
        b.interval(interval(2).unwrap())
            .by_week_day(week_day_list("-1-sat").unwrap());
        assert_eq!(
            take(&b, Termination::Count(3)),
            [
                "2025-04-26T12:00:00-04:00[America/New_York]",
                "2025-06-28T12:00:00-04:00[America/New_York]",
                "2025-08-30T12:00:00-04:00[America/New_York]",
            ],
        );

        let mut b = RecurrenceRule::builder(Frequency::Monthly, start());
        b.by_week_day(week_day_list("mon..fri").unwrap())
            .by_set_position(set_position_list("-1").unwrap());
        assert_eq!(
            take(&b, Termination::Count(2)),
            [
                "2025-04-30T12:00:00-04:00[America/New_York]",
                "2025-05-30T12:00:00-04:00[America/New_York]",
            ],
        );

        let mut b = RecurrenceRule::builder(Frequency::Daily, start());
        b.by_week_day(week_day_list("mon,wed,fri").unwrap())
            .by_hour(hour_list("8").unwrap())
            .by_minute(minute_list("30").unwrap());
        assert_eq!(
            take(&b, Termination::Count(4)),
            [
                "2025-04-16T08:30:00-04:00[America/New_York]",
                "2025-04-18T08:30:00-04:00[America/New_York]",
                "2025-04-21T08:30:00-04:00[America/New_York]",
                "2025-04-23T08:30:00-04:00[America/New_York]",
            ],
        );

        let mut b = RecurrenceRule::builder(Frequency::Hourly, start());
        b.by_year_day(year_day_list("106").unwrap())
            .by_minute(minute_list("0,30").unwrap())
            .by_second(second_list("15").unwrap());
        assert_eq!(
            take(&b, Termination::Count(3)),
            [
                "2025-04-16T00:00:15-04:00[America/New_York]",
                "2025-04-16T00:30:15-04:00[America/New_York]",
                "2025-04-16T01:00:15-04:00[America/New_York]",
            ],
        );

        let mut b = RecurrenceRule::builder(Frequency::Yearly, start());
        b.by_week(week_list("1").unwrap())
            .by_week_day(week_day_list("sat").unwrap());
        let iso_weeks = take(&b, Termination::Count(3));
        b.week_start(weekday("sun").unwrap());
        assert_eq!(
            iso_weeks,
            [
                "2026-01-03T12:00:00-05:00[America/New_York]",
                "2027-01-09T12:00:00-05:00[America/New_York]",
                "2028-01-08T12:00:00-05:00[America/New_York]",
            ],
        );
        assert_eq!(
            take(&b, Termination::Count(3)),
            [
                "2026-01-10T12:00:00-05:00[America/New_York]",
                "2027-01-09T12:00:00-05:00[America/New_York]",
                "2028-01-08T12:00:00-05:00[America/New_York]",
            ],
        );

        let b = RecurrenceRule::builder(Frequency::Daily, start());
        let until = "2025-04-18T12:00:00-04:00[America/New_York]";
        let termination = Termination::new(Some(until.parse().unwrap()), None).unwrap();
        assert_eq!(
            take(&b, termination),
            [
                "2025-04-15T12:00:00-04:00[America/New_York]",
                "2025-04-16T12:00:00-04:00[America/New_York]",
                "2025-04-17T12:00:00-04:00[America/New_York]",
                "2025-04-18T12:00:00-04:00[America/New_York]",
            ],
        );

        let b = RecurrenceRule::builder(Frequency::Monthly, start());
        assert!(take(&b, Termination::Count(0)).is_empty());
    }

    fn start() -> ZonedDateTime {
        "2025-04-15T12:00:00-04:00[America/New_York]"
            .parse()
            .unwrap()
    }

    /// Applies `termination` the way the `time seq` command does, then
    /// renders the sequence.
    fn take(builder: &RecurrenceRuleBuilder, termination: Termination) -> Vec<String> {
        let mut builder = builder.clone();
        if let Some(until) = termination.until() {
            builder.until(until.clone());
        }
        let rule = builder.build().unwrap();
        rule.into_iter()
            .take(termination.count())
            .map(|zdt| zdt.to_string())
            .collect()
    }

    /// Formats an error the way bttf prints it (`{:#}` shows the full
    /// context chain on one line).
    fn err_text<T: std::fmt::Debug>(result: anyhow::Result<T>) -> String {
        format!("{:#}", result.unwrap_err())
    }
}
