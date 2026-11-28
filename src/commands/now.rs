//! `dt now` and `dt utcnow`: the current datetime, in the system time zone or UTC.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use nu_plugin::{EngineInterface, EvaluatedCall, SimplePluginCommand};
use nu_protocol::{Category, Example, LabeledError, Signature, Type, Value};

use crate::context::Context;
use crate::datetime;

/// Return the current datetime in the system time zone (`$env.TZ` when set).
pub struct DtNow;

impl SimplePluginCommand for DtNow {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt now"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .input_output_types(vec![(Type::Nothing, Type::Date)])
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Return the current datetime in the system time zone"
    }

    fn extra_description(&self) -> &str {
        "The time zone is `$env.TZ` when it is set, otherwise the operating system's. Like \
         every Nushell date, the result keeps only the UTC offset; use `dt format -z` for text \
         that names the zone."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["date", "time", "current", "today", "local"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "dt now",
                description: "Get the current datetime",
                result: None,
            },
            Example {
                example: "with-env {TZ: Asia/Tokyo} { dt now }",
                description: "Get the current datetime in another time zone",
                result: None,
            },
            Example {
                example: "dt now | dt part quarter",
                description: "Get the current quarter",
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
        let context = Context::from_engine(engine, call.head)?;
        Ok(datetime::to_value(context.now(), call.head))
    }
}

/// Return the current datetime in UTC.
pub struct DtUtcNow;

impl SimplePluginCommand for DtUtcNow {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt utcnow"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .input_output_types(vec![(Type::Nothing, Type::Date)])
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Return the current datetime in UTC"
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["date", "time", "current", "utc", "gmt", "zulu"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "dt utcnow",
                description: "Get the current datetime in UTC",
                result: None,
            },
            Example {
                example: "dt utcnow | dt format -f rfc3339",
                description: "Get the current UTC time as RFC 3339 text",
                result: None,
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
        let now = Timestamp::now().to_zoned_datetime(TimeZone::UTC);
        Ok(datetime::to_value(&now, call.head))
    }
}
