//! Flag value parsers shared by several commands, ported from bttf's
//! `args/flags.rs` (MIT OR Unlicense), plus helpers that attach completion
//! lists to arguments.

use jiff::{RoundMode, Unit};
use nu_plugin::EvaluatedCall;
use nu_protocol::{Completion, Flag, LabeledError, PositionalArg, Spanned, SyntaxShape};

/// Calendar and time unit names offered as completions.
pub const UNITS: &[&str] = &[
    "year",
    "month",
    "week",
    "day",
    "hour",
    "minute",
    "second",
    "millisecond",
    "microsecond",
    "nanosecond",
];

/// Rounding mode names offered as completions.
pub const ROUND_MODES: &[&str] = &[
    "half-expand",
    "ceil",
    "floor",
    "expand",
    "trunc",
    "half-ceil",
    "half-floor",
    "half-trunc",
    "half-even",
];

/// Weekday names offered as completions.
pub const WEEKDAYS: &[&str] = &[
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// Parses a unit name with bttf's spellings (`years`, `yr`, `mo`, `µs`, ...).
///
/// # Errors
///
/// Returns an error if the name is not a unit.
pub fn parse_unit(name: &str) -> anyhow::Result<Unit> {
    Ok(match name.to_lowercase().as_str() {
        "years" | "year" | "yrs" | "yr" | "y" => Unit::Year,
        "months" | "month" | "mos" | "mo" => Unit::Month,
        "weeks" | "week" | "wks" | "wk" | "w" => Unit::Week,
        "days" | "day" | "d" => Unit::Day,
        "hours" | "hour" | "hrs" | "hr" | "h" => Unit::Hour,
        "minutes" | "minute" | "mins" | "min" | "m" => Unit::Minute,
        "seconds" | "second" | "secs" | "sec" | "s" => Unit::Second,
        "milliseconds" | "millisecond" | "millis" | "milli" | "msecs" | "msec" | "ms" => {
            Unit::Millisecond
        }
        "microseconds" | "microsecond" | "micros" | "micro" | "usecs" | "µsecs" | "usec"
        | "µsec" | "us" | "µs" => Unit::Microsecond,
        "nanoseconds" | "nanosecond" | "nanos" | "nano" | "nsecs" | "nsec" | "ns" => {
            Unit::Nanosecond
        }
        unknown => anyhow::bail!("unrecognized duration unit: `{unknown}`"),
    })
}

/// Parses a rounding mode name such as `trunc` or `half-even`.
///
/// # Errors
///
/// Returns an error if the name is not a rounding mode.
pub fn parse_round_mode(name: &str) -> anyhow::Result<RoundMode> {
    Ok(match name {
        "ceil" => RoundMode::Ceil,
        "floor" => RoundMode::Floor,
        "expand" => RoundMode::Expand,
        "trunc" => RoundMode::Trunc,
        "half-ceil" => RoundMode::HalfCeil,
        "half-floor" => RoundMode::HalfFloor,
        "half-expand" => RoundMode::HalfExpand,
        "half-trunc" => RoundMode::HalfTrunc,
        "half-even" => RoundMode::HalfEven,
        unknown => anyhow::bail!("unrecognized rounding mode: `{unknown}`"),
    })
}

/// Reads a string flag and parses it with `parse`, labeling errors at the flag value.
///
/// # Errors
///
/// Returns a `LabeledError` if the flag has the wrong type or fails to parse.
pub fn parsed_flag<T>(
    call: &EvaluatedCall,
    name: &str,
    parse: impl FnOnce(&str) -> anyhow::Result<T>,
) -> Result<Option<T>, LabeledError> {
    let Some(value) = call.get_flag::<Spanned<String>>(name)? else {
        return Ok(None);
    };
    parse(&value.item).map(Some).map_err(|e| {
        LabeledError::new(format!("Invalid value for --{name}: {e:#}"))
            .with_label(format!("invalid --{name}"), value.span)
    })
}

/// Reads `--name <unit>`.
///
/// # Errors
///
/// Returns a `LabeledError` if the value is not a unit.
pub fn unit_flag(call: &EvaluatedCall, name: &str) -> Result<Option<Unit>, LabeledError> {
    parsed_flag(call, name, parse_unit)
}

/// Builds a named flag whose values complete from `completions`.
pub fn completed_flag(
    long: &str,
    short: Option<char>,
    shape: SyntaxShape,
    description: &str,
    completions: &'static [&'static str],
) -> Flag {
    let flag = Flag::new(long)
        .arg(shape)
        .desc(description)
        .completion(Completion::new_list(completions));
    // `match` on the `Option` keeps the short form optional without a second builder.
    match short {
        Some(short) => flag.short(short),
        None => flag,
    }
}

/// Builds a positional argument whose values complete from `completions`; call
/// `.required()`, `.optional()` or `.rest()` on the result.
pub fn completed_positional(
    name: &str,
    shape: SyntaxShape,
    description: &str,
    completions: &'static [&'static str],
) -> PositionalArg {
    PositionalArg::new(name, shape)
        .desc(description)
        .completion(Completion::new_list(completions))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_accept_bttf_spellings() {
        assert_eq!(parse_unit("YRS").ok(), Some(Unit::Year));
        assert_eq!(parse_unit("mos").ok(), Some(Unit::Month));
        assert_eq!(parse_unit("µsec").ok(), Some(Unit::Microsecond));
        assert_eq!(parse_unit("nanos").ok(), Some(Unit::Nanosecond));
        assert!(parse_unit("fortnight").is_err());
    }

    #[test]
    fn round_modes_match_bttf_names() {
        for name in ROUND_MODES {
            assert!(parse_round_mode(name).is_ok(), "{name} should parse");
        }
        assert!(parse_round_mode("nearest").is_err());
        assert!(parse_round_mode("TRUNC").is_err());
    }
}
