//! Datetime formats for `dt format` and `dt parse`, ported from the
//! `Format` flag type in bttf's `args/flags.rs` (MIT OR Unlicense).

use anyhow::Context as _;
use jiff::ZonedDateTime;
use jiff::fmt::{rfc2822, strtime, temporal};
use jiff::tz::TimeZone;

use crate::locale::StrtimeConfig;

/// Format names (and a few common `strftime` strings) offered when printing.
pub const PRINT_COMPLETIONS: &[&str] = &[
    "rfc9557",
    "rfc3339",
    "rfc2822",
    "rfc9110",
    "%Y-%m-%d",
    "%Y-%m-%d %H:%M:%S",
    "%Y-%m-%d %H:%M:%S %Z",
    "%A %Y-%m-%d %H:%M:%S %:z %Z %Q",
    "%B %d, %Y",
    "%c",
    "%s",
];

/// Every format `dt format -f` prints, with a description, for `dt format --list`:
/// the named formats, then each `strftime` directive Jiff supports.
pub const FORMAT_LIST: &[(&str, &str)] = &[
    (
        "rfc9557",
        "RFC 3339 plus the time zone name in brackets (the default)",
    ),
    (
        "rfc3339",
        "RFC 3339, the ISO 8601 profile with a UTC offset",
    ),
    ("rfc2822", "RFC 2822, as in email headers"),
    ("rfc9110", "RFC 9110, as in HTTP headers, always in GMT"),
    ("%%", "A literal %"),
    ("%A", "The full weekday name"),
    ("%a", "The abbreviated weekday name"),
    ("%B", "The full month name"),
    ("%b", "The abbreviated month name"),
    ("%h", "The abbreviated month name, like %b"),
    ("%C", "The century of the year, not padded"),
    ("%c", "The date and clock time in the locale"),
    ("%D", "Equivalent to %m/%d/%y"),
    ("%d", "The day of the month, zero padded"),
    ("%e", "The day of the month, space padded"),
    ("%F", "Equivalent to %Y-%m-%d"),
    ("%f", "Fractional seconds, up to nanosecond precision"),
    (
        "%.f",
        "Fractional seconds with a leading dot, up to nanosecond precision; empty when zero",
    ),
    ("%N", "Fractional seconds in nanoseconds, like %9f"),
    (
        "%G",
        "The ISO 8601 week-based year, zero padded to 4 digits",
    ),
    (
        "%g",
        "The two-digit ISO 8601 week-based year (1969 to 2068), zero padded",
    ),
    ("%H", "The hour on a 24-hour clock, zero padded"),
    ("%I", "The hour on a 12-hour clock, zero padded"),
    (
        "%j",
        "The day of the year (1 to 366), zero padded to 3 digits",
    ),
    ("%k", "The hour on a 24-hour clock, space padded"),
    ("%l", "The hour on a 12-hour clock, space padded"),
    ("%M", "The minute, zero padded"),
    ("%m", "The month, zero padded"),
    ("%n", "A newline"),
    ("%P", "am or pm"),
    ("%p", "AM or PM"),
    ("%Q", "The IANA time zone name, or %z when there is none"),
    ("%:Q", "The IANA time zone name, or %:z when there is none"),
    ("%q", "The quarter of the year"),
    ("%R", "Equivalent to %H:%M"),
    ("%r", "The 12-hour clock time in the locale"),
    ("%S", "The second, zero padded"),
    ("%s", "The Unix timestamp in seconds"),
    ("%T", "Equivalent to %H:%M:%S"),
    ("%t", "A tab"),
    (
        "%U",
        "The week of the year, where week 1 starts on the first Sunday, zero padded",
    ),
    ("%u", "The day of the week, Monday = 1 to Sunday = 7"),
    (
        "%V",
        "The ISO 8601 week of the week-based year, zero padded",
    ),
    (
        "%W",
        "The week of the year, where week 1 starts on the first Monday, zero padded",
    ),
    ("%w", "The day of the week, Sunday = 0 to Saturday = 6"),
    ("%X", "The clock time in the locale"),
    ("%x", "The date in the locale"),
    ("%Y", "The full year, zero padded to 4 digits"),
    ("%y", "The two-digit year (1969 to 2068), zero padded"),
    ("%Z", "The time zone abbreviation, e.g. EDT"),
    ("%z", "The UTC offset as +HHMM, with seconds when needed"),
    ("%:z", "The UTC offset as +HH:MM, with seconds when needed"),
    ("%::z", "The UTC offset as +HH:MM:SS"),
    (
        "%:::z",
        "The UTC offset as +HH, with minutes and seconds when needed",
    ),
];

