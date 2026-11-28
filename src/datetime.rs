//! Datetime parsing, ported from bttf's `datetime.rs` (MIT OR Unlicense).
//!
//! There are three parsers, from strictest to most flexible:
//!
//! * The *strict* parser accepts only formats that name an exact instant:
//!   RFC 9557, RFC 3339 and RFC 2822. bttf uses it for piped data; dt keeps it
//!   for arguments that must carry an offset, such as `dt tz-compatible`'s.
//! * The *piped* parser also accepts civil dates and datetimes such as
//!   `2025-03-15`, and US month-first dates such as `07/09/24`, in the system
//!   time zone. It is used for data flowing through
//!   a pipeline. Relative forms are still rejected there, because reading a
//!   column of durations as "relative to now" would silently give wrong results.
//! * The *flexible* parser additionally accepts times of day, durations
//!   relative to now (`1d`, `-2h`, `3 days ago`) and phrases such as
//!   `5pm tomorrow` or `last friday`. It is used for values the user typed as
//!   arguments or flags.

use anyhow::Context as _;
use jiff::civil::{self, Weekday};
use jiff::fmt::rfc2822;
use jiff::fmt::temporal::{DateTimeParser, Pieces, PiecesOffset};
use jiff::tz::{Offset, TimeZone};
use jiff::{SignedDuration, ZonedDateTime};
use nu_protocol::{LabeledError, Span, Value};

use crate::context::Context;

// `static` parsers are built at compile time (`new` is a `const fn`), so they
// cost nothing to reuse, much like module-level constants in Python.
static TEMPORAL_PARSER: DateTimeParser = DateTimeParser::new();
static RFC2822_PARSER: rfc2822::DateTimeParser = rfc2822::DateTimeParser::new();

/// Keywords the flexible parser understands on their own, offered as completions.
pub const KEYWORDS: &[&str] = &["now", "today", "yesterday", "tomorrow"];

/// Parses a datetime that unambiguously names an instant.
///
/// Accepts RFC 9557 (`2025-03-15T10:23:00-04:00[America/New_York]`), RFC 3339
/// (`2025-03-15T10:23:00-04:00`, kept at that fixed offset) and RFC 2822
/// (`Sat, 15 Mar 2025 10:23:00 -0400`). A `Z` or `-00:00` offset means the
/// local offset is unknown, giving the `Etc/Unknown` time zone.
///
/// # Errors
///
/// Returns an error if the string is in none of those formats.
pub fn parse_strict(input: &str) -> anyhow::Result<ZonedDateTime> {
    let temporal_error = match TEMPORAL_PARSER.parse_zoned_datetime(input) {
        Ok(zdt) => return Ok(zdt),
        Err(err) => err,
    };
    if let Ok(pieces) = Pieces::parse(input) {
        if pieces.time_zone_annotation().is_some() {
            return Err(temporal_error.into());
        }
        let Some(offset) = pieces.offset() else {
            anyhow::bail!(
                "RFC 3339 timestamp requires an offset, but {input} is missing an offset"
            );
        };
        return civil_to_zoned(&pieces, offset_time_zone(&offset)?);
    }
    if let Ok(zdt) = RFC2822_PARSER.parse_zoned_datetime(input) {
        return Ok(zdt);
    }
    anyhow::bail!("unrecognized datetime `{input}`")
}

/// Parses a datetime received through the pipeline.
///
/// Accepts everything [`parse_strict`] does, plus civil dates and datetimes
/// such as `2025-03-15` or `2025-03-15T08:30`, and US month-first dates such as
/// `07/09/24` or `7/9/2024`, placed in `system` (a missing time means the first
/// instant of the day). Relative forms such as `1d` or
/// `tomorrow` are rejected; they only work as arguments.
///
/// # Errors
///
/// Returns an error if the string is not a datetime in any of those forms.
pub fn parse_piped(input: &str, system: &TimeZone) -> anyhow::Result<ZonedDateTime> {
    parse_absolute(input, system)?.ok_or_else(|| {
        anyhow::anyhow!(
            "unrecognized datetime `{input}`: piped strings must be datetimes such as \
             `2025-03-15`, `07/09/24` (month first) or `2025-03-15T10:23:00-04:00`, while \
             relative forms such as `1d` or `tomorrow` only work as arguments"
        )
    })
}

