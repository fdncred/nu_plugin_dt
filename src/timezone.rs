//! Time zone parsing and listing, ported from bttf's `timezone.rs` (MIT OR Unlicense).

use std::sync::LazyLock;

use jiff::fmt::temporal::DateTimeParser;
use jiff::tz::TimeZone;
use nu_protocol::{LabeledError, Value};

use crate::context::Context;

static PARSER: DateTimeParser = DateTimeParser::new();

/// The available IANA time zone names in lexicographic order.
///
/// Some system databases carry `posix/` and `right/` copies of every zone. They
/// are skipped to keep the list readable, but can still be used by name.
static AVAILABLE: LazyLock<Vec<String>> = LazyLock::new(|| {
    let mut names: Vec<String> = jiff::tz::db()
        .available()
        .map(|name| name.as_str().to_string())
        .filter(|name| !name.starts_with("posix/") && !name.starts_with("right/"))
        .collect();
    names.sort();
    names
});

/// Borrowed views of [`AVAILABLE`] plus `system`, in the `&'static [&'static str]`
/// shape Nushell's static completion lists require.
static COMPLETIONS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    std::iter::once("system")
        .chain(AVAILABLE.iter().map(String::as_str))
        .collect()
});

/// Completions for an argument that is either a datetime or a time zone: the
/// datetime keywords (`now`, `today`, ...), `system` and every IANA name.
static DATETIME_OR_ZONE_COMPLETIONS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    crate::datetime::KEYWORDS
        .iter()
        .copied()
        .chain(COMPLETIONS.iter().copied())
        .collect()
});

/// The IANA time zone names that are available, sorted.
pub fn available() -> &'static [String] {
    &AVAILABLE
}

/// Completion candidates for a time zone argument: `system` and every IANA name.
pub fn completions() -> &'static [&'static str] {
    &COMPLETIONS
}

/// Completion candidates for an argument that may be a datetime or a time zone.
pub fn datetime_or_zone_completions() -> &'static [&'static str] {
    &DATETIME_OR_ZONE_COMPLETIONS
}

/// Parses a time zone: `system`, an IANA name (`America/New_York`), a fixed
/// offset (`-05:00`, `+1100`) or a POSIX rule (`EST5EDT,M3.2.0,M11.1.0`).
///
/// `system` means the caller's system time zone (honoring `$env.TZ`).
///
/// # Errors
///
/// Returns an error if the string is none of those.
pub fn parse(input: &str, context: &Context) -> anyhow::Result<TimeZone> {
    if input == "system" {
        return Ok(context.time_zone().clone());
    }
    Ok(PARSER.parse_time_zone(input)?)
}

/// Formats a UTC offset as `+HH:MM`, adding `:SS` only when needed.
pub fn offset_text(offset: jiff::tz::Offset) -> String {
    let sign = if offset.is_negative() { '-' } else { '+' };
    let total = offset.seconds().unsigned_abs();
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if seconds == 0 {
        format!("{sign}{hours:02}:{minutes:02}")
    } else {
        format!("{sign}{hours:02}:{minutes:02}:{seconds:02}")
    }
}

/// Parses a time zone from a Nushell string value.
///
/// # Errors
///
/// Returns a `LabeledError` pointing at the value if it is not a time zone.
pub fn from_value(value: &Value, context: &Context) -> Result<TimeZone, LabeledError> {
    match value {
        Value::String { val, .. } => {
            parse(val, context).map_err(|e| crate::datetime::invalid("time zone", e, value.span()))
        }
        other => Err(crate::datetime::type_error("time zone", other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        Context::new(
            "2025-03-15T10:23:00-04:00[America/New_York]"
                .parse()
                .expect("valid reference datetime"),
        )
    }

    #[test]
    fn every_time_zone_form_parses() {
        let context = context();
        let name = |input: &str| {
            let mut printed = String::new();
            jiff::fmt::temporal::DateTimePrinter::new()
                .print_time_zone(&parse(input, &context).expect("valid zone"), &mut printed)
                .expect("printable zone");
            printed
        };
        assert_eq!(name("system"), "America/New_York");
        assert_eq!(name("Australia/Sydney"), "Australia/Sydney");
        assert_eq!(name("-05:00"), "-05:00");
        assert_eq!(name("+1100"), "+11:00");
        assert_eq!(name("EST5EDT,M3.2.0,M11.1.0"), "EST5EDT,M3.2.0,M11.1.0");
        assert!(parse("Mars/Olympus", &context).is_err());
    }

    #[test]
    fn offsets_print_with_minutes() {
        let offset = |seconds| offset_text(jiff::tz::Offset::from_seconds(seconds).expect("valid"));
        assert_eq!(offset(0), "+00:00");
        assert_eq!(offset(-5 * 3600), "-05:00");
        assert_eq!(offset(5 * 3600 + 45 * 60), "+05:45");
        assert_eq!(offset(-(3600 + 30)), "-01:00:30");
    }

    #[test]
    fn completions_start_with_system_and_hide_posix_copies() {
        assert_eq!(completions().first(), Some(&"system"));
        assert!(completions().contains(&"America/New_York"));
        assert!(available().iter().all(|name| !name.starts_with("posix/")));
    }
}