/// Format names (and a few common `strptime` strings) offered when parsing.
pub const PARSE_COMPLETIONS: &[&str] = &[
    "rfc9557",
    "rfc3339",
    "rfc2822",
    "rfc9110",
    "flexible",
    "%Y-%m-%d",
    "%Y-%m-%d %H:%M:%S",
    "%m/%d/%y",
    "%Y-%m-%d %Q",
    "%G-W%V-%u",
    "%s",
];

static TEMPORAL_PARSER: temporal::DateTimeParser = temporal::DateTimeParser::new();
static RFC2822_PARSER: rfc2822::DateTimeParser = rfc2822::DateTimeParser::new();
static RFC2822_PRINTER: rfc2822::DateTimePrinter = rfc2822::DateTimePrinter::new();

/// How to print or parse a datetime.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Format {
    /// `2025-03-15T10:23:00-04:00[America/New_York]` (the default).
    #[default]
    Rfc9557,
    /// `2025-03-15T10:23:00-04:00`.
    Rfc3339,
    /// `Sat, 15 Mar 2025 10:23:00 -0400`.
    Rfc2822,
    /// `Sat, 15 Mar 2025 14:23:00 GMT`.
    Rfc9110,
    /// A `strftime`/`strptime` format string, recognized by containing `%`.
    Strtime(String),
    /// bttf's flexible datetime syntax, including relative datetimes (parsing only).
    Flexible,
}

impl Format {
    /// Parses a format name, or any string containing `%` as a `strftime` format.
    ///
    /// # Errors
    ///
    /// Returns an error for an unknown name without a `%`.
    pub fn parse_name(name: &str) -> anyhow::Result<Format> {
        Ok(match name {
            "rfc9557" => Format::Rfc9557,
            "rfc3339" => Format::Rfc3339,
            "rfc2822" => Format::Rfc2822,
            "rfc9110" => Format::Rfc9110,
            "flexible" => Format::Flexible,
            other if other.contains('%') => Format::Strtime(other.to_string()),
            unknown => anyhow::bail!("unrecognized format `{unknown}`"),
        })
    }

    /// Prints `datetime` in this format; locale directives use `config`.
    ///
    /// # Errors
    ///
    /// Returns an error for `flexible`, or if the datetime cannot be represented
    /// in the format (e.g. `%Z` without a zone abbreviation).
    pub fn format(
        &self,
        config: &StrtimeConfig,
        datetime: &ZonedDateTime,
    ) -> anyhow::Result<String> {
        self.format_impl(config, datetime)
            .with_context(|| format!("formatting datetime `{datetime}` for format {self} failed"))
    }

    fn format_impl(
        &self,
        config: &StrtimeConfig,
        datetime: &ZonedDateTime,
    ) -> anyhow::Result<String> {
        Ok(match self {
            Format::Rfc9557 => datetime.to_string(),
            Format::Rfc3339 => {
                if datetime.time_zone().is_unknown() {
                    datetime.timestamp().to_string()
                } else {
                    datetime
                        .timestamp()
                        .display_with_offset(datetime.offset())
                        .to_string()
                }
            }
            Format::Rfc2822 => RFC2822_PRINTER
                .zoned_datetime_to_string(datetime)
                .context("RFC 2822 formatting failed")?,
            Format::Rfc9110 => RFC2822_PRINTER
                .timestamp_to_rfc9110_string(&datetime.timestamp())
                .context("RFC 9110 formatting failed")?,
            Format::Strtime(format) => strtime::BrokenDownTime::from(datetime)
                .to_string_with_config(config, format.as_str())?,
            Format::Flexible => {
                anyhow::bail!("flexible format not allowed when formatting a datetime")
            }
        })
    }

    /// Parses `input` in this format.
    ///
    /// `flexible` resolves relative datetimes against `relative`. A `strptime`
    /// format that yields no offset or time zone is interpreted in `system`.
    ///
    /// # Errors
    ///
    /// Returns an error if `input` does not match the format.
    pub fn parse(
        &self,
        input: &str,
        relative: &ZonedDateTime,
        system: &TimeZone,
    ) -> anyhow::Result<ZonedDateTime> {
        self.parse_impl(input, relative, system)
            .with_context(|| format!("parsing datetime `{input}` for format {self} failed"))
    }