/// Parses a datetime typed by the user, resolving relative forms against `context`.
///
/// Accepts everything [`parse_piped`] does, plus:
///
/// * `now`, `today`, `yesterday` and `tomorrow`
/// * durations from now such as `1d`, `-1d`, `1 day ago` or `1y1s`
/// * times of day such as `08:30` or `5pm`, today or combined with a day or span
///   (`5pm tomorrow`, `5pm 1 week`)
/// * weekdays such as `thurs`, `this thurs`, `last FRIDAY`, `next saturday` or
///   `2 mondays` (`5pm next Wed` also works)
///
/// # Errors
///
/// Returns an error if the string is not a datetime in any of those forms.
pub fn parse_flexible(input: &str, context: &Context) -> anyhow::Result<ZonedDateTime> {
    parse_flexible_relative_to(input, context.now(), context.time_zone())
}

/// Like [`parse_flexible`], but relative forms resolve against `relative` and
/// civil datetimes are placed in `system`.
///
/// # Errors
///
/// Returns an error if the string is not a datetime in any accepted form.
pub fn parse_flexible_relative_to(
    input: &str,
    relative: &ZonedDateTime,
    system: &TimeZone,
) -> anyhow::Result<ZonedDateTime> {
    if let Some(zdt) = parse_absolute(input, system)? {
        return Ok(zdt);
    }
    if let Some(zdt) = parse_relative(relative, input)? {
        return Ok(zdt);
    }
    anyhow::bail!("unrecognized datetime `{input}`")
}

/// Parses the forms that name a datetime without reference to now: RFC 9557,
/// RFC 3339, RFC 2822, and civil dates and datetimes (including US month-first
/// dates) placed in `system`.
///
/// Returns `Ok(None)` for anything else, so callers can try relative forms.
///
/// # Errors
///
/// Returns an error for a string in one of these forms that is still invalid,
/// e.g. a time zone annotation that names no time zone.
fn parse_absolute(input: &str, system: &TimeZone) -> anyhow::Result<Option<ZonedDateTime>> {
    let temporal_error = match TEMPORAL_PARSER.parse_zoned_datetime(input) {
        Ok(zdt) => return Ok(Some(zdt)),
        Err(err) => err,
    };
    if let Ok(pieces) = Pieces::parse(input) {
        if pieces.time_zone_annotation().is_some() {
            return Err(temporal_error.into());
        }
        let time_zone = match pieces.offset() {
            None => system.clone(),
            Some(offset) => offset_time_zone(&offset)?,
        };
        return civil_to_zoned(&pieces, time_zone).map(Some);
    }
    if let Some(date) = parse_us_date(input) {
        return Ok(Some(date.to_zoned_datetime(system.clone())?));
    }
    Ok(RFC2822_PARSER.parse_zoned_datetime(input).ok())
}

/// Parses a US month-first date such as `07/09/24` or `7/9/2024` (July 9), as
/// Nushell's `into datetime` and the original dt read it; `None` otherwise.
///
/// Unlike `into datetime`, a first number above 12 is not retried as the day,
/// so every date in a column is read the same way.
fn parse_us_date(input: &str) -> Option<civil::Date> {
    // `%y` goes first because `%Y` would also accept the `24` of `07/09/24`, as
    // the year 24.
    ["%m/%d/%y", "%m/%d/%Y"]
        .iter()
        .find_map(|format| civil::Date::strptime(format, input).ok())
}

/// Parses only the relative forms (spans, keywords, times of day and weekdays),
/// resolved against `relative`. This backs `dt relative`.
///
/// # Errors
///
/// Returns an error if the string is not a relative datetime description.
pub fn parse_only_relative(input: &str, relative: &ZonedDateTime) -> anyhow::Result<ZonedDateTime> {
    match parse_relative(relative, input)? {
        Some(zdt) => Ok(zdt),
        None => anyhow::bail!("unrecognized relative datetime `{input}`"),
    }
}

