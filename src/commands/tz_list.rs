//! `dt tz-list`: list the available time zones, ported from bttf's
//! `cmd/tz/list.rs` (MIT OR Unlicense).

use nu_plugin::{EngineInterface, EvaluatedCall, SimplePluginCommand};
use nu_protocol::{Category, Example, LabeledError, Signature, Type, Value};

use jiff::tz::TimeZone;

use crate::context::Context;
use crate::timezone;

/// List all available time zones as IANA time zone identifiers.
///
/// On Unix, this list usually comes from the time zones in `/usr/share/zoneinfo`
/// (`$env.TZDIR` at plugin start overrides the location). Elsewhere, or without
/// a system database, it comes from the time zones bundled with the plugin. The
/// `posix/` and `right/` copies some systems carry are omitted. The list is in
/// lexicographic order.
pub struct DtTzList;

impl SimplePluginCommand for DtTzList {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt tz-list"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .switch(
                "detailed",
                "Show each time zone's current offset, abbreviation and daylight saving time status",
                Some('d'),
            )
            .input_output_types(vec![(Type::Nothing, Type::List(Box::new(Type::Any)))])
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "List all available time zones as IANA time zone identifiers"
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["timezone", "tz", "list", "iana", "zones", "available"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "dt tz-list",
                description: "List every available time zone",
                result: None,
            },
            Example {
                example: "'America/New_York' in (dt tz-list)",
                description: "Check whether a time zone is available",
                result: Some(Value::test_bool(true)),
            },
            Example {
                example: "'Mars/Olympus_Mons' in (dt tz-list)",
                description: "Unknown names are not in the list",
                result: Some(Value::test_bool(false)),
            },
            Example {
                example: "dt tz-list | where $it starts-with 'Australia/'",
                description: "List the time zones in Australia",
                result: None,
            },
            Example {
                example: "dt tz-list --detailed | where dst",
                description: "List the time zones currently observing daylight saving time",
                result: None,
            },
        ]
    }

    fn run(
        &self,
        _plugin: &crate::DtPlugin,
        engine: &EngineInterface,
        call: &EvaluatedCall,
        _input: &Value,
    ) -> Result<Value, LabeledError> {
        let head = call.head;
        if !call.has_flag("detailed")? {
            let names = timezone::available()
                .iter()
                .map(|name| Value::string(name, head))
                .collect();
            return Ok(Value::list(names, head));
        }
        let now = Context::from_engine(engine, head)?.now().timestamp();
        let rows = timezone::available()
            .iter()
            .map(|name| {
                let time_zone = TimeZone::get(name).map_err(|e| {
                    LabeledError::new(format!("Failed to load time zone '{name}': {e}"))
                        .with_label("time zone lookup failed", head)
                })?;
                let info = time_zone.to_offset_info(now);
                Ok(Value::record(
                    nu_protocol::record! {
                        "name" => Value::string(name, head),
                        "offset" => Value::string(timezone::offset_text(info.offset()), head),
                        "abbreviation" => Value::string(info.abbreviation(), head),
                        "dst" => Value::bool(info.dst().is_dst(), head),
                    },
                    head,
                ))
            })
            .collect::<Result<Vec<_>, LabeledError>>()?;
        Ok(Value::list(rows, head))
    }
}
