//! `dt part`: extract one calendar or time unit of datetimes as integers.
//!
//! bttf has no such command. Besides the spellings dt's other commands
//! accept (`yr`, `mos`, `µs`), units take SQL `DATEPART`-style aliases (`qq`,
//! `dy`, `dw`) and PostgreSQL `EXTRACT` names (`dow`, `isodow`, `epoch`).

use anyhow::Context as _;
use jiff::ZonedDateTime;
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, Spanned, SyntaxShape, Type,
    Value, record,
};

use crate::context::Context;
use crate::{datetime, flags, input};

/// A calendar or time unit that can be read from a datetime as an integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Year,
    IsoYear,
    Quarter,
    Month,
    Week,
    WeekSunday,
    WeekMonday,
    Day,
    DayOfYear,
    Weekday,
    IsoWeekday,
    DaysInMonth,
    DaysInYear,
    Hour,
    Minute,
    Second,
    Millisecond,
    Microsecond,
    Nanosecond,
    SubsecNanosecond,
    Offset,
    Epoch,
    EpochMillis,
    EpochMicros,
    EpochNanos,
}

/// One unit as `--list` shows it: its name, the other spellings it accepts and
/// what it measures.
struct PartSpec {
    part: Part,
    name: &'static str,
    aliases: &'static [&'static str],
    description: &'static str,
}

/// Every unit, in the order `--list` and completions show them. Parsing,
/// completions and `--list` all read this one table.
const PARTS: &[PartSpec] = &[
    PartSpec {
        part: Part::Year,
        name: "year",
        aliases: &["years", "yrs", "yr", "y", "yyyy", "yy"],
        description: "Calendar year, e.g. 2025",
    },
    PartSpec {
        part: Part::IsoYear,
        name: "iso-year",
        aliases: &["isoyear", "iso-yr", "week-year"],
        description: "ISO 8601 week-numbering year, which differs from the calendar year \
                      for some days around January 1",
    },
    PartSpec {
        part: Part::Quarter,
        name: "quarter",
        aliases: &["quarters", "qtrs", "qtr", "qs", "qq", "q"],
        description: "Quarter of the year, 1 to 4",
    },
    PartSpec {
        part: Part::Month,
        name: "month",
        aliases: &["months", "mos", "mo", "mths", "mth", "mon", "mm"],
        description: "Month of the year, 1 to 12",
    },
    PartSpec {
        part: Part::Week,
        name: "week",
        aliases: &[
            "weeks", "wks", "wk", "ww", "iso-week", "iso_week", "isoweek", "isowk", "isoww",
        ],
        description: "ISO 8601 week of the ISO year, 1 to 53 (weeks start on Monday)",
    },
    PartSpec {
        part: Part::WeekSunday,
        name: "week-sunday",
        aliases: &["wk-sunday", "w-sunday"],
        description: "Week of the year, 0 to 53, where week 1 starts on the first Sunday \
                      (strftime %U)",
    },
    PartSpec {
        part: Part::WeekMonday,
        name: "week-monday",
        aliases: &["wk-monday", "w-monday"],
        description: "Week of the year, 0 to 53, where week 1 starts on the first Monday \
                      (strftime %W)",
    },
    PartSpec {
        part: Part::Day,
        name: "day",
        aliases: &["days", "dd", "d", "day-of-month", "dom"],
        description: "Day of the month, 1 to 31",
    },
    PartSpec {
        part: Part::DayOfYear,
        name: "day-of-year",
        aliases: &["dayofyear", "doy", "dy", "yday"],
        description: "Day of the year, 1 to 366",
    },
    PartSpec {
        part: Part::Weekday,
        name: "weekday",
        aliases: &["day-of-week", "dayofweek", "dow", "dw", "wday", "wds", "wd"],
        description: "Day of the week, Sunday = 0 to Saturday = 6",
    },
    PartSpec {
        part: Part::IsoWeekday,
        name: "iso-weekday",
        aliases: &["isoweekday", "iso-dow", "isodow"],
        description: "ISO 8601 day of the week, Monday = 1 to Sunday = 7",
    },
    PartSpec {
        part: Part::DaysInMonth,
        name: "days-in-month",
        aliases: &[],
        description: "Number of days in the month, 28 to 31",
    },
    PartSpec {
        part: Part::DaysInYear,
        name: "days-in-year",
        aliases: &[],
        description: "Number of days in the year, 365 or 366",
    },
    PartSpec {
        part: Part::Hour,
        name: "hour",
        aliases: &["hours", "hrs", "hr", "h", "hh"],
        description: "Hour of the day, 0 to 23",
    },
    PartSpec {
        part: Part::Minute,
        name: "minute",
        aliases: &["minutes", "mins", "min", "mi", "n"],
        description: "Minute of the hour, 0 to 59",
    },
    PartSpec {
        part: Part::Second,
        name: "second",
        aliases: &["seconds", "secs", "sec", "s", "ss"],
        description: "Second of the minute, 0 to 59",
    },
    PartSpec {
        part: Part::Millisecond,
        name: "millisecond",
        aliases: &["milliseconds", "millis", "milli", "msecs", "msec", "ms"],
        description: "Millisecond digits of the second, 0 to 999",
    },
    PartSpec {
        part: Part::Microsecond,
        name: "microsecond",
        aliases: &[
            "microseconds",
            "micros",
            "micro",
            "usecs",
            "µsecs",
            "usec",
            "µsec",
            "us",
            "µs",
            "mcs",
        ],
        description: "Microsecond digits after the milliseconds, 0 to 999",
    },
    PartSpec {
        part: Part::Nanosecond,
        name: "nanosecond",
        aliases: &["nanoseconds", "nanos", "nano", "nsecs", "nsec", "ns"],
        description: "Nanosecond digits after the microseconds, 0 to 999",
    },
    PartSpec {
        part: Part::SubsecNanosecond,
        name: "subsec-nanosecond",
        aliases: &["subsec-nanos", "subsec"],
        description: "Whole fraction of the second in nanoseconds, 0 to 999999999",
    },
    PartSpec {
        part: Part::Offset,
        name: "offset",
        aliases: &["utc-offset", "tzoffset", "tz"],
        description: "UTC offset in seconds, positive east of UTC",
    },
    PartSpec {
        part: Part::Epoch,
        name: "epoch",
        aliases: &["epoch-seconds", "epoch-secs", "unix", "timestamp"],
        description: "Seconds since 1970-01-01T00:00:00Z",
    },
    PartSpec {
        part: Part::EpochMillis,
        name: "epoch-millis",
        aliases: &["epoch-milliseconds", "epoch-ms"],
        description: "Milliseconds since 1970-01-01T00:00:00Z",
    },
    PartSpec {
        part: Part::EpochMicros,
        name: "epoch-micros",
        aliases: &["epoch-microseconds", "epoch-us"],
        description: "Microseconds since 1970-01-01T00:00:00Z",
    },
    PartSpec {
        part: Part::EpochNanos,
        name: "epoch-nanos",
        aliases: &["epoch-nanoseconds", "epoch-ns"],
        description: "Nanoseconds since 1970-01-01T00:00:00Z (only for years 1677 to 2262)",
    },
];

