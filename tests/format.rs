use nu_plugin::PluginCommand;
use nu_plugin_dt::commands::DtFormat;

#[test]
fn test_time_fmt_command_exists() {
    let cmd = DtFormat;
    assert_eq!(cmd.name(), "dt format");
    assert_eq!(cmd.description(), "Print datetimes in a particular format");
}

#[test]
fn test_time_fmt_examples() {
    let cmd = DtFormat;
    let examples = cmd.examples();
    assert!(!examples.is_empty());
    assert!(examples.len() >= 2); // Should have examples for different formats
}

#[test]
fn test_time_fmt_signature() {
    let cmd = DtFormat;
    let sig = cmd.signature();
    assert_eq!(sig.name, "dt format");

    // Like bttf, the format is the `-f/--format` flag, not a positional.
    assert!(sig.required_positional.is_empty());
    let format = sig.get_long_flag("format").expect("--format flag");
    assert_eq!(format.short, Some('f'));
    assert!(format.completion.is_some());

    // Should have rest parameter for datetimes
    let rest = sig.rest_positional.as_ref().expect("rest datetimes");
    assert_eq!(rest.name, "datetimes");
}
