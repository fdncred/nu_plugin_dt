//! Time span parsing and printing, ported from bttf's `span.rs` (MIT OR Unlicense).

use jiff::fmt::{friendly, temporal};
use jiff::{SignedDuration, SpanRound, Unit};
use nu_plugin::EvaluatedCall;
use nu_protocol::{LabeledError, Span, Value};

/// Parses a span in ISO 8601 (`PT1H2M3S`, `-P1D`) or Jiff's friendly format
/// (`1h2m3s`, `-1d`, `1 year, 2 months, 5 hours ago`).
///
/// As in bttf, a leading `P` or `p` (after an optional sign) selects ISO 8601.
/// As in the original dt, a leading `T` followed by a digit is ISO 8601's time
/// part with the `P` left off, so `T1h` is `PT1H`.
///
/// # Errors
///
/// Returns an error if the string is empty or invalid in the selected format.
pub fn parse(input: &str) -> anyhow::Result<jiff::Span> {
    // A sign is one ASCII byte, so splitting after it stays on a char boundary.
    let (sign, body) = input.split_at(usize::from(input.starts_with(['+', '-'])));
    let mut chars = body.chars();
    match chars.next() {
        None if sign.is_empty() => anyhow::bail!(
            "an empty string is not a valid duration, expected either ISO 8601 or Jiff's \
             'friendly' format"
        ),
        None => anyhow::bail!(
            "found nothing after sign `{sign}`, which is not a valid duration, expected either \
             ISO 8601 or Jiff's 'friendly' format"
        ),
        Some('p' | 'P') => Ok(temporal::SpanParser::new().parse_span(input)?),
        // The digit check keeps words such as `today` and `tues` out of ISO 8601.
        Some('t' | 'T') if chars.next().is_some_and(|next| next.is_ascii_digit()) => {
            Ok(temporal::SpanParser::new().parse_span(format!("{sign}P{body}"))?)
        }
        Some(_) => Ok(friendly::SpanParser::new().parse_span(input)?),
    }
}

/// Parses a span from a string or a Nushell `duration`.
///
/// A Nushell duration is an exact number of nanoseconds, so it becomes a span
/// of hours and smaller units (`1day` becomes `24h`).
///
/// # Errors
///
/// Returns a `LabeledError` pointing at the value if it is not a span.
pub fn from_value(value: &Value) -> Result<jiff::Span, LabeledError> {
    let span = value.span();
    let parsed = match value {
        Value::String { val, .. } => parse(val),
        Value::Duration { val, .. } => from_duration(*val),
        other => return Err(crate::datetime::type_error("duration", other)),
    };
    parsed.map_err(|e| crate::datetime::invalid("duration", e, span))
}

/// Converts a span to the value dt outputs.
///
/// With `keep_units` (see [`units_chosen`]), the span is text in Jiff's
/// friendly format with exactly its units. A Nushell `duration` holds only
/// nanoseconds, so Nushell would display a `638h` span in its own units, as
/// `3wk 5day 14hr`.
///
/// Otherwise a span of hours and smaller units has an exact length, so it
/// becomes a Nushell `duration`. Years, months, weeks and days vary in length
/// (with the calendar and daylight saving time), and Nushell durations cannot
/// hold them, so such a span stays text, as bttf prints it.
pub fn to_value(time_span: &jiff::Span, keep_units: bool, span: Span) -> Value {
    // Jiff refuses this conversion exactly when a calendar unit is non-zero.
    let nanoseconds = SignedDuration::try_from(*time_span)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_nanos()).ok())
        .filter(|_| !keep_units);
    match nanoseconds {
        Some(nanoseconds) => Value::duration(nanoseconds, span),
        None => Value::string(to_string(time_span), span),
    }
}

/// Whether the caller chose the output units with `--largest` (or `dt diff`'s
/// `--biggest` or `--as`), so spans must keep them (see [`to_value`]).
pub fn units_chosen(call: &EvaluatedCall) -> bool {
    ["largest", "biggest", "as"]
        .iter()
        .any(|flag| call.get_flag_value(flag).is_some())
}

/// Builds a span value from span text, for command examples.
///
/// # Panics
///
/// Panics if `text` is not a valid span; examples are fixed strings, so this is
/// a programming error caught by the examples test.
pub fn example(text: &str) -> Value {
    to_value(
        &parse(text).expect("command examples use valid durations"),
        false,
        Span::unknown(),
    )
}

/// Formats a span in Jiff's friendly format, e.g. `1y 2mo 3h`.
pub fn to_string(time_span: &jiff::Span) -> String {
    // The alternate flag (`#`) selects Jiff's friendly format instead of ISO 8601.
    format!("{time_span:#}")
}

/// Converts a Nushell duration (nanoseconds) into a span balanced up to hours.
fn from_duration(nanoseconds: i64) -> anyhow::Result<jiff::Span> {
    let time_span = jiff::Span::try_from(SignedDuration::from_nanos(nanoseconds))?;
    Ok(time_span.round(SpanRound::new().largest(Unit::Hour))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(input: &str) -> String {
        to_string(&parse(input).expect("valid duration"))
    }

    #[test]
    fn iso_and_friendly_formats_parse() {
        assert_eq!(round_trip("PT1H2M3S"), "1h 2m 3s");
        assert_eq!(round_trip("-P1D"), "1d ago");
        assert_eq!(round_trip("p1y"), "1y");
        assert_eq!(round_trip("1 year, 2 months, 5 hours ago"), "1y 2mo 5h ago");
        assert_eq!(round_trip("+5d"), "5d");
        assert_eq!(round_trip("T1h"), "1h");
        assert_eq!(round_trip("-t1h30m"), "1h 30m ago");
        assert_eq!(round_trip("+T90S"), "90s");
        assert!(parse("today").is_err());
        assert!(parse("T").is_err());
        assert!(parse("").is_err());
        assert!(parse("-").is_err());
        assert!(parse("soon").is_err());
    }

    #[test]
    fn time_only_spans_become_durations() {
        let value = |input: &str| {
            to_value(
                &parse(input).expect("valid duration"),
                false,
                Span::test_data(),
            )
        };
        assert_eq!(value("1h 30m"), Value::test_duration(5_400_000_000_000));
        assert_eq!(value("-90s"), Value::test_duration(-90_000_000_000));
        assert_eq!(value("PT0.5S"), Value::test_duration(500_000_000));
        assert_eq!(value("1d 2h"), Value::test_string("1d 2h"));
        assert_eq!(value("P1M"), Value::test_string("1mo"));
        // Too long for a Nushell duration (about 292 years of nanoseconds).
        assert_eq!(value("3000000h"), Value::test_string("3000000h"));
    }

    #[test]
    fn chosen_units_stay_text() {
        let text = |input: &str| {
            to_value(
                &parse(input).expect("valid duration"),
                true,
                Span::test_data(),
            )
        };
        assert_eq!(text("638h 3m"), Value::test_string("638h 3m"));
        assert_eq!(text("9010s"), Value::test_string("9010s"));
        assert_eq!(text("-90s"), Value::test_string("90s ago"));
    }

    #[test]
    fn nushell_durations_balance_to_hours() {
        let day = Value::test_duration(86_400_000_000_000);
        assert_eq!(to_string(&from_value(&day).expect("duration")), "24h");
        let negative = Value::test_duration(-90_000_000_000);
        assert_eq!(
            to_string(&from_value(&negative).expect("duration")),
            "1m 30s ago"
        );
        assert!(from_value(&Value::test_int(1)).is_err());
    }
}