/// The unit names alone, offered as completions.
///
/// This is computed from `PARTS` at compile time. `for` loops are not allowed
/// in a `const` initializer yet, so it walks the table with `while`.
const PART_NAMES: [&str; PARTS.len()] = {
    let mut names = [""; PARTS.len()];
    let mut index = 0;
    while index < PARTS.len() {
        names[index] = PARTS[index].name;
        index += 1;
    }
    names
};

/// Spellings that SQL's `DATEPART` and dt's other commands read differently,
/// with what to type instead. They are rejected because either reading gives a
/// plausible number.
const AMBIGUOUS: &[(&str, &str)] = &[
    ("m", "`mo` for the month or `min` for the minute"),
    ("w", "`wk` for the week or `wd` for the weekday"),
];

impl Part {
    /// Parses a unit name or alias, ignoring case.
    fn parse(name: &str, span: Span) -> Result<Self, LabeledError> {
        let name_lower = name.to_lowercase();
        let name_lower = name_lower.as_str();
        if let Some((_, instead)) = AMBIGUOUS.iter().find(|(alias, _)| *alias == name_lower) {
            return Err(LabeledError::new(format!("Ambiguous unit '{name}'"))
                .with_label("ambiguous unit", span)
                .with_help(format!("Use {instead}")));
        }
        PARTS
            .iter()
            .find(|spec| spec.name == name_lower || spec.aliases.contains(&name_lower))
            .map(|spec| spec.part)
            .ok_or_else(|| {
                LabeledError::new(format!("Invalid unit '{name}'"))
                    .with_label("invalid unit", span)
                    .with_help("Run `dt part --list` to see every unit and its aliases")
            })
    }

