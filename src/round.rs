//! Rounding and balancing options shared by `dt round`, `dt duration-round`,
//! `dt duration-balance` and `dt diff`, ported from bttf's `round.rs` (MIT OR
//! Unlicense).

use anyhow::Context as _;
use jiff::{
    RoundMode, SpanRound, Unit, ZonedDateTime, ZonedDateTimeDifference, ZonedDateTimeRound,
};
use nu_plugin::EvaluatedCall;
use nu_protocol::{LabeledError, Signature, SyntaxShape, Value};

use crate::context::Context;
use crate::flags;

const SMALLEST_DESCRIPTION: &str = "Set the smallest calendar or time unit (default: nanosecond)";
const MODE_DESCRIPTION: &str = "Specifies how to perform rounding, e.g. `trunc` or \
     `half-expand` (default): ceil, floor, expand, trunc, half-ceil, half-floor, half-expand, \
     half-trunc, half-even";
const INCREMENT_DESCRIPTION: &str = "Set the rounding increment for the smallest unit \
     (default: 1); e.g. --smallest minute --increment 30 rounds to half hours";
const RELATIVE_DESCRIPTION: &str = "The datetime that calendar units are relative to \
     (default: now)";

/// Adds `-s/--smallest`, `-m/--mode` and `-i/--increment` to `signature`.
pub fn datetime_round_flags(signature: Signature) -> Signature {
    signature
        .param(flags::completed_flag(
            "smallest",
            Some('s'),
            SyntaxShape::String,
            SMALLEST_DESCRIPTION,
            flags::UNITS,
        ))
        .param(flags::completed_flag(
            "mode",
            Some('m'),
            SyntaxShape::String,
            MODE_DESCRIPTION,
            flags::ROUND_MODES,
        ))
        .named(
            "increment",
            SyntaxShape::Int,
            INCREMENT_DESCRIPTION,
            Some('i'),
        )
}

/// Adds the datetime rounding flags plus `-l/--largest` and `-r/--relative`.
pub fn span_round_flags(signature: Signature) -> Signature {
    datetime_round_flags(signature)
        .param(flags::completed_flag(
            "largest",
            Some('l'),
            SyntaxShape::String,
            "Set the largest calendar or time unit",
            flags::UNITS,
        ))
        .param(relative_param())
}

/// Adds the datetime rounding flags plus `-l/--largest` (default: year), for `dt diff`.
pub fn difference_flags(signature: Signature) -> Signature {
    datetime_round_flags(signature)
        .param(flags::completed_flag(
            "largest",
            Some('l'),
            SyntaxShape::String,
            "Set the largest calendar or time unit (default: year)",
            flags::UNITS,
        ))
        .param(flags::completed_flag(
            "biggest",
            Some('b'),
            SyntaxShape::String,
            "Another name for -l/--largest, as in the original dt",
            flags::UNITS,
        ))
        .param(flags::completed_flag(
            "as",
            Some('a'),
            SyntaxShape::String,
            "Measure in this one unit, the same as giving it to both -s and -l \
             (e.g. `--as hour`)",
            flags::UNITS,
        ))
}

/// Adds `-l/--largest` (default: year) and `-r/--relative` to `signature`.
pub fn span_balance_flags(signature: Signature) -> Signature {
    signature
        .param(flags::completed_flag(
            "largest",
            Some('l'),
            SyntaxShape::String,
            "Set the largest calendar or time unit (default: year)",
            flags::UNITS,
        ))
        .param(relative_param())
}

/// Builds the `-r/--relative <datetime>` flag, completing datetime keywords.
pub fn relative_param() -> nu_protocol::Flag {
    flags::completed_flag(
        "relative",
        Some('r'),
        SyntaxShape::Any,
        RELATIVE_DESCRIPTION,
        crate::datetime::KEYWORDS,
    )
}

