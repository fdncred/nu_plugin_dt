//! Locale-aware `strftime` directives (`%c`, `%x`, `%X`, `%r`), ported from
//! bttf's `locale/` module (MIT OR Unlicense).
//!
//! With the `locale` cargo feature (on by default, as in bttf) these directives
//! are rendered by ICU4X in the locale Nushell's own `format date` uses:
//! `$env.LC_ALL`, then `$env.LC_TIME`, then `$env.LANG`, then the operating
//! system's locale. Without the feature, Jiff's built-in POSIX-style rendering
//! is used whatever the locale.

use std::cell::RefCell;

use jiff::fmt::strtime::Config;
use nu_plugin::EngineInterface;
use nu_protocol::{LabeledError, Span};

pub use self::inner::{Locale, StrtimeLocaleFormatter};

/// The `strftime` configuration whose locale directives use [`Locale`].
pub type StrtimeConfig = Config<StrtimeLocaleFormatter>;

/// Reads the locale Nushell uses for dates from the caller's environment.
///
/// The lookup is Nushell's own (`LC_ALL`, `LC_TIME`, `LANG`, then the system
/// locale), so `%c` matches `format date`. POSIX names such as `de_DE.UTF-8`
/// or `de_DE@euro` become the BCP 47 tag `de-DE`. A name ICU4X does not
/// understand, such as `C` or `POSIX`, gives the unknown locale.
///
/// The locale's formatters are built once here so that a locale ICU4X cannot
/// format fails the command up front.
///
/// # Errors
///
/// Returns a `LabeledError` if the environment cannot be read or ICU4X cannot
/// format the locale.
pub fn from_env(engine: &EngineInterface, span: Span) -> Result<Locale, LabeledError> {
    // One engine call for the whole environment instead of one per variable.
    let env = engine.get_env_vars()?;
    let name = nu_utils::get_locale_from_env_vars(Some("LC_TIME"), |name: &str| {
        env.get(name)
            .and_then(|value| value.as_str().ok())
            .map(str::to_string)
    });
    let locale = name
        .as_deref()
        .and_then(posix_to_bcp47)
        .unwrap_or_else(Locale::unknown);
    with_strtime_config(&locale, |_| ()).map_err(|e| {
        LabeledError::new(format!("Failed to load locale '{locale}': {e:#}"))
            .with_label("locale formatter unavailable", span)
    })?;
    Ok(locale)
}

/// Converts a POSIX locale name (`de_DE`, `de_DE.UTF-8`, `de_DE@euro`) to a
/// locale, or `None` when it names no language ICU4X knows (`C`, `POSIX`).
fn posix_to_bcp47(name: &str) -> Option<Locale> {
    // `split` always yields at least one piece, so `next()` is never `None`.
    let language_and_region = name.split(['.', '@']).next().unwrap_or(name);
    // `POSIX` would otherwise parse as a five-letter language code.
    if matches!(language_and_region, "C" | "POSIX") {
        return None;
    }
    language_and_region.replace('_', "-").parse().ok()
}

/// Calls `f` with the `strftime` configuration for `locale`.
///
/// ICU4X formatters cannot move between threads (they are not `Send`), but a
/// streamed command runs on whichever thread Nushell drives it from. So each
/// thread builds the configuration for a locale once and keeps it.
///
/// # Errors
///
/// Returns an error if the locale's formatters cannot be built.
pub fn with_strtime_config<R>(
    locale: &Locale,
    f: impl FnOnce(&StrtimeConfig) -> R,
) -> anyhow::Result<R> {
    thread_local! {
        // `RefCell` allows mutating the cache through the shared thread-local handle.
        static CACHE: RefCell<Option<(String, StrtimeConfig)>> = const { RefCell::new(None) };
    }
    let key = locale.to_string();
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let config = match cache.take() {
            Some((cached, config)) if cached == key => config,
            _ => Config::new().custom(locale.to_formatter()?),
        };
        let result = f(&config);
        *cache = Some((key, config));
        Ok(result)
    })
}

