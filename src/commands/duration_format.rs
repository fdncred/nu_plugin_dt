//! `dt duration-format`: format spans in Jiff's friendly format, ported from bttf's
//! `cmd/span/fmt.rs` (MIT OR Unlicense).

use anyhow::Context as _;
use jiff::Unit;
use jiff::fmt::friendly::{Designator, Direction, FractionalUnit, Spacing, SpanPrinter};
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, Spanned, SyntaxShape, Type,
    Value,
};

use crate::{flags, input};

/// Values accepted by `-d/--designator`.
const DESIGNATORS: &[&str] = &["compact", "short", "verbose"];
/// Values accepted by `-s/--spacing`.
const SPACINGS: &[&str] = &["units", "none", "units-and-designators"];
/// Values accepted by `--sign`.
const SIGNS: &[&str] = &["auto", "prefix", "force-prefix", "suffix"];
/// Canonical values for `-f/--fractional` (bttf's abbreviations are accepted too).
const FRACTIONAL_UNITS: &[&str] = &[
    "auto",
    "hour",
    "minute",
    "second",
    "millisecond",
    "microsecond",
];
/// Values for `--precision`; anything above 9 behaves like 9.
const PRECISIONS: &[&str] = &["auto", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// Format spans in the friendly format, with control over unit designators,
/// spacing, signs, fractional units, `HH:MM:SS`, padding and precision.
///
/// Every output can be parsed back wherever dt expects a span.
pub struct DtDurationFormat;

impl PluginCommand for DtDurationFormat {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt duration-format"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .rest(
                "durations",
                SyntaxShape::Any,
                "Durations to format (e.g. `1h30m`, `P1DT2H`, `5 days ago`, or a Nushell \
                 duration); read from the pipeline when omitted",
            )
            .param(flags::completed_flag(
                "designator",
                Some('d'),
                SyntaxShape::String,
                "Set the verbosity of unit designators: compact (`y`, the default), short \
                 (`yr`/`yrs`) or verbose (`year`/`years`)",
                DESIGNATORS,
            ))
            .param(flags::completed_flag(
                "spacing",
                Some('s'),
                SyntaxShape::String,
                "Set where spaces go: units (between units, the default), none, or \
                 units-and-designators (also between each value and its designator)",
                SPACINGS,
            ))
            .param(flags::completed_flag(
                "sign",
                None,
                SyntaxShape::String,
                "Set how the sign is written: auto (the default; a prefix with --spacing none \
                 or a time-only --hms, otherwise a suffix), prefix (`-` when negative), \
                 force-prefix (always `+` or `-`) or suffix (`ago` when negative)",
                SIGNS,
            ))
            .param(flags::completed_flag(
                "fractional",
                Some('f'),
                SyntaxShape::String,
                "Write the given time unit (hour down to microsecond) with a fraction instead \
                 of smaller units; auto (the default) does so for seconds only with --hms",
                FRACTIONAL_UNITS,
            ))
            .switch(
                "comma",
                "Add commas after unit designators, e.g. `5y, 1d`",
                None,
            )
            .switch(
                "hms",
                "Write time units as HH:MM:SS (after any calendar units), with sub-second \
                 units as fractional seconds",
                None,
            )
            .named(
                "pad",
                SyntaxShape::Int,
                "Pad each unit value with zeroes to this many digits (default: 0, or 2 for \
                 the HH:MM:SS units with --hms)",
                None,
            )
            .param(flags::completed_flag(
                "precision",
                None,
                SyntaxShape::OneOf(vec![SyntaxShape::Int, SyntaxShape::String]),
                "Set the number of fractional digits, from 0 (truncate) to 9 (larger values \
                 clamp to 9); auto (the default) uses as many as needed",
                PRECISIONS,
            ))
            .param(flags::completed_flag(
                "zero-unit",
                None,
                SyntaxShape::String,
                "Set the unit used to write a zero-length duration (default: second); ignored \
                 with --fractional, which uses the fractional unit",
                flags::UNITS,
            ))
            .param(input::columns_flag())
            .input_output_types(input::map_types(&[Type::Duration], Type::String))
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Format a duration as friendly text, e.g. `1h 30m`"
    }

    fn extra_description(&self) -> &str {
        "Every duration this prints is valid in the friendly format, so it can be parsed anywhere \
         dt expects a duration. Use `dt duration-iso8601` for ISO 8601 durations. The format is \
         described at https://docs.rs/jiff/1/jiff/fmt/friendly/index.html \
         Quote durations such as `'2h30m'` or `'-1d'`: Nushell reads a leading `-` as a flag, and \
         reads some bare durations as its own exact durations, which balance to hours (`1wk` is \
         `168h`)."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["friendly", "humanize", "duration", "format", "hms"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let text = |text: &str| Value::string(text, Span::unknown());
        vec![
            Example {
                example: "dt duration-format '75y5mo22d' -s units-and-designators -d verbose --comma",
                description: "Print a verbose duration with nice spacing",
                result: Some(text("75 years, 5 months, 22 days")),
            },
            Example {
                example: "dt duration-format '1y2mo3h' -d short",
                description: "Use short unit designators",
                result: Some(text("1yr 2mos 3hrs")),
            },
            Example {
                example: "dt duration-format '30s123ms456us789ns' -f secs",
                description: "Use fractional seconds instead of sub-second units",
                result: Some(text("30.123456789s")),
            },
            Example {
                example: "dt duration-format '30s123ms456us789ns' -f secs --precision 3",
                description: "Control the precision of fractional units",
                result: Some(text("30.123s")),
            },
            Example {
                example: "dt duration-format '5d2h30m10s' --hms",
                description: "Use an HH:MM:SS format for the time units",
                result: Some(text("5d 02:30:10")),
            },
            Example {
                example: "dt duration-format '1h2m30s' --pad 2",
                description: "Pad unit values with zeroes",
                result: Some(text("01h 02m 30s")),
            },
            Example {
                example: "dt duration-format '-1h2m' --sign prefix",
                description: "Write a negative duration with a `-` prefix instead of `ago` (quote a leading `-`, or Nushell reads it as a flag)",
                result: Some(text("-1h 2m")),
            },
            Example {
                example: "dt duration-format '1h2m' '0s' --sign force-prefix --zero-unit day",
                description: "Always write a sign, and write zero durations in days",
                result: Some(Value::test_list(vec![text("+1h 2m"), text("+0d")])),
            },
            Example {
                example: "[90min 36hr] | dt duration-format -f hour",
                description: "Format piped Nushell durations as fractional hours",
                result: Some(Value::test_list(vec![text("1.5h"), text("36h")])),
            },
            Example {
                example: "{tags: [{value: '1h30m'}], data: 'took 1h30m'} | dt duration-format -d verbose -s units-and-designators",
                description: "Format the durations tagged in data, keeping the data",
                result: Some(Value::test_record(nu_protocol::record! {
                    "tags" => Value::test_list(vec![Value::test_record(nu_protocol::record! {
                        "value" => text("1 hour 30 minutes"),
                    })]),
                    "data" => text("took 1h30m"),
                })),
            },
            Example {
                example: "[[job took]; [build 90min] [test 'PT2H5M']] | dt duration-format -d verbose --columns [took]",
                description: "Format a column of Nushell durations and duration text",
                result: Some(Value::test_list(vec![
                    Value::test_record(
                        nu_protocol::record! { "job" => Value::test_string("build"), "took" => Value::test_string("1hour 30minutes") },
                    ),
                    Value::test_record(
                        nu_protocol::record! { "job" => Value::test_string("test"), "took" => Value::test_string("2hours 5minutes") },
                    ),
                ])),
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
        let printer = printer(call)?;
        input::spans(call, input, 0)?.into_pipeline(head, engine.signals(), move |time_span| {
            Value::string(printer.span_to_string(&time_span), head)
        })
    }
}

/// Builds the friendly span printer described by the flags of `call`, with
/// bttf's defaults for every flag that is not given.
///
/// # Errors
///
/// Returns a `LabeledError` pointing at the first invalid flag value.
fn printer(call: &EvaluatedCall) -> Result<SpanPrinter, LabeledError> {
    let printer = SpanPrinter::new()
        .designator(
            flags::parsed_flag(call, "designator", parse_designator)?
                .unwrap_or(Designator::Compact),
        )
        .spacing(
            flags::parsed_flag(call, "spacing", parse_spacing)?.unwrap_or(Spacing::BetweenUnits),
        )
        .direction(flags::parsed_flag(call, "sign", parse_sign)?.unwrap_or(Direction::Auto))
        // `flatten` turns "flag missing" and "flag set to auto" (both `None`) into one `None`.
        .fractional(flags::parsed_flag(call, "fractional", parse_fractional)?.flatten())
        .comma_after_designator(call.has_flag("comma")?)
        .hours_minutes_seconds(call.has_flag("hms")?)
        .precision(precision_flag(call)?)
        .zero_unit(flags::unit_flag(call, "zero-unit")?.unwrap_or(Unit::Second));
    // Leaving the padding unset keeps Jiff's automatic padding (two digits with `--hms`).
    Ok(match pad_flag(call)? {
        Some(pad) => printer.padding(pad),
        None => printer,
    })
}

/// Parses a `-d/--designator` value.
fn parse_designator(name: &str) -> anyhow::Result<Designator> {
    Ok(match name {
        "verbose" => Designator::Verbose,
        "short" => Designator::Short,
        "compact" => Designator::Compact,
        // Like bttf, Jiff's `humantime` designators are deliberately not offered.
        unknown => anyhow::bail!("unknown designator `{unknown}`"),
    })
}

/// Parses a `-s/--spacing` value.
fn parse_spacing(name: &str) -> anyhow::Result<Spacing> {
    Ok(match name {
        "none" => Spacing::None,
        "units" => Spacing::BetweenUnits,
        "units-and-designators" => Spacing::BetweenUnitsAndDesignators,
        unknown => anyhow::bail!("unknown spacing option `{unknown}`"),
    })
}

/// Parses a `--sign` value.
fn parse_sign(name: &str) -> anyhow::Result<Direction> {
    Ok(match name {
        "auto" => Direction::Auto,
        "prefix" => Direction::Sign,
        "force-prefix" => Direction::ForceSign,
        "suffix" => Direction::Suffix,
        unknown => anyhow::bail!("unknown direction/sign option `{unknown}`"),
    })
}

/// Parses a `-f/--fractional` value; `auto` gives `None`.
fn parse_fractional(name: &str) -> anyhow::Result<Option<FractionalUnit>> {
    Ok(Some(match name {
        "auto" => return Ok(None),
        "hours" | "hour" | "hrs" | "hr" | "h" => FractionalUnit::Hour,
        "minutes" | "minute" | "mins" | "min" | "m" => FractionalUnit::Minute,
        "seconds" | "second" | "secs" | "sec" | "s" => FractionalUnit::Second,
        "milliseconds" | "millisecond" | "millis" | "milli" | "msecs" | "msec" | "ms" => {
            FractionalUnit::Millisecond
        }
        "microseconds" | "microsecond" | "micros" | "micro" | "usecs" | "µsecs" | "usec"
        | "µsec" | "us" | "µs" => FractionalUnit::Microsecond,
        unknown => anyhow::bail!("unknown fractional unit `{unknown}`"),
    }))
}

/// Parses a `--precision` value: `auto` (`None`) or a digit count.
///
/// Integers and numeric strings are both accepted, so the value may come from
/// a literal (`--precision 3`) or a string variable.
fn parse_precision(value: &Value) -> anyhow::Result<Option<u8>> {
    match value {
        Value::String { val, .. } if val == "auto" => Ok(None),
        Value::String { val, .. } => val
            .parse()
            .map(Some)
            .with_context(|| format!("failed to parse precision amount from `{val}`")),
        Value::Int { val, .. } => amount(*val, "precision").map(Some),
        other => anyhow::bail!(
            "expected `auto` or an integer, but got {}",
            other.get_type()
        ),
    }
}

/// Converts a `--pad` or `--precision` integer to the `u8` Jiff takes,
/// rejecting negative and too large values like bttf.
fn amount(value: i64, what: &str) -> anyhow::Result<u8> {
    u8::try_from(value).with_context(|| format!("failed to parse {what} amount from `{value}`"))
}

/// Reads `--precision`.
fn precision_flag(call: &EvaluatedCall) -> Result<Option<u8>, LabeledError> {
    let Some(value) = call.get_flag::<Value>("precision")? else {
        return Ok(None);
    };
    parse_precision(&value).map_err(|e| flag_error("precision", e, value.span()))
}

/// Reads `--pad`.
fn pad_flag(call: &EvaluatedCall) -> Result<Option<u8>, LabeledError> {
    let Some(pad) = call.get_flag::<Spanned<i64>>("pad")? else {
        return Ok(None);
    };
    amount(pad.item, "padding")
        .map(Some)
        .map_err(|e| flag_error("pad", e, pad.span))
}

/// Builds the error for an invalid flag value, worded like `flags::parsed_flag`'s.
fn flag_error(name: &str, error: anyhow::Error, span: Span) -> LabeledError {
    LabeledError::new(format!("Invalid value for --{name}: {error:#}"))
        .with_label(format!("invalid --{name}"), span)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nu_protocol::IntoSpanned;

    /// Formats `text` with the printer built from `named` flags (`None` for switches).
    fn format(named: &[(&str, Option<Value>)], text: &str) -> String {
        let span = Span::test_data();
        let call = named.iter().fold(
            EvaluatedCall::new(span),
            |call, (name, value)| match value {
                // `*name` copies the `&str` out of the `&&str` the iterator yields.
                Some(value) => call.with_named((*name).into_spanned(span), value.clone()),
                None => call.with_flag((*name).into_spanned(span)),
            },
        );
        let printer = printer(&call).expect("valid flags");
        printer.span_to_string(&crate::span::parse(text).expect("valid duration"))
    }

    fn string(text: &str) -> Option<Value> {
        Some(Value::test_string(text))
    }

    #[test]
    fn closed_sets_parse_and_reject_unknown_names() {
        for name in DESIGNATORS {
            assert!(parse_designator(name).is_ok(), "{name}");
        }
        for name in SPACINGS {
            assert!(parse_spacing(name).is_ok(), "{name}");
        }
        for name in SIGNS {
            assert!(parse_sign(name).is_ok(), "{name}");
        }
        for name in FRACTIONAL_UNITS {
            assert!(parse_fractional(name).is_ok(), "{name}");
        }
        assert!(parse_designator("humantime").is_err());
        assert!(parse_spacing("designators").is_err());
        assert!(parse_sign("negative").is_err());
        assert!(parse_fractional("years").is_err());
        assert!(parse_fractional("nanos").is_err());
    }

    #[test]
    fn fractional_units_accept_bttf_spellings() {
        // Jiff's `FractionalUnit` has no `PartialEq`, so `matches!` compares by pattern.
        assert!(matches!(parse_fractional("auto"), Ok(None)));
        assert!(matches!(
            parse_fractional("hrs"),
            Ok(Some(FractionalUnit::Hour))
        ));
        assert!(matches!(
            parse_fractional("secs"),
            Ok(Some(FractionalUnit::Second))
        ));
        assert!(matches!(
            parse_fractional("µsec"),
            Ok(Some(FractionalUnit::Microsecond))
        ));
    }

    #[test]
    fn precision_and_padding_amounts() {
        assert_eq!(
            parse_precision(&Value::test_string("auto")).ok(),
            Some(None)
        );
        assert_eq!(parse_precision(&Value::test_int(3)).ok(), Some(Some(3)));
        assert_eq!(
            parse_precision(&Value::test_string("10")).ok(),
            Some(Some(10))
        );
        assert!(parse_precision(&Value::test_string("wat")).is_err());
        assert!(parse_precision(&Value::test_int(-1)).is_err());
        assert!(parse_precision(&Value::test_bool(true)).is_err());
        assert_eq!(amount(255, "padding").ok(), Some(255));
        let error = amount(300, "padding").expect_err("too large");
        assert_eq!(
            error.to_string(),
            "failed to parse padding amount from `300`"
        );
    }

    #[test]
    fn printer_matches_bttf_output() {
        // Expected strings come from bttf's `tests/span/fmt.rs` snapshots.
        assert_eq!(format(&[], "1us"), "1µs");
        assert_eq!(format(&[("designator", string("short"))], "1us"), "1µsec");
        assert_eq!(
            format(
                &[
                    ("designator", string("verbose")),
                    ("spacing", string("units-and-designators")),
                ],
                "1y 1us"
            ),
            "1 year 1 microsecond"
        );
        assert_eq!(format(&[("spacing", string("none"))], "-1h2m"), "-1h2m");
        assert_eq!(format(&[("hms", None)], "-1y1h2m"), "1y 01:02:00 ago");
        assert_eq!(
            format(&[("sign", string("force-prefix"))], "1h2m"),
            "+1h 2m"
        );
        assert_eq!(
            format(
                &[("spacing", string("none")), ("sign", string("suffix"))],
                "-1h2m"
            ),
            "1h2m ago"
        );
        assert_eq!(
            format(&[("fractional", string("micros"))], "500ns"),
            "0.5µs"
        );
        assert_eq!(
            format(&[("hms", None)], "1h2m30s123ms456µs789ns"),
            "01:02:30.123456789"
        );
        assert_eq!(
            format(
                &[("pad", Some(Value::test_int(0))), ("hms", None)],
                "1h2m30s"
            ),
            "1:2:30"
        );
        assert_eq!(
            format(
                &[
                    ("precision", Some(Value::test_int(10))),
                    ("fractional", string("secs"))
                ],
                "1s 123ms 456us 789ns"
            ),
            "1.123456789s"
        );
        assert_eq!(
            format(
                &[("precision", string("0")), ("fractional", string("secs"))],
                "1s 123ms 456us 789ns"
            ),
            "1s"
        );
        assert_eq!(format(&[("zero-unit", string("year"))], "0ns"), "0y");
        assert_eq!(
            format(
                &[
                    ("fractional", string("hour")),
                    ("zero-unit", string("year"))
                ],
                "0ns"
            ),
            "0h"
        );
        assert_eq!(
            format(
                &[
                    ("comma", None),
                    ("designator", string("verbose")),
                    ("spacing", string("units-and-designators")),
                    ("hms", None),
                ],
                "5d1h2m30s"
            ),
            "5 days, 01:02:30"
        );
    }

    #[test]
    fn invalid_flag_values_are_reported() {
        let span = Span::test_data();
        let call =
            EvaluatedCall::new(span).with_named("pad".into_spanned(span), Value::test_int(300));
        assert!(printer(&call).is_err());
        let call = EvaluatedCall::new(span)
            .with_named("designator".into_spanned(span), Value::test_string("loud"));
        assert!(printer(&call).is_err());
    }
}
