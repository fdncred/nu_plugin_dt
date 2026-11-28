use nu_plugin::PluginCommand;
use nu_plugin_dt::commands::DtRound;

#[test]
fn test_time_round_command_exists() {
    let cmd = DtRound;
    assert_eq!(cmd.name(), "dt round");
    assert_eq!(
        cmd.description(),
        "Round datetimes to a calendar or time unit"
    );
}

#[test]
fn test_time_round_examples() {
    let cmd = DtRound;
    let examples = cmd.examples();
    assert!(!examples.is_empty());
    assert!(examples.len() >= 3); // Should have examples for second, minute, hour
}

#[test]
fn test_time_round_signature() {
    let cmd = DtRound;
    let sig = cmd.signature();
    assert_eq!(sig.name, "dt round");

    // Like bttf, the unit and rounding options are flags and the datetimes are a
    // rest positional, so several datetimes can be rounded at once.
    assert!(sig.required_positional.is_empty());
    for (long, short) in [("smallest", 's'), ("mode", 'm'), ("increment", 'i')] {
        let flag = sig.get_long_flag(long).expect("rounding flag");
        assert_eq!(flag.short, Some(short));
    }
    let rest = sig.rest_positional.as_ref().expect("rest datetimes");
    assert_eq!(rest.name, "datetimes");
}