/// Reads the `-r/--relative` datetime flag, defaulting to now.
///
/// # Errors
///
/// Returns a `LabeledError` if the flag is not a datetime.
pub fn relative_flag(
    call: &EvaluatedCall,
    context: &Context,
) -> Result<ZonedDateTime, LabeledError> {
    match call.get_flag::<Value>("relative")? {
        Some(value) => crate::datetime::from_value_flexible(&value, context),
        None => Ok(context.now().clone()),
    }
}

/// Reads `--smallest`, `--mode` and `--increment`, with bttf's defaults.
fn common(call: &EvaluatedCall) -> Result<(Unit, RoundMode, i64), LabeledError> {
    let smallest = flags::unit_flag(call, "smallest")?.unwrap_or(Unit::Nanosecond);
    let mode =
        flags::parsed_flag(call, "mode", flags::parse_round_mode)?.unwrap_or(RoundMode::HalfExpand);
    let increment = call.get_flag::<i64>("increment")?.unwrap_or(1);
    Ok((smallest, mode, increment))
}

/// How `dt round` rounds datetimes.
#[derive(Clone, Debug)]
pub struct DateTimeRound {
    smallest: Unit,
    mode: RoundMode,
    increment: i64,
}

impl DateTimeRound {
    /// Reads the rounding flags from `call`.
    ///
    /// # Errors
    ///
    /// Returns a `LabeledError` if a flag value is invalid.
    pub fn from_call(call: &EvaluatedCall) -> Result<DateTimeRound, LabeledError> {
        let (smallest, mode, increment) = common(call)?;
        Ok(DateTimeRound {
            smallest,
            mode,
            increment,
        })
    }

    /// Rounds `datetime` in its own time zone.
    ///
    /// Units up to days use Jiff's time zone aware rounding, like bttf. As an
    /// extension, weeks, months and years round to the nearest Monday, first of
    /// the month or January 1st.
    ///
    /// # Errors
    ///
    /// Returns an error if the options are invalid (e.g. an increment that does
    /// not divide the next larger unit) or the result is out of range.
    pub fn round(&self, datetime: &ZonedDateTime) -> anyhow::Result<ZonedDateTime> {
        match self.smallest {
            Unit::Year | Unit::Month | Unit::Week => self.round_calendar(datetime),
            _ => Ok(datetime.round(
                ZonedDateTimeRound::new()
                    .smallest(self.smallest)
                    .mode(self.mode)
                    .increment(self.increment),
            )?),
        }
    }

    /// Rounds the span elapsed since the start of the enclosing period (the
    /// week's Monday, or January 1st for months and years) relative to that
    /// start, so month lengths and daylight saving time are respected and month
    /// increments line up with the year (`--increment 3` gives quarters).
    fn round_calendar(&self, datetime: &ZonedDateTime) -> anyhow::Result<ZonedDateTime> {
        let period_start = if self.smallest == Unit::Week {
            let days_since_monday = i64::from(datetime.weekday().to_monday_zero_offset());
            datetime.checked_sub(jiff::Span::new().days(days_since_monday))?
        } else {
            datetime.first_of_year()?
        }
        .start_of_day()?;
        let elapsed = period_start.until((self.smallest, datetime))?;
        let rounded = elapsed.round(
            SpanRound::new()
                .smallest(self.smallest)
                .mode(self.mode)
                .increment(self.increment)
                .relative(&period_start),
        )?;
        Ok(period_start.checked_add(rounded)?)
    }
}

/// How `dt diff` measures and rounds the duration between two datetimes.
#[derive(Clone, Debug, PartialEq)]
pub struct DateTimeDifference {
    smallest: Unit,
    largest: Unit,
    mode: RoundMode,
    increment: i64,
}