/// Converts a Nushell `date` to a Jiff datetime in the same fixed offset.
///
/// Nushell's dates are themselves backed by Jiff, holding an instant and an
/// offset, so this conversion is exact.
pub fn from_nu(date: &nu_protocol::DateTime) -> ZonedDateTime {
    date.to_zoned()
}

/// Parses a datetime argument or flag value typed by the user.
///
/// Strings use the flexible parser. Nushell `date` values keep their fixed
/// offset, and Nushell `duration` values (such as `-1day`) are added to now.
///
/// # Errors
///
/// Returns a `LabeledError` pointing at the value if it is not a datetime.
pub fn from_value_flexible(
    value: &Value,
    context: &Context,
) -> Result<ZonedDateTime, LabeledError> {
    let span = value.span();
    let parsed = match value {
        Value::String { val, .. } => parse_flexible(val, context),
        Value::Date { val, .. } => Ok(from_nu(val)),
        Value::Duration { val, .. } => context
            .now()
            .checked_add(SignedDuration::from_nanos(*val))
            .context("duration moves the datetime out of range"),
        other => return Err(type_error("datetime", other)),
    };
    parsed.map_err(|e| invalid("datetime", e, span))
}

/// Parses a datetime received through the pipeline.
///
/// Strings use the piped parser (see [`parse_piped`]), with civil datetimes
/// placed in `system`. Nushell `date` values are accepted as well.
///
/// # Errors
///
/// Returns a `LabeledError` pointing at the value if it is not a datetime.
pub fn from_value_piped(value: &Value, system: &TimeZone) -> Result<ZonedDateTime, LabeledError> {
    let span = value.span();
    let parsed = match value {
        Value::String { val, .. } => parse_piped(val, system),
        Value::Date { val, .. } => Ok(from_nu(val)),
        other => return Err(type_error("datetime", other)),
    };
    parsed.map_err(|e| invalid("datetime", e, span))
}

/// Parses a datetime that must name an exact instant (see [`parse_strict`]).
/// Nushell `date` values are accepted as well.
///
/// # Errors
///
/// Returns a `LabeledError` pointing at the value if it is not a datetime.
pub fn from_value_strict(value: &Value) -> Result<ZonedDateTime, LabeledError> {
    let span = value.span();
    let parsed = match value {
        Value::String { val, .. } => parse_strict(val),
        Value::Date { val, .. } => Ok(from_nu(val)),
        other => return Err(type_error("datetime", other)),
    };
    parsed.map_err(|e| invalid("datetime", e, span))
}

/// Expresses `datetime` in `reference`'s time zone, keeping the same instant.
///
/// Jiff only counts days and larger units between datetimes in one time zone,
/// and a Nushell date (a fixed offset such as UTC for the literal `2026-12-25`)
/// rarely shares a zone with a datetime typed as text. Measuring in the
/// reference's zone is what makes `--largest day` work between the two.
pub fn in_zone_of(datetime: &ZonedDateTime, reference: &ZonedDateTime) -> ZonedDateTime {
    datetime.with_time_zone(reference.time_zone().clone())
}

/// Converts a datetime to the value dt outputs: a Nushell `date`.
///
/// A Nushell date holds an instant and a UTC offset, so the time zone's name
/// (e.g. `America/New_York`) is not kept. Use `dt format` for text that
/// includes it.
pub fn to_value(datetime: &ZonedDateTime, span: Span) -> Value {
    Value::date(nu_protocol::DateTime::from_zoned(datetime), span)
}

/// Builds a Nushell date from a strict datetime string, for command examples.
///
/// # Panics
///
/// Panics if `text` is not a valid strict datetime; examples are fixed strings,
/// so this is a programming error caught by the examples test.
pub fn example(text: &str) -> Value {
    to_value(
        &parse_strict(text).expect("command examples use valid datetimes"),
        Span::unknown(),
    )
}

