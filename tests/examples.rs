//! Runs every command's `examples()` through the Nushell plugin test harness so
//! that the documented results stay in sync with the implementation.

use nu_plugin::Plugin;
use nu_plugin_dt::DtPlugin;
use nu_plugin_test_support::PluginTest;
use nu_protocol::Value;

/// The system time zone the examples are written for, like bttf's documentation.
const EXAMPLE_TIME_ZONE: &str = "America/New_York";

#[test]
fn all_command_examples_produce_documented_results() {
    let mut plugin_test = PluginTest::new("dt", DtPlugin.into()).expect("plugin should register");
    // Commands read the system time zone from `$env.TZ`, so pinning it here keeps
    // examples that use civil datetimes deterministic on any machine.
    plugin_test
        .engine_state_mut()
        .add_env_var("TZ".to_string(), Value::test_string(EXAMPLE_TIME_ZONE));

    let mut failures = Vec::new();
    for command in DtPlugin.commands() {
        let examples = command.examples();
        // The bare `dt` command only prints help, so it needs no examples.
        if command.name() != "dt" && examples.len() < 2 {
            failures.push(format!("{}: has fewer than 2 examples", command.name()));
        }
        if let Err(error) = plugin_test.test_examples(&examples) {
            failures.push(format!("{}: {error:?}", command.name()));
        }
    }
    assert!(
        failures.is_empty(),
        "example failures:\n{}",
        failures.join("\n")
    );
}