impl DateTimeDifference {
    /// Reads `--smallest`, `--largest` (default: year) or its other name
    /// `--biggest`, `--as` (one unit for both), `--mode` and `--increment`.
    ///
    /// # Errors
    ///
    /// Returns a `LabeledError` if a flag value is invalid, if both `--largest`
    /// and `--biggest` are given, or if `--as` is combined with either of them
    /// or with `--smallest`.
    pub fn from_call(call: &EvaluatedCall) -> Result<DateTimeDifference, LabeledError> {
        let (smallest, mode, increment) = common(call)?;
        let largest = flags::unit_flag(call, "largest")?;
        let biggest = flags::unit_flag(call, "biggest")?;
        if largest.is_some() && biggest.is_some() {
            return Err(conflicting_flag(
                call,
                "biggest",
                "--biggest is another name for --largest, so give only one of them",
            ));
        }
        let largest = largest.or(biggest);
        if let Some(unit) = flags::unit_flag(call, "as")? {
            if largest.is_some() || call.get_flag_value("smallest").is_some() {
                return Err(conflicting_flag(
                    call,
                    "as",
                    "--as sets both --smallest and --largest, so give it without them",
                ));
            }
            return Ok(DateTimeDifference {
                smallest: unit,
                largest: unit,
                mode,
                increment,
            });
        }
        Ok(DateTimeDifference {
            smallest,
            largest: largest.unwrap_or(Unit::Year),
            mode,
            increment,
        })
    }

    /// The duration from `start` to `end`, positive when `end` is later, with
    /// calendar units counted in `start`'s time zone.
    ///
    /// # Errors
    ///
    /// Returns an error if the options are invalid (e.g. `--smallest` bigger
    /// than `--largest`) or the duration is out of range.
    pub fn between(
        &self,
        start: &ZonedDateTime,
        end: &ZonedDateTime,
    ) -> anyhow::Result<jiff::Span> {
        let end = crate::datetime::in_zone_of(end, start);
        start
            .until(
                ZonedDateTimeDifference::new(&end)
                    .smallest(self.smallest)
                    .largest(self.largest)
                    .mode(self.mode)
                    .increment(self.increment),
            )
            .with_context(|| format!("failed to find the duration from {start} to {end}"))
    }
}

/// Builds the error for `--flag` given together with a flag it conflicts with,
/// labeled at `--flag`.
fn conflicting_flag(call: &EvaluatedCall, flag: &str, message: &str) -> LabeledError {
    LabeledError::new(message).with_label(
        format!("--{flag} conflicts with another flag"),
        call.get_flag_span(flag).unwrap_or(call.head),
    )
}

/// How `dt duration-round` rounds spans.
#[derive(Clone, Debug)]
pub struct TimeSpanRound {
    smallest: Unit,
    largest: Option<Unit>,
    mode: RoundMode,
    increment: i64,
    relative: ZonedDateTime,
}

impl TimeSpanRound {
    /// Reads the rounding flags from `call`.
    ///
    /// # Errors
    ///
    /// Returns a `LabeledError` if a flag value is invalid.
    pub fn from_call(
        call: &EvaluatedCall,
        context: &Context,
    ) -> Result<TimeSpanRound, LabeledError> {
        let (smallest, mode, increment) = common(call)?;
        Ok(TimeSpanRound {
            smallest,
            largest: flags::unit_flag(call, "largest")?,
            mode,
            increment,
            relative: relative_flag(call, context)?,
        })
    }

    /// Rounds (and balances up to `--largest`) `span` relative to `--relative`.
    ///
    /// # Errors
    ///
    /// Returns an error if the options are invalid or the result is out of range.
    pub fn round(&self, span: &jiff::Span) -> anyhow::Result<jiff::Span> {
        let mut options = SpanRound::new()
            .smallest(self.smallest)
            .mode(self.mode)
            .increment(self.increment)
            .relative(&self.relative);
        if let Some(largest) = self.largest {
            options = options.largest(largest);
        }
        span.round(options).with_context(|| {
            format!(
                "failed to round duration `{span:#}` relative to `{relative}`",
                relative = self.relative
            )
        })
    }
}

/// How `dt duration-balance` balances spans.
#[derive(Clone, Debug)]
pub struct TimeSpanBalance {
    largest: Unit,
    relative: ZonedDateTime,
}