/// Builds the error for a value of the wrong Nushell type.
pub fn type_error(expected: &str, value: &Value) -> LabeledError {
    LabeledError::new(format!(
        "Expected a {expected}, but got {}",
        value.get_type()
    ))
    .with_label(format!("expected a {expected}"), value.span())
}

/// Builds the error for a value of the right type that failed to parse.
pub fn invalid(what: &str, error: anyhow::Error, span: Span) -> LabeledError {
    // `{:#}` prints an anyhow error together with the chain of its causes.
    LabeledError::new(format!("Invalid {what}: {error:#}"))
        .with_label(format!("invalid {what}"), span)
}

/// Picks the time zone for an RFC 3339 offset; `Z` and `-00:00` mean "unknown".
fn offset_time_zone(offset: &PiecesOffset) -> anyhow::Result<TimeZone> {
    match offset {
        PiecesOffset::Zulu => Ok(TimeZone::unknown()),
        PiecesOffset::Numeric(numeric) => {
            if numeric.offset() == Offset::UTC && numeric.is_negative() {
                Ok(TimeZone::unknown())
            } else {
                Ok(TimeZone::fixed(numeric.offset()))
            }
        }
        // `PiecesOffset` is `#[non_exhaustive]`: Jiff may add variants later, so
        // Rust insists on a catch-all arm.
        unknown => anyhow::bail!("unrecognized parsed offset: {unknown:?}"),
    }
}

/// Places the civil date and time from `pieces` in `time_zone`.
fn civil_to_zoned(pieces: &Pieces<'_>, time_zone: TimeZone) -> anyhow::Result<ZonedDateTime> {
    let time = pieces.time().unwrap_or(civil::Time::midnight());
    Ok(pieces
        .date()
        .to_datetime(time)
        .to_zoned_datetime(time_zone)?)
}

/// Resolves relative descriptions such as `5pm next wed`; `None` if unrecognized.
fn parse_relative(relative: &ZonedDateTime, input: &str) -> anyhow::Result<Option<ZonedDateTime>> {
    match input {
        "now" => return Ok(Some(relative.clone())),
        "today" => return Ok(Some(relative.start_of_day()?)),
        "yesterday" => return Ok(Some(relative.yesterday()?.start_of_day()?)),
        "tomorrow" => return Ok(Some(relative.tomorrow()?.start_of_day()?)),
        _ => {}
    }
    let Some((first, rest)) = input.split_once(' ') else {
        if let Some(zdt) = parse_time(relative, input)? {
            return Ok(Some(zdt));
        }
        if let Some(zdt) = parse_friendly(relative, input)? {
            return Ok(Some(zdt));
        }
        if let Some(zdt) = parse_day(relative, input)? {
            return Ok(Some(zdt));
        }
        return match parse_weekday(input) {
            Ok(weekday) => Ok(Some(relative_weekday(relative, 0, weekday)?)),
            Err(_) => Ok(None),
        };
    };

    if let Some(at_time) = parse_time(relative, first)? {
        // A leading time of day (`5pm ...`) becomes the new reference point.
        if let Some(zdt) = parse_friendly(&at_time, rest)? {
            return Ok(Some(zdt));
        }
        let Some((first, rest)) = rest.split_once(' ') else {
            if let Ok(weekday) = parse_weekday(rest) {
                return Ok(Some(relative_weekday(&at_time, 0, weekday)?));
            }
            return parse_day(&at_time, rest);
        };
        let multiplier = parse_multiplier(first)?.unwrap_or(0);
        return match parse_weekday(rest) {
            Ok(weekday) => Ok(Some(relative_weekday(&at_time, multiplier, weekday)?)),
            Err(_) => Ok(None),
        };
    }
    if let Some(zdt) = parse_friendly(relative, input)? {
        return Ok(Some(zdt));
    }
    if let Some(multiplier) = parse_multiplier(first)? {
        return match parse_weekday(rest) {
            Ok(weekday) => Ok(Some(relative_weekday(relative, multiplier, weekday)?)),
            Err(_) => Ok(None),
        };
    }
    Ok(None)
}