#[cfg(feature = "locale")]
mod inner {
    use icu_calendar::{Date, Iso};
    use icu_datetime::DateTimeFormatter as IcuDateTimeFormatter;
    use icu_datetime::DateTimeFormatterPreferences;
    use icu_datetime::fieldsets::enums::{
        CompositeFieldSet, DateAndTimeFieldSet, DateFieldSet, TimeFieldSet, ZoneFieldSet,
    };
    use icu_datetime::fieldsets::zone::SpecificShort;
    use icu_datetime::fieldsets::{T, YMD, YMDET};
    use icu_datetime::preferences::HourCycle;
    use icu_locale::Locale as IcuLocale;
    use icu_time::zone::models::AtTime;
    use icu_time::{Time, TimeZoneInfo, ZonedDateTime};
    use jiff::fmt::Write;
    use jiff::fmt::strtime::{BrokenDownTime, Custom, Extension};
    use jiff_icu::ConvertInto;
    use writeable::Writeable;

    /// A BCP 47 locale such as `en-US` or `de`, or the unknown locale `und`.
    #[derive(Clone, Debug)]
    pub struct Locale(IcuLocale);

    impl Locale {
        /// The unknown locale, used when the environment names no usable locale.
        pub fn unknown() -> Locale {
            Locale(IcuLocale::UNKNOWN)
        }

        /// Builds the ICU4X formatters behind `%c`, `%x`, `%X` and `%r`.
        ///
        /// # Errors
        ///
        /// Returns an error if ICU4X has no data for the locale.
        pub fn to_formatter(&self) -> anyhow::Result<StrtimeLocaleFormatter> {
            let zone = ZoneFieldSet::SpecificShort(SpecificShort);
            // The unknown locale omits the zone from `%c`, matching POSIX `date`.
            let field_set = if self.0.id.language.is_unknown() {
                CompositeFieldSet::DateTime(DateAndTimeFieldSet::YMDET(YMDET::medium()))
            } else {
                CompositeFieldSet::DateTimeZone(
                    DateAndTimeFieldSet::YMDET(YMDET::medium()).with_zone(zone),
                )
            };
            let datetime = IcuDateTimeFormatter::try_new((&self.0).into(), field_set)?;
            let date =
                IcuDateTimeFormatter::try_new((&self.0).into(), DateFieldSet::YMD(YMD::medium()))?;
            let time =
                IcuDateTimeFormatter::try_new((&self.0).into(), TimeFieldSet::T(T::medium()))?;
            let mut preferences = DateTimeFormatterPreferences::from(&self.0);
            preferences.hour_cycle = Some(HourCycle::H12);
            let time12 = IcuDateTimeFormatter::try_new(preferences, TimeFieldSet::T(T::medium()))?;
            Ok(StrtimeLocaleFormatter {
                datetime,
                date,
                time,
                time12,
            })
        }
    }

    impl std::str::FromStr for Locale {
        type Err = anyhow::Error;

        fn from_str(text: &str) -> anyhow::Result<Locale> {
            Ok(Locale(text.parse::<IcuLocale>()?))
        }
    }

