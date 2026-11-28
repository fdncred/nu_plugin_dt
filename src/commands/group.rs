//! `dt duration`, `dt tz` and `dt tag`: list a group's commands.
//!
//! bttf groups its commands as `bttf span fmt`, `bttf tz list` and so on. dt
//! keeps one space per name (`dt duration-format`, `dt tz-list`), so these group
//! commands list the members of each group, much like Nushell's own `str` or
//! `math` commands. The datetime commands (`dt format`, `dt round`, ...) have no
//! shared prefix and no group; `help dt` lists every command.

use nu_plugin::{EngineInterface, EvaluatedCall, Plugin, SimplePluginCommand};
use nu_protocol::{Category, Example, LabeledError, Signature, Type, Value, record};

/// A command that lists the dt commands in one group.
pub struct DtGroup {
    /// The group command's name, e.g. `dt tz`.
    name: &'static str,
    /// The prefix shared by the group's commands, e.g. `dt tz-`.
    prefix: &'static str,
    /// Other commands that belong to the group without sharing its prefix.
    extra_members: &'static [&'static str],
    description: &'static str,
    /// An example that checks a member is listed, e.g. `'dt tz-list' in (dt tz).name`.
    member_example: &'static str,
    /// An example that filters the listing.
    filter_example: &'static str,
}

impl DtGroup {
    /// `dt duration`: the commands that measure, round and format durations.
    pub const DURATION: DtGroup = DtGroup {
        name: "dt duration",
        prefix: "dt duration-",
        extra_members: &["dt diff", "dt since", "dt until"],
        description: "List the dt commands for durations",
        member_example: "'dt since' in (dt duration).name",
        filter_example: "dt duration | where name =~ round",
    };

    /// `dt tz`: the time zone commands.
    pub const TZ: DtGroup = DtGroup {
        name: "dt tz",
        prefix: "dt tz-",
        extra_members: &[],
        description: "List the dt commands for time zones (bttf's `tz` commands)",
        member_example: "'dt tz-list' in (dt tz).name",
        filter_example: "dt tz | where name =~ next",
    };

    /// `dt tag`: the tagging commands, plus `dt untag`.
    pub const TAG: DtGroup = DtGroup {
        name: "dt tag",
        prefix: "dt tag-",
        extra_members: &["dt untag"],
        description: "List the dt commands for tagged data (bttf's `tag` commands and `untag`)",
        member_example: "'dt untag' in (dt tag).name",
        filter_example: "dt tag | where name =~ files",
    };

    /// Whether `command` belongs to this group.
    fn includes(&self, command: &str) -> bool {
        command.starts_with(self.prefix) || self.extra_members.contains(&command)
    }
}

impl SimplePluginCommand for DtGroup {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        self.name
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name)
            .input_output_types(vec![(Type::Nothing, Type::table())])
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        self.description
    }

    fn extra_description(&self) -> &str {
        "Gives a table of the group's commands with their descriptions. Use `help <command>` \
         for a command's flags and examples, or `help dt` for every dt command."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["help", "commands", "list", "group", "subcommands"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: self.name,
                description: "List the commands in this group",
                result: None,
            },
            Example {
                example: self.member_example,
                description: "Check that a command belongs to this group",
                result: Some(Value::test_bool(true)),
            },
            Example {
                example: self.filter_example,
                description: "Find a command in this group",
                result: None,
            },
        ]
    }

    fn run(
        &self,
        plugin: &crate::DtPlugin,
        _engine: &EngineInterface,
        call: &EvaluatedCall,
        _input: &Value,
    ) -> Result<Value, LabeledError> {
        let head = call.head;
        let mut members: Vec<(String, String)> = plugin
            .commands()
            .iter()
            .filter(|command| self.includes(command.name()))
            .map(|command| {
                (
                    command.name().to_string(),
                    command.description().to_string(),
                )
            })
            .collect();
        members.sort();
        let rows = members
            .into_iter()
            .map(|(name, description)| {
                Value::record(
                    record! {
                        "name" => Value::string(name, head),
                        "description" => Value::string(description, head),
                    },
                    head,
                )
            })
            .collect();
        Ok(Value::list(rows, head))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_include_their_prefix_and_extra_members() {
        assert!(DtGroup::DURATION.includes("dt duration-round"));
        assert!(DtGroup::DURATION.includes("dt since"));
        assert!(!DtGroup::DURATION.includes("dt duration"));
        assert!(!DtGroup::DURATION.includes("dt round"));
        assert!(!DtGroup::TZ.includes("dt tz"));
        assert!(DtGroup::TAG.includes("dt tag-lines"));
        assert!(DtGroup::TAG.includes("dt untag"));
        assert!(!DtGroup::DURATION.includes("dt untag"));
    }
}
