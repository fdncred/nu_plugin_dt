//! Per-call settings that bttf reads from its process environment.
//!
//! A plugin process is started once and then serves many calls, so its own
//! environment goes stale as soon as the user changes `$env` in Nushell. The
//! system time zone is therefore read from the caller's Nushell environment
//! (`$env.TZ`) on every call.

use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use nu_plugin::EngineInterface;
use nu_protocol::{LabeledError, Span, Value};

/// The current time, in the system time zone, that relative datetimes resolve against.
#[derive(Clone, Debug)]
pub struct Context {
    now: ZonedDateTime,
}

impl Context {
    /// Builds the context for one call from the caller's environment.
    ///
    /// `$env.TZ` overrides the system time zone.
    ///
    /// # Arguments
    ///
    /// * `engine` - The engine interface of the running call
    /// * `span` - The call span, used to label errors
    ///
    /// # Errors
    ///
    /// Returns a `LabeledError` if `TZ` is set to a value that cannot be
    /// understood.
    pub fn from_engine(engine: &EngineInterface, span: Span) -> Result<Context, LabeledError> {
        let time_zone = match engine.get_env_var("TZ")? {
            Some(Value::String { val, .. }) => time_zone_from_env(&val).map_err(|e| {
                LabeledError::new(format!("Invalid TZ environment variable '{val}': {e}"))
                    .with_label("while reading $env.TZ", span)
            })?,
            _ => TimeZone::system(),
        };
        Ok(Context {
            now: Timestamp::now().to_zoned_datetime(time_zone),
        })
    }

    /// Builds a context with a fixed current time, whose time zone is also the
    /// system time zone. Used by tests.
    #[cfg(test)]
    pub fn new(now: ZonedDateTime) -> Context {
        Context { now }
    }

    /// The current time, in the system time zone.
    pub fn now(&self) -> &ZonedDateTime {
        &self.now
    }

    /// The system time zone (from `$env.TZ` when it is set).
    pub fn time_zone(&self) -> &TimeZone {
        self.now.time_zone()
    }
}

/// Interprets a `TZ` value the way Unix tools (and Jiff) do.
///
/// An empty value means UTC, a leading `:` is ignored, a path containing
/// `zoneinfo/` names the zone after that component, then IANA names are tried
/// before POSIX TZ rules such as `EST5EDT,M3.2.0,M11.1.0`.
fn time_zone_from_env(value: &str) -> Result<TimeZone, jiff::Error> {
    if value.is_empty() {
        return Ok(TimeZone::UTC);
    }
    let name = value.strip_prefix(':').unwrap_or(value);
    let name = match name.rfind("zoneinfo/") {
        Some(position) => &name[position + "zoneinfo/".len()..],
        None => name,
    };
    TimeZone::get(name).or_else(|lookup_error| TimeZone::posix(name).map_err(|_| lookup_error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tz_values_follow_unix_conventions() {
        let name = |value: &str| {
            time_zone_from_env(value)
                .expect("valid TZ")
                .iana_name()
                .map(str::to_string)
        };
        assert_eq!(name(""), Some("UTC".to_string()));
        assert_eq!(
            name(":America/New_York"),
            Some("America/New_York".to_string())
        );
        assert_eq!(
            name("/usr/share/zoneinfo/Asia/Kolkata"),
            Some("Asia/Kolkata".to_string())
        );
        let posix = time_zone_from_env("EST5EDT,M3.2.0,M11.1.0").expect("POSIX rule");
        assert!(posix.iana_name().is_none());
        assert!(time_zone_from_env("Not/AZone").is_err());
    }
}