    impl std::fmt::Display for Locale {
        fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            write!(f, "{}", self.0)
        }
    }

    /// Formats Jiff's locale directives with ICU4X.
    #[derive(Debug)]
    pub struct StrtimeLocaleFormatter {
        datetime: IcuDateTimeFormatter<CompositeFieldSet>,
        date: IcuDateTimeFormatter<DateFieldSet>,
        time: IcuDateTimeFormatter<TimeFieldSet>,
        time12: IcuDateTimeFormatter<TimeFieldSet>,
    }

    /// Builds the error Jiff expects when ICU4X fails to write.
    fn icu_error(what: &str) -> jiff::Error {
        jiff::Error::from_args(format_args!("failed to format {what} using ICU4X locale"))
    }

    // Implementing Jiff's `Custom` trait is how `%c` and friends are overridden;
    // each method receives the broken-down time and writes into `wtr`.
    impl Custom for StrtimeLocaleFormatter {
        fn format_datetime(
            &self,
            _config: &jiff::fmt::strtime::Config<dyn Custom + '_>,
            _ext: &Extension,
            tm: &BrokenDownTime,
            wtr: &mut dyn Write,
        ) -> Result<(), jiff::Error> {
            let zdt = tm.to_zoned_datetime()?;
            let zdt: ZonedDateTime<Iso, TimeZoneInfo<AtTime>> = (&zdt).convert_into();
            self.datetime
                .format(&zdt)
                .write_to(&mut JiffToStdWrite(wtr))
                .map_err(|_| icu_error("datetime"))
        }

        fn format_date(
            &self,
            _config: &jiff::fmt::strtime::Config<dyn Custom + '_>,
            _ext: &Extension,
            tm: &BrokenDownTime,
            wtr: &mut dyn Write,
        ) -> Result<(), jiff::Error> {
            let date: Date<Iso> = tm.to_date()?.convert_into();
            self.date
                .format(&date)
                .write_to(&mut JiffToStdWrite(wtr))
                .map_err(|_| icu_error("date"))
        }

        fn format_time(
            &self,
            _config: &jiff::fmt::strtime::Config<dyn Custom + '_>,
            _ext: &Extension,
            tm: &BrokenDownTime,
            wtr: &mut dyn Write,
        ) -> Result<(), jiff::Error> {
            let time: Time = tm.to_time()?.convert_into();
            self.time
                .format(&time)
                .write_to(&mut JiffToStdWrite(wtr))
                .map_err(|_| icu_error("time"))
        }

        fn format_12hour_time(
            &self,
            _config: &jiff::fmt::strtime::Config<dyn Custom + '_>,
            _ext: &Extension,
            tm: &BrokenDownTime,
            wtr: &mut dyn Write,
        ) -> Result<(), jiff::Error> {
            let time: Time = tm.to_time()?.convert_into();
            self.time12
                .format(&time)
                .write_to(&mut JiffToStdWrite(wtr))
                .map_err(|_| icu_error("time"))
        }
    }

    /// Adapts Jiff's writer to `std::fmt::Write`, which ICU4X writes into.
    struct JiffToStdWrite<W>(W);

    impl<W: Write> std::fmt::Write for JiffToStdWrite<W> {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.write_str(s).map_err(|_| std::fmt::Error)
        }
    }
}

#[cfg(not(feature = "locale"))]
mod inner {
    /// Without the `locale` feature, only the unknown locale exists.
    #[derive(Clone, Debug)]
    pub struct Locale(());

    impl Locale {
        /// The unknown locale.
        pub fn unknown() -> Locale {
            Locale(())
        }

        /// Uses Jiff's built-in rendering of the locale directives.
        ///
        /// # Errors
        ///
        /// Never fails; the `Result` matches the `locale` feature's signature.
        pub fn to_formatter(&self) -> anyhow::Result<StrtimeLocaleFormatter> {
            Ok(jiff::fmt::strtime::DefaultCustom::new())
        }
    }

    impl std::str::FromStr for Locale {
        type Err = anyhow::Error;

        fn from_str(_: &str) -> anyhow::Result<Locale> {
            anyhow::bail!(
                "dt must be compiled with the `locale` feature to format datetimes in a \
                 particular locale"
            )
        }
    }

    impl std::fmt::Display for Locale {
        fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            write!(f, "und")
        }
    }

    /// Jiff's built-in POSIX-style locale rendering.
    pub type StrtimeLocaleFormatter = jiff::fmt::strtime::DefaultCustom;
}

#[cfg(all(test, feature = "locale"))]
mod tests {
    use super::*;

    fn bcp47(name: &str) -> Option<String> {
        posix_to_bcp47(name).map(|locale| locale.to_string())
    }

    #[test]
    fn posix_names_become_bcp47_tags() {
        assert_eq!(bcp47("de_DE.UTF-8").as_deref(), Some("de-DE"));
        assert_eq!(bcp47("de_DE@euro").as_deref(), Some("de-DE"));
        assert_eq!(bcp47("en_US").as_deref(), Some("en-US"));
        assert_eq!(bcp47("fr").as_deref(), Some("fr"));
        assert_eq!(bcp47("C"), None);
        assert_eq!(bcp47("C.UTF-8"), None);
        assert_eq!(bcp47("POSIX"), None);
    }
}