impl TimeSpanBalance {
    /// Reads `--largest` (default: year) and `--relative` (default: now) from `call`.
    ///
    /// # Errors
    ///
    /// Returns a `LabeledError` if a flag value is invalid.
    pub fn from_call(
        call: &EvaluatedCall,
        context: &Context,
    ) -> Result<TimeSpanBalance, LabeledError> {
        Ok(TimeSpanBalance {
            largest: flags::unit_flag(call, "largest")?.unwrap_or(Unit::Year),
            relative: relative_flag(call, context)?,
        })
    }

    /// Balances `span` so no unit exceeds what it can hold, up to `--largest`.
    ///
    /// # Errors
    ///
    /// Returns an error if the span cannot be balanced relative to `--relative`.
    pub fn balance(&self, span: &jiff::Span) -> anyhow::Result<jiff::Span> {
        span.round(
            SpanRound::new()
                .largest(self.largest)
                .relative(&self.relative),
        )
        .with_context(|| {
            format!(
                "failed to balance duration `{span:#}` relative to `{relative}`",
                relative = self.relative
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zoned(text: &str) -> ZonedDateTime {
        crate::datetime::parse_strict(text).expect("valid datetime")
    }

    fn difference(smallest: Unit, largest: Unit) -> DateTimeDifference {
        DateTimeDifference {
            smallest,
            largest,
            mode: RoundMode::HalfExpand,
            increment: 1,
        }
    }

    #[test]
    fn differences_count_calendar_units_in_the_start_zone_and_round() {
        let new_york = zoned("2025-01-01T00:00:00-05:00[America/New_York]");
        // 2025-06-29T11:00:00-04:00 in New York, 2025-06-30T00:00:00 in Tokyo.
        let tokyo = zoned("2025-06-30T00:00:00+09:00[Asia/Tokyo]");
        let by_day = difference(Unit::Day, Unit::Year);
        let forward = by_day.between(&new_york, &tokyo).expect("forward");
        assert_eq!(crate::span::to_string(&forward), "5mo 28d");
        let backward = by_day.between(&tokyo, &new_york).expect("backward");
        assert_eq!(crate::span::to_string(&backward), "5mo 28d ago");
        let exact = difference(Unit::Nanosecond, Unit::Year)
            .between(&new_york, &tokyo)
            .expect("exact");
        assert_eq!(crate::span::to_string(&exact), "5mo 28d 11h");
    }

    #[test]
    fn biggest_and_as_choose_the_units() {
        use nu_protocol::{IntoSpanned, Span};

        let span = Span::test_data();
        let call = |flags: &[(&str, &str)]| {
            flags
                .iter()
                .fold(EvaluatedCall::new(span), |call, &(name, unit)| {
                    call.with_named(name.into_spanned(span), Value::test_string(unit))
                })
        };
        let read = |flags: &[(&str, &str)]| DateTimeDifference::from_call(&call(flags));
        assert_eq!(
            read(&[]).ok(),
            Some(difference(Unit::Nanosecond, Unit::Year))
        );
        assert_eq!(
            read(&[("biggest", "day")]).ok(),
            Some(difference(Unit::Nanosecond, Unit::Day))
        );
        assert_eq!(
            read(&[("as", "hr")]).ok(),
            Some(difference(Unit::Hour, Unit::Hour))
        );
        for conflict in [
            &[("largest", "day"), ("biggest", "day")][..],
            &[("as", "hour"), ("smallest", "hour")],
            &[("as", "hour"), ("largest", "hour")],
            &[("as", "hour"), ("biggest", "hour")],
        ] {
            assert!(read(conflict).is_err(), "{conflict:?}");
        }
    }

    #[test]
    fn smallest_bigger_than_largest_fails() {
        let start = zoned("2025-01-01T00:00:00-05:00[America/New_York]");
        let end = zoned("2025-06-30T00:00:00-04:00[America/New_York]");
        assert!(
            difference(Unit::Year, Unit::Day)
                .between(&start, &end)
                .is_err()
        );
    }
}
