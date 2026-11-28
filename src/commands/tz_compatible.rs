//! `dt tz-compatible`: list time zones compatible with a datetime, ported
//! from bttf's `cmd/tz/compatible.rs` (MIT OR Unlicense).

use jiff::tz::TimeZone;
use nu_plugin::{EngineInterface, EvaluatedCall, SimplePluginCommand};
use nu_protocol::{Category, Example, LabeledError, Signature, Span, SyntaxShape, Type, Value};

use crate::{datetime, timezone};

/// List all compatible time zones for the given datetime.
///
/// For a given instant and every available time zone, if the instant converted
/// to that time zone has the same offset as the datetime given, then that time
/// zone is compatible with it.
///
/// If the datetime already names an IANA time zone (an RFC 9557 annotation),
/// only that time zone is returned. If its offset is explicitly unknown (`Z` or
/// `-00:00`), the special `Etc/Unknown` identifier is returned. The list is in
/// lexicographic order.
pub struct DtTzCompatible;

impl SimplePluginCommand for DtTzCompatible {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt tz-compatible"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .required(
                "datetime",
                SyntaxShape::Any,
                "A datetime that names an exact instant, e.g. `2025-03-09T17:00+10:30` (parsed strictly, as in bttf: RFC 9557, RFC 3339 or RFC 2822)",
            )
            .input_output_types(vec![(Type::Nothing, Type::List(Box::new(Type::String)))]).category(Category::Date)
    }

    fn description(&self) -> &str {
        "List the time zones compatible with a datetime's offset"
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["timezone", "tz", "offset", "compatible", "iana", "guess"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        let names = |names: &[&str]| {
            Value::test_list(
                names
                    .iter()
                    .map(|name| Value::string(*name, Span::unknown()))
                    .collect(),
            )
        };
        vec![
            Example {
                example: "dt tz-compatible '2025-03-09T17:00+10:30'",
                description: "Print the time zones compatible with a particular instant",
                result: Some(names(&[
                    "Australia/Adelaide",
                    "Australia/Broken_Hill",
                    "Australia/South",
                    "Australia/Yancowinna",
                ])),
            },
            Example {
                example: "dt tz-compatible '2025-03-09T12:15-04[America/New_York]'",
                description: "A datetime that names its time zone is only compatible with that zone",
                result: Some(names(&["America/New_York"])),
            },
            Example {
                example: "dt tz-compatible '2025-03-09T16:15:00Z'",
                description: "A Zulu offset means the local offset is unknown",
                result: Some(names(&["Etc/Unknown"])),
            },
            Example {
                example: "dt tz-compatible '2025-07-01T12:00:00+05:45'",
                description: "Find the zones that use an unusual offset",
                result: Some(names(&["Asia/Kathmandu", "Asia/Katmandu"])),
            },
        ]
    }

    fn run(
        &self,
        _plugin: &crate::DtPlugin,
        _engine: &EngineInterface,
        call: &EvaluatedCall,
        _input: &Value,
    ) -> Result<Value, LabeledError> {
        let value: Value = call.req(0)?;
        // bttf parses this argument strictly, so it must name an exact instant.
        let datetime = datetime::from_value_strict(&value)?;
        let time_zone = datetime.time_zone();
        let head = call.head;
        let names = |names: Vec<Value>| Ok(Value::list(names, head));
        if time_zone.is_unknown() {
            return names(vec![Value::string("Etc/Unknown", head)]);
        }
        // `UTC` also reports an IANA name, but like any fixed offset it lists
        // every zone sharing the offset. `if let ... && ...` is a "let chain".
        if let Some(name) = time_zone.iana_name()
            && time_zone.to_fixed_offset().is_err()
        {
            return names(vec![Value::string(name, head)]);
        }
        let mut compatible = Vec::new();
        for name in timezone::available() {
            let candidate = TimeZone::get(name).map_err(|e| {
                LabeledError::new(format!("Failed to load time zone '{name}': {e}"))
                    .with_label("time zone lookup failed", head)
            })?;
            if candidate.to_offset(datetime.timestamp()) == datetime.offset() {
                compatible.push(Value::string(name, head));
            }
        }
        names(compatible)
    }
}