/// Finds the `multiplier`th `weekday` from `relative`, where 0 means "this"
/// (today if it is that weekday, otherwise the next one).
fn relative_weekday(
    relative: &ZonedDateTime,
    multiplier: i32,
    weekday: Weekday,
) -> anyhow::Result<ZonedDateTime> {
    let multiplier = if multiplier == 0 {
        if relative.weekday() == weekday {
            return Ok(relative.clone());
        }
        1
    } else {
        multiplier
    };
    relative
        .nth_weekday(multiplier, weekday)
        .with_context(|| format!("failed to get {multiplier} {weekday:?}s after {relative}"))
}

/// Resolves a day keyword, keeping the time of day of `relative`.
fn parse_day(relative: &ZonedDateTime, input: &str) -> anyhow::Result<Option<ZonedDateTime>> {
    Ok(match input {
        "today" => Some(relative.clone()),
        "yesterday" => Some(relative.yesterday()?),
        "tomorrow" => Some(relative.tomorrow()?),
        _ => None,
    })
}

/// Parses `this`, `last`, `next`, an ordinal word up to `tenth`, or an integer.
fn parse_multiplier(input: &str) -> anyhow::Result<Option<i32>> {
    if let Ok(number) = input.parse::<i64>() {
        let number = i32::try_from(number).with_context(|| {
            format!("parsed `{number}` as a integer multiplier, but it's too big")
        })?;
        return Ok(Some(number));
    }
    Ok(Some(match input.to_ascii_lowercase().as_str() {
        "this" => 0,
        "last" => -1,
        "next" | "first" => 1,
        "second" => 2,
        "third" => 3,
        "fourth" => 4,
        "fifth" => 5,
        "sixth" => 6,
        "seventh" => 7,
        "eighth" => 8,
        "ninth" => 9,
        "tenth" => 10,
        _ => return Ok(None),
    }))
}

/// Adds a span in ISO 8601 or friendly format (`1d`, `3 days ago`) to `relative`.
fn parse_friendly(relative: &ZonedDateTime, input: &str) -> anyhow::Result<Option<ZonedDateTime>> {
    let Ok(span) = crate::span::parse(input) else {
        return Ok(None);
    };
    let zdt = relative
        .checked_add(span)
        .with_context(|| format!("failed to add `{span:#}` to `{relative}`"))?;
    Ok(Some(zdt))
}

/// Applies a time of day such as `17:30`, `5pm` or `5:30:15pm` to `relative`.
fn parse_time(relative: &ZonedDateTime, input: &str) -> anyhow::Result<Option<ZonedDateTime>> {
    const FORMATS: &[&str] = &["%I:%M:%S%P", "%I:%M%P", "%I%P", "%H:%M:%S", "%H:%M"];
    for format in FORMATS {
        if let Ok(time) = civil::Time::strptime(format, input) {
            return Ok(Some(relative.with().time(time).build()?));
        }
    }
    Ok(None)
}