    fn parse_impl(
        &self,
        input: &str,
        relative: &ZonedDateTime,
        system: &TimeZone,
    ) -> anyhow::Result<ZonedDateTime> {
        Ok(match self {
            Format::Rfc9557 => TEMPORAL_PARSER.parse_zoned_datetime(input)?,
            Format::Rfc3339 => {
                let pieces = temporal::Pieces::parse(input)?;
                if let Some(annotation) = pieces.time_zone_annotation() {
                    anyhow::bail!(
                        "found RFC 9557 time zone annotation {annotation:?} which is not \
                         supported in RFC 3339"
                    );
                }
                if pieces.offset().is_none() {
                    anyhow::bail!("RFC 3339 timestamp requires an offset, but none was found");
                }
                crate::datetime::parse_strict(input)?
            }
            Format::Rfc2822 | Format::Rfc9110 => RFC2822_PARSER.parse_zoned_datetime(input)?,
            Format::Strtime(format) => {
                let parsed = strtime::parse(format.as_str(), input)?;
                match parsed.to_zoned_datetime() {
                    Ok(zdt) => return Ok(zdt),
                    // Only fall back to the system zone when nothing zone-like was
                    // parsed; otherwise the parse error is the real problem.
                    Err(err) if parsed.offset().is_some() || parsed.iana_time_zone().is_some() => {
                        return Err(err.into());
                    }
                    Err(_) => {}
                }
                parsed.to_datetime()?.to_zoned_datetime(system.clone())?
            }
            Format::Flexible => {
                crate::datetime::parse_flexible_relative_to(input, relative, system)?
            }
        })
    }
}

impl std::fmt::Display for Format {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Format::Rfc9557 => write!(f, "rfc9557"),
            Format::Rfc3339 => write!(f, "rfc3339"),
            Format::Rfc2822 => write!(f, "rfc2822"),
            Format::Rfc9110 => write!(f, "rfc9110"),
            Format::Strtime(format) => write!(f, "`{format}`"),
            Format::Flexible => write!(f, "flexible"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_york() -> ZonedDateTime {
        "2025-03-15T10:23:00-04:00[America/New_York]"
            .parse()
            .expect("valid datetime")
    }

    fn print(name: &str) -> String {
        let config = crate::locale::Locale::unknown()
            .to_formatter()
            .map(|formatter| strtime::Config::new().custom(formatter))
            .expect("formatter for the unknown locale");
        Format::parse_name(name)
            .expect("valid format")
            .format(&config, &new_york())
            .expect("printable")
    }

    #[test]
    fn named_formats_print_like_bttf() {
        assert_eq!(
            print("rfc9557"),
            "2025-03-15T10:23:00-04:00[America/New_York]"
        );
        assert_eq!(print("rfc3339"), "2025-03-15T10:23:00-04:00");
        assert_eq!(print("rfc2822"), "Sat, 15 Mar 2025 10:23:00 -0400");
        assert_eq!(print("rfc9110"), "Sat, 15 Mar 2025 14:23:00 GMT");
        assert_eq!(
            print("%A %Y-%m-%d %H:%M:%S %:z %Z %Q"),
            "Saturday 2025-03-15 10:23:00 -04:00 EDT America/New_York"
        );
        assert!(Format::parse_name("iso").is_err());
    }

    #[test]
    fn strptime_without_zone_uses_the_system_zone() {
        let system = TimeZone::get("America/New_York").expect("known zone");
        let parse = |format: &str, input: &str| {
            Format::parse_name(format)
                .expect("valid format")
                .parse(input, &new_york(), &system)
                .expect("parsable")
                .to_string()
        };
        assert_eq!(
            parse("%m/%d/%y", "03/15/25"),
            "2025-03-15T00:00:00-04:00[America/New_York]"
        );
        assert_eq!(
            parse("%Y-%m-%d %Q", "2025-03-15 Australia/Tasmania"),
            "2025-03-15T00:00:00+11:00[Australia/Tasmania]"
        );
        assert_eq!(
            parse("flexible", "1 hour ago"),
            "2025-03-15T09:23:00-04:00[America/New_York]"
        );
        assert!(
            Format::Rfc3339
                .parse("2025-03-15", &new_york(), &system)
                .is_err()
        );
    }
}
