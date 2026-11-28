//! Base dt command that lists all available subcommands.
//!
//! This module provides the main `dt` command that serves as an entry point
//! and displays all available subcommands when called without arguments.

use nu_plugin::{EngineInterface, EvaluatedCall, SimplePluginCommand};
use nu_protocol::{Category, LabeledError, Signature, Type, Value};

/// Return information about the dt set of commands.
///
/// When called without arguments, this command displays all available subcommands.
/// dt provides commands for:
/// - Datetimes (add, compare, format, parse, round, etc.)
/// - Durations (diff, since, until, duration-balance, duration-format, etc.)
/// - Time zones (tz-list, tz-next, tz-seq, etc.)
/// - Tagging (tag-files, tag-lines, untag, etc.)
pub struct Dt;

impl SimplePluginCommand for Dt {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .input_output_types(vec![(Type::Nothing, Type::String)])
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Return information about the dt set of datetime commands"
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["date", "time", "datetime", "dt", "commands"]
    }

    fn run(
        &self,
        _plugin: &crate::DtPlugin,
        engine: &EngineInterface,
        call: &EvaluatedCall,
        _input: &Value,
    ) -> Result<Value, LabeledError> {
        Ok(Value::string(engine.get_help()?, call.head))
    }
}