    /// Reads this unit from `datetime`, in the datetime's own time zone.
    ///
    /// # Errors
    ///
    /// Returns an error only for `epoch-nanos` outside the years 1677 to 2262,
    /// which a 64-bit Nushell `int` cannot hold.
    fn extract(self, datetime: &ZonedDateTime) -> anyhow::Result<i64> {
        // `.into()` widens the smaller integer types Jiff returns (`i8`, `i16`,
        // `i32`) to `i64` without any risk of overflow.
        Ok(match self {
            Self::Year => datetime.year().into(),
            Self::IsoYear => datetime.iso_week_date().year().into(),
            Self::Quarter => ((datetime.month() - 1) / 3 + 1).into(),
            Self::Month => datetime.month().into(),
            Self::Week => datetime.iso_week_date().week().into(),
            Self::WeekSunday => week_of_year(
                datetime.day_of_year(),
                datetime.weekday().to_sunday_zero_offset(),
            ),
            Self::WeekMonday => week_of_year(
                datetime.day_of_year(),
                datetime.weekday().to_monday_zero_offset(),
            ),
            Self::Day => datetime.day().into(),
            Self::DayOfYear => datetime.day_of_year().into(),
            Self::Weekday => datetime.weekday().to_sunday_zero_offset().into(),
            Self::IsoWeekday => datetime.weekday().to_monday_one_offset().into(),
            Self::DaysInMonth => datetime.days_in_month().into(),
            Self::DaysInYear => datetime.days_in_year().into(),
            Self::Hour => datetime.hour().into(),
            Self::Minute => datetime.minute().into(),
            Self::Second => datetime.second().into(),
            Self::Millisecond => datetime.millisecond().into(),
            Self::Microsecond => datetime.microsecond().into(),
            Self::Nanosecond => datetime.nanosecond().into(),
            Self::SubsecNanosecond => datetime.subsec_nanosecond().into(),
            Self::Offset => datetime.offset().seconds().into(),
            Self::Epoch => datetime.timestamp().as_second(),
            Self::EpochMillis => datetime.timestamp().as_millisecond(),
            Self::EpochMicros => datetime.timestamp().as_microsecond(),
            Self::EpochNanos => i64::try_from(datetime.timestamp().as_nanosecond())
                .context("nanoseconds since the Unix epoch only fit in an int for 1677 to 2262")?,
        })
    }
}

/// Numbers the week of the year containing `day_of_year` (1-based), where
/// week 1 starts on the year's first occurrence of the week's first day and
/// earlier days fall in week 0. `days_into_week` is 0 on the week's first day.
fn week_of_year(day_of_year: i16, days_into_week: i8) -> i64 {
    ((day_of_year + 6 - i16::from(days_into_week)) / 7).into()
}

/// Builds the `--list` table: one row per unit with its aliases, its value for
/// `now` and its description.
///
/// A unit that cannot be read from `now` (only `epoch-nanos`, outside 1677 to
/// 2262) shows `null` rather than failing the whole table.
fn unit_table(now: &ZonedDateTime, span: Span) -> Value {
    let rows = PARTS
        .iter()
        .map(|spec| {
            let now_value = spec
                .part
                .extract(now)
                .map_or_else(|_| Value::nothing(span), |value| Value::int(value, span));
            Value::record(
                record! {
                    "unit" => Value::string(spec.name, span),
                    "aliases" => Value::string(spec.aliases.join(", "), span),
                    "now" => now_value,
                    "description" => Value::string(spec.description, span),
                },
                span,
            )
        })
        .collect();
    Value::list(rows, span)
}

/// Extract a calendar or time unit from datetimes as an integer.
///
/// Gives the year, quarter, ISO week, day of year, weekday, UTC offset, Unix
/// time and more, each read in the datetime's own time zone.
pub struct DtPart;