/// Parses a weekday name or abbreviation (case-insensitive), as bttf does.
///
/// # Errors
///
/// Returns an error if the name is not a weekday.
pub fn parse_weekday(input: &str) -> anyhow::Result<Weekday> {
    Ok(match input.to_ascii_lowercase().as_str() {
        "sunday" | "sun" | "su" => Weekday::Sunday,
        "monday" | "mon" | "mo" => Weekday::Monday,
        "tuesday" | "tues" | "tue" | "tu" => Weekday::Tuesday,
        "wednesday" | "wed" | "we" => Weekday::Wednesday,
        "thursday" | "thurs" | "thu" | "th" => Weekday::Thursday,
        "friday" | "fri" | "fr" => Weekday::Friday,
        "saturday" | "sat" | "sa" => Weekday::Saturday,
        unknown => anyhow::bail!("unrecognized weekday: `{unknown}`"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saturday 2025-03-15 10:23 in New York, the reference time bttf's docs use.
    fn context() -> Context {
        Context::new(
            "2025-03-15T10:23:00-04:00[America/New_York]"
                .parse()
                .expect("valid reference datetime"),
        )
    }

    fn flexible(input: &str) -> String {
        parse_flexible(input, &context())
            .expect("input should parse")
            .to_string()
    }

    #[test]
    fn strict_accepts_exact_instants_only() {
        assert_eq!(
            parse_strict("2025-03-15T10:23:00-04:00")
                .expect("RFC 3339")
                .to_string(),
            "2025-03-15T10:23:00-04:00[-04:00]"
        );
        assert_eq!(
            parse_strict("2025-03-15T14:23:00Z")
                .expect("Zulu")
                .to_string(),
            "2025-03-15T14:23:00Z[Etc/Unknown]"
        );
        assert_eq!(
            parse_strict("Sat, 15 Mar 2025 10:23:00 -0400")
                .expect("RFC 2822")
                .timestamp()
                .to_string(),
            "2025-03-15T14:23:00Z"
        );
        assert!(parse_strict("2025-03-15").is_err());
        assert!(parse_strict("now").is_err());
        assert!(parse_strict("1d").is_err());
    }

    #[test]
    fn flexible_places_civil_datetimes_in_the_system_zone() {
        assert_eq!(
            flexible("2025-03-01"),
            "2025-03-01T00:00:00-05:00[America/New_York]"
        );
        assert_eq!(
            flexible("2025-03-15T10:23:00-00:00"),
            "2025-03-15T10:23:00Z[Etc/Unknown]"
        );
    }

    #[test]
    fn flexible_resolves_keywords_and_spans() {
        assert_eq!(
            flexible("now"),
            "2025-03-15T10:23:00-04:00[America/New_York]"
        );
        assert_eq!(
            flexible("today"),
            "2025-03-15T00:00:00-04:00[America/New_York]"
        );
        assert_eq!(
            flexible("tomorrow"),
            "2025-03-16T00:00:00-04:00[America/New_York]"
        );
        assert_eq!(
            flexible("-1d"),
            "2025-03-14T10:23:00-04:00[America/New_York]"
        );
        assert_eq!(
            flexible("1 day ago"),
            "2025-03-14T10:23:00-04:00[America/New_York]"
        );
        assert_eq!(
            flexible("P1M"),
            "2025-04-15T10:23:00-04:00[America/New_York]"
        );
    }

    #[test]
    fn flexible_resolves_times_and_weekdays() {
        assert_eq!(
            flexible("08:30"),
            "2025-03-15T08:30:00-04:00[America/New_York]"
        );
        assert_eq!(
            flexible("5pm tomorrow"),
            "2025-03-16T17:00:00-04:00[America/New_York]"
        );
        assert_eq!(
            flexible("5pm next Wed"),
            "2025-03-19T17:00:00-04:00[America/New_York]"
        );
        assert_eq!(
            flexible("5pm 1 week"),
            "2025-03-22T17:00:00-04:00[America/New_York]"
        );
        assert_eq!(
            flexible("this sat"),
            "2025-03-15T10:23:00-04:00[America/New_York]"
        );
        assert_eq!(
            flexible("thurs"),
            "2025-03-20T10:23:00-04:00[America/New_York]"
        );
        assert_eq!(
            flexible("last FRIDAY"),
            "2025-03-14T10:23:00-04:00[America/New_York]"
        );
        assert_eq!(
            flexible("next saturday"),
            "2025-03-22T10:23:00-04:00[America/New_York]"
        );
        assert!(parse_flexible("someday", &context()).is_err());
    }

    #[test]
    fn output_dates_keep_instant_and_offset() {
        let out = |input: &str| {
            let datetime = parse_strict(input).expect("valid datetime");
            nu_protocol::DateTime::from_zoned(&datetime).to_rfc3339()
        };
        assert_eq!(
            out("2025-03-15T10:23:00.5-04:00[America/New_York]"),
            "2025-03-15T10:23:00.500-04:00"
        );
        assert_eq!(
            out("1969-12-31T23:59:59.25Z"),
            "1969-12-31T23:59:59.250+00:00"
        );
        assert_eq!(
            out("-000001-06-01T00:00:00+05:45"),
            "-0001-06-01T00:00:00+05:45"
        );
        // RFC 3339 text rounds an offset with seconds to the minute, keeping the instant.
        assert_eq!(
            out("1850-06-01T12:00:00Z[America/New_York]"),
            "1850-06-01T07:04:00-04:56"
        );
        let from_back = from_nu(&nu_protocol::DateTime::from_zoned(
            &parse_strict("2025-07-01T12:00:00+05:45").expect("valid datetime"),
        ));
        assert_eq!(from_back.to_string(), "2025-07-01T12:00:00+05:45[+05:45]");
    }

    #[test]
    fn dates_survive_the_plugin_protocol_text_form() {
        // Nushell (and the plugin protocol) serialize dates as RFC 3339 text.
        for input in [
            "1850-06-01T12:00:00Z[America/New_York]",
            "2025-03-15T10:23:00.123456789-04:00[America/New_York]",
            "1969-07-20T20:17:40Z[Etc/Unknown]",
        ] {
            let datetime = parse_strict(input).expect("valid datetime");
            let value = to_value(&datetime, Span::test_data());
            let json = serde_json::to_string(&value).expect("serializable value");
            let back: Value = serde_json::from_str(&json).expect("deserializable value");
            let Value::Date { val, .. } = back else {
                panic!("expected a date, got {back:?}");
            };
            let round_trip = from_nu(&val);
            assert_eq!(round_trip.timestamp(), datetime.timestamp(), "{input}");
        }
    }

    #[test]
    fn values_of_each_nushell_type_parse() {
        let context = context();
        let date =
            nu_protocol::DateTime::parse_rfc3339("2025-03-15T10:23:00+05:30").expect("valid date");
        assert_eq!(
            from_value_flexible(&Value::test_date(date), &context)
                .expect("date value")
                .to_string(),
            "2025-03-15T10:23:00+05:30[+05:30]"
        );
        let one_hour = Value::test_duration(3_600_000_000_000);
        assert_eq!(
            from_value_flexible(&one_hour, &context)
                .expect("duration value")
                .to_string(),
            "2025-03-15T11:23:00-04:00[America/New_York]"
        );
        assert!(from_value_strict(&Value::test_string("tomorrow")).is_err());
        assert!(from_value_flexible(&Value::test_int(5), &context).is_err());
    }

    #[test]
    fn piped_accepts_civil_datetimes_in_the_system_zone_but_not_relative_forms() {
        let system = TimeZone::get("America/Chicago").expect("time zone");
        let piped = |input: &str| parse_piped(input, &system).map(|zdt| zdt.to_string());
        assert_eq!(
            piped("2017-08-25").expect("civil date"),
            "2017-08-25T00:00:00-05:00[America/Chicago]"
        );
        assert_eq!(
            piped("2017-08-25T12:30").expect("civil datetime"),
            "2017-08-25T12:30:00-05:00[America/Chicago]"
        );
        assert_eq!(
            piped("2017-08-25T12:30:00+02:00").expect("RFC 3339 keeps its offset"),
            "2017-08-25T12:30:00+02:00[+02:00]"
        );
        for relative in ["1d", "tomorrow", "now", "5pm", "last friday"] {
            let error = piped(relative).expect_err("relative forms are rejected");
            assert!(
                error.to_string().contains("only work as arguments"),
                "{relative}"
            );
        }
        for us_date in ["07/09/24", "7/9/24", "07/09/2024"] {
            assert_eq!(
                piped(us_date).expect("US date"),
                "2024-07-09T00:00:00-05:00[America/Chicago]",
                "{us_date}"
            );
        }
        assert!(piped("25/12/2024").is_err(), "month first only");
        assert!(piped("07/09").is_err(), "a year is required");
        let value = Value::test_string("2017-08-25");
        assert_eq!(
            from_value_piped(&value, &system)
                .expect("piped value")
                .to_string(),
            "2017-08-25T00:00:00-05:00[America/Chicago]"
        );
    }
}