impl PluginCommand for DtPart {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt part"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .param(
                flags::completed_positional(
                    "unit",
                    SyntaxShape::String,
                    "Unit to extract, e.g. `quarter`, `day-of-year` or `epoch`; `--list` shows \
                     every unit and its aliases",
                    &PART_NAMES,
                )
                .optional(),
            )
            .param(
                flags::completed_positional(
                    "datetimes",
                    SyntaxShape::Any,
                    "Datetimes to extract the unit from; read from the pipeline when omitted",
                    datetime::KEYWORDS,
                )
                .rest(),
            )
            .switch(
                "list",
                "List every unit with its aliases and its value now, instead of extracting one",
                Some('l'),
            )
            .param(input::columns_flag())
            .input_output_types(input::map_types(&[Type::Date], Type::Int))
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Extract a calendar or time unit from datetimes as an integer"
    }

    fn extra_description(&self) -> &str {
        "Units are read in each datetime's own time zone. Nushell dates keep only a UTC \
         offset, so convert with `dt in` first to read them in another zone. \
         `millisecond`, `microsecond` and `nanosecond` are the 0 to 999 digit groups, as in \
         `into record`; `subsec-nanosecond` is the whole fraction. `m` and `w` are rejected \
         as ambiguous: SQL reads them as month and weekday, dt's other commands as minute \
         and week."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec![
            "date",
            "time",
            "part",
            "extract",
            "datepart",
            "component",
            "quarter",
            "week",
            "weekday",
            "epoch",
        ]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "dt part quarter '2025-08-14T10:15:00-04:00[America/New_York]'",
                description: "Get the quarter of a datetime",
                result: Some(Value::test_int(3)),
            },
            Example {
                example: "dt part day-of-year '2024-12-31T00:00:00-05:00[America/New_York]'",
                description: "Get the day of the year in a leap year",
                result: Some(Value::test_int(366)),
            },
            Example {
                example: "dt part week '2027-01-01T12:00:00-05:00[America/New_York]' \
                          '2027-01-04T12:00:00-05:00[America/New_York]'",
                description: "Get ISO weeks: January 1, 2027 is still in week 53 of 2026",
                result: Some(Value::test_list(vec![
                    Value::test_int(53),
                    Value::test_int(1),
                ])),
            },
            Example {
                example: "['2025-03-15T10:23:00-04:00[America/New_York]' \
                          '2025-03-16T10:23:00-04:00[America/New_York]'] | dt part weekday",
                description: "Get the weekday of each piped datetime, counting from Sunday = 0",
                result: Some(Value::test_list(vec![
                    Value::test_int(6),
                    Value::test_int(0),
                ])),
            },
            Example {
                example: "dt part offset '2025-03-15T10:23:00+05:30[Asia/Kolkata]'",
                description: "Get the UTC offset in seconds",
                result: Some(Value::test_int(19_800)),
            },
            Example {
                example: "dt part epoch '2025-03-15T14:23:00Z'",
                description: "Get Unix time in seconds",
                result: Some(Value::test_int(1_742_048_580)),
            },
            Example {
                example: "[[event at]; [deploy '2025-03-14T10:23:00-04:00']] | dt part \
                          hour --columns [at]",
                description: "Replace a datetime column with its hour",
                result: Some(Value::test_list(vec![Value::test_record(record! {
                    "event" => Value::test_string("deploy"),
                    "at" => Value::test_int(10),
                })])),
            },
            Example {
                example: "dt part --list",
                description: "List every unit with its aliases and its value now",
                result: None,
            },
        ]
    }

    fn run(
        &self,
        _plugin: &crate::DtPlugin,
        engine: &EngineInterface,
        call: &EvaluatedCall,
        input: PipelineData,
    ) -> Result<PipelineData, LabeledError> {
        let head = call.head;
        let context = Context::from_engine(engine, head)?;
        if call.has_flag("list")? {
            return Ok(PipelineData::value(unit_table(context.now(), head), None));
        }
        let Some(unit_arg) = call.opt::<Spanned<String>>(0)? else {
            return Err(LabeledError::new("Missing unit to extract")
                .with_label("needs a unit such as `quarter` or `day-of-year`", head)
                .with_help("Run `dt part --list` to see every unit"));
        };
        let part = Part::parse(&unit_arg.item, unit_arg.span)?;
        input::datetimes(call, input, 1, &context)?
            .try_map(move |datetime| {
                part.extract(&datetime).map_err(|e| {
                    LabeledError::new(format!("Failed to extract {}: {e:#}", unit_arg.item))
                        .with_label("extraction failed", head)
                })
            })
            .into_pipeline(head, engine.signals(), move |value| Value::int(value, head))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn zoned(text: &str) -> ZonedDateTime {
        text.parse().expect("valid datetime")
    }

    fn parse(name: &str) -> Option<Part> {
        Part::parse(name, Span::test_data()).ok()
    }

    #[test]
    fn every_spelling_names_one_unit() {
        let mut seen = HashSet::new();
        for spec in PARTS {
            for spelling in std::iter::once(&spec.name).chain(spec.aliases) {
                assert!(seen.insert(*spelling), "`{spelling}` names two units");
                assert_eq!(parse(spelling), Some(spec.part), "`{spelling}`");
            }
        }
        for (ambiguous, _) in AMBIGUOUS {
            assert!(!seen.contains(ambiguous), "`{ambiguous}` is also an alias");
        }
    }

    #[test]
    fn units_parse_case_insensitively_and_reject_ambiguous_spellings() {
        assert_eq!(parse("QQ"), Some(Part::Quarter));
        assert_eq!(parse("ISODOW"), Some(Part::IsoWeekday));
        assert_eq!(parse("µs"), Some(Part::Microsecond));
        assert_eq!(parse("m"), None);
        assert_eq!(parse("W"), None);
        assert_eq!(parse("fortnight"), None);
    }

    #[test]
    fn completions_list_every_unit_name() {
        let names: Vec<&str> = PARTS.iter().map(|spec| spec.name).collect();
        assert_eq!(PART_NAMES.as_slice(), names.as_slice());
    }

    /// Units with a strftime directive must agree with Jiff's own formatting on
    /// every day around several year boundaries, at a time with sub-second digits.
    #[test]
    fn units_match_strftime_around_year_boundaries() {
        let directives = [
            (Part::Year, "%Y"),
            (Part::IsoYear, "%G"),
            (Part::Quarter, "%q"),
            (Part::Month, "%m"),
            (Part::Week, "%V"),
            (Part::WeekSunday, "%U"),
            (Part::WeekMonday, "%W"),
            (Part::Day, "%d"),
            (Part::DayOfYear, "%j"),
            (Part::Weekday, "%w"),
            (Part::IsoWeekday, "%u"),
            (Part::Hour, "%H"),
            (Part::Minute, "%M"),
            (Part::Second, "%S"),
            (Part::Epoch, "%s"),
        ];
        for start in [
            "2020-12-20T13:45:30.123456789-05:00[America/New_York]",
            "2024-12-20T13:45:30.123456789-05:00[America/New_York]",
            "2026-12-20T13:45:30.123456789-06:00[America/Chicago]",
            "2027-12-20T13:45:30.123456789+05:30[Asia/Kolkata]",
        ] {
            let mut datetime = zoned(start);
            for _ in 0..21 {
                for (part, directive) in directives {
                    let expected: i64 = datetime
                        .strftime(directive)
                        .to_string()
                        .parse()
                        .expect("integer directive");
                    let actual = part.extract(&datetime).expect("in range");
                    assert_eq!(actual, expected, "{part:?} ({directive}) of {datetime}");
                }
                datetime = datetime.tomorrow().expect("in range");
            }
        }
    }

    #[test]
    fn units_without_a_directive_have_known_values() {
        let datetime = zoned("2024-02-10T08:05:09.123456789+05:30[Asia/Kolkata]");
        let value = |part: Part| part.extract(&datetime).expect("in range");
        assert_eq!(value(Part::DaysInMonth), 29);
        assert_eq!(value(Part::DaysInYear), 366);
        assert_eq!(value(Part::Millisecond), 123);
        assert_eq!(value(Part::Microsecond), 456);
        assert_eq!(value(Part::Nanosecond), 789);
        assert_eq!(value(Part::SubsecNanosecond), 123_456_789);
        assert_eq!(value(Part::Offset), 19_800);
        // 2024-02-10T02:35:09.123456789Z
        assert_eq!(value(Part::EpochMillis), 1_707_532_509_123);
        assert_eq!(value(Part::EpochMicros), 1_707_532_509_123_456);
        assert_eq!(value(Part::EpochNanos), 1_707_532_509_123_456_789);
        let negative = zoned("1969-12-31T23:59:59+00:00[UTC]");
        assert_eq!(Part::Offset.extract(&negative).expect("in range"), 0);
        assert_eq!(Part::Epoch.extract(&negative).expect("in range"), -1);
    }

    #[test]
    fn unit_table_shows_each_unit_for_now() {
        let now = zoned("2300-02-10T08:05:09-05:00[America/New_York]");
        let Value::List { vals: rows, .. } = unit_table(&now, Span::test_data()) else {
            panic!("--list gives a list");
        };
        assert_eq!(rows.len(), PARTS.len());
        let now_of = |unit: &str| {
            rows.iter()
                .find(|row| row.get_data_by_key("unit") == Some(Value::test_string(unit)))
                .and_then(|row| row.get_data_by_key("now"))
                .expect("row for unit")
        };
        assert_eq!(now_of("quarter"), Value::test_int(1));
        assert_eq!(now_of("days-in-month"), Value::test_int(28));
        assert_eq!(now_of("offset"), Value::test_int(-18_000));
        // Out of range for 64-bit nanoseconds, so this one cell is null.
        assert_eq!(now_of("epoch-nanos"), Value::test_nothing());
    }

    #[test]
    fn epoch_nanos_fails_outside_the_int_range() {
        let far_future = zoned("2300-01-01T00:00:00Z[UTC]");
        assert!(Part::EpochNanos.extract(&far_future).is_err());
        assert!(Part::EpochMicros.extract(&far_future).is_ok());
    }
}
