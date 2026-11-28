//! End-to-end tests of the tag commands through the Nushell plugin test
//! harness. Most cases are ported from bttf's `tests/tag` and `tests/untag`
//! (MIT OR Unlicense); `data` has no trailing newline here, unlike bttf's JSON.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use nu_plugin_dt::DtPlugin;
use nu_plugin_test_support::PluginTest;
use nu_protocol::{
    ByteStream, ByteStreamType, LabeledError, PipelineData, ShellError, Signals, Span, Value,
    record,
};

/// A scratch directory of files, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("dt-tag-it-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        Scratch(dir)
    }

    fn create(&self, name: &str, contents: impl AsRef<[u8]>) {
        std::fs::write(self.0.join(name), contents).expect("write scratch file");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A plugin test engine with bttf's test time zone, optionally in `cwd`.
fn engine(cwd: Option<&Path>) -> PluginTest {
    let mut test = PluginTest::new("dt", DtPlugin.into()).expect("plugin registers");
    let state = test.engine_state_mut();
    state.add_env_var("TZ".to_string(), Value::test_string("America/New_York"));
    if let Some(path) = std::env::var_os("PATH") {
        state.add_env_var(
            "PATH".to_string(),
            Value::test_string(path.to_string_lossy()),
        );
    }
    if let Some(cwd) = cwd {
        state.add_env_var("PWD".to_string(), Value::test_string(cwd.to_string_lossy()));
    }
    test
}

fn collect(result: Result<PipelineData, ShellError>) -> Value {
    result
        .expect("command succeeds")
        .into_value(Span::test_data())
        .expect("output collects")
}

fn eval(test: &mut PluginTest, source: &str) -> Value {
    collect(test.eval(source))
}

/// The message of the error a command fails with, directly or inside its output.
fn error(test: &mut PluginTest, source: &str) -> String {
    let output = match test.eval(source) {
        Ok(data) => data.into_value(Span::test_data()),
        Err(error) => Err(error),
    };
    let error = match output {
        Err(error) => error,
        Ok(Value::Error { error, .. }) => *error,
        Ok(Value::List { vals, .. }) => vals
            .into_iter()
            .find_map(|value| match value {
                Value::Error { error, .. } => Some(*error),
                _ => None,
            })
            .expect("an error value in the output"),
        Ok(other) => panic!("expected an error, got {other:?}"),
    };
    LabeledError::from(error).msg
}

fn text(text: &str) -> Value {
    Value::test_string(text)
}

fn list(values: Vec<Value>) -> Value {
    Value::test_list(values)
}

/// A `{tags, data}` record whose tags have byte ranges.
fn ranged(tags: &[(&str, i64, i64)], data: &str) -> Value {
    let tags = tags
        .iter()
        .map(|&(value, start, end)| {
            Value::test_record(record! {
                "value" => text(value),
                "range" => list(vec![Value::test_int(start), Value::test_int(end)]),
            })
        })
        .collect();
    Value::test_record(record! { "tags" => list(tags), "data" => text(data) })
}

/// A `{tags, data}` record whose tags have no ranges.
fn plain(tags: &[&str], data: &str) -> Value {
    let tags = tags
        .iter()
        .map(|value| Value::test_record(record! { "value" => text(value) }))
        .collect();
    Value::test_record(record! { "tags" => list(tags), "data" => text(data) })
}

mod tag_lines {
    use super::*;

    #[test]
    fn line_terminator() {
        let mut test = engine(None);
        let expected = ranged(
            &[("2025-03-15T00-04", 0, 16)],
            "2025-03-15T00-04: yadda yadda yadda",
        );
        assert_eq!(
            eval(
                &mut test,
                "'2025-03-15T00-04: yadda yadda yadda' | dt tag-lines"
            ),
            expected
        );
        assert_eq!(
            eval(
                &mut test,
                "\"2025-03-15T00-04: yadda yadda yadda\\n\" | dt tag-lines"
            ),
            expected
        );
    }

    #[test]
    fn multiple_tags_same_line() {
        let mut test = engine(None);
        let line = "2025-03-15T00-04 yadda 2025-10-08T17:54Z";
        assert_eq!(
            eval(&mut test, &format!("'{line}' | dt tag-lines")),
            ranged(&[("2025-03-15T00-04", 0, 16)], line)
        );
        assert_eq!(
            eval(&mut test, &format!("'{line}' | dt tag-lines --all")),
            ranged(
                &[("2025-03-15T00-04", 0, 16), ("2025-10-08T17:54Z", 23, 40)],
                line
            )
        );
    }

    #[test]
    fn custom_regex() {
        let mut test = engine(None);
        assert_eq!(
            eval(
                &mut test,
                r"'July 2, 1995: I did something.' | dt tag-lines -e '(?<tag>\S+ [0-9]{1,2}, [0-9]{4}):'"
            ),
            ranged(&[("July 2, 1995", 0, 12)], "July 2, 1995: I did something.")
        );
    }

    #[test]
    fn earlier_patterns_win_across_repeated_and_aliased_flags() {
        let mut test = engine(None);
        let short_first = ranged(&[("2025", 2, 6)], "x 2025-03 y");
        let long_first = ranged(&[("2025-03", 2, 9)], "x 2025-03 y");
        assert_eq!(
            eval(
                &mut test,
                "'x 2025-03 y' | dt tag-lines -e '[0-9]{4}' -e '[0-9]{4}-[0-9]{2}'"
            ),
            short_first
        );
        assert_eq!(
            eval(
                &mut test,
                "'x 2025-03 y' | dt tag-lines -e '[0-9]{4}-[0-9]{2}' --regexp '[0-9]{4}'"
            ),
            long_first
        );
        assert_eq!(
            eval(
                &mut test,
                "'x 2025-03 y' | dt tag-lines --regexp '[0-9]{4}' -e '[0-9]{4}-[0-9]{2}'"
            ),
            short_first
        );
        assert_eq!(
            eval(
                &mut test,
                "'x 2025-03 y' | dt tag-lines -e ['[0-9]{4}-[0-9]{2}' '[0-9]{4}']"
            ),
            long_first
        );
    }

    #[test]
    fn byte_streams_are_split_into_lines() {
        let mut test = engine(None);
        let stream = ByteStream::read(
            Cursor::new(b"l1 2025-03-15T00Z\r\nl2\n".to_vec()),
            Span::test_data(),
            Signals::empty(),
            ByteStreamType::String,
        );
        let output =
            collect(test.eval_with("dt tag-lines", PipelineData::byte_stream(stream, None)));
        assert_eq!(
            output,
            list(vec![
                ranged(&[("2025-03-15T00Z", 3, 17)], "l1 2025-03-15T00Z"),
                ranged(&[], "l2"),
            ])
        );
    }

    #[test]
    fn files_are_read_relative_to_the_current_directory() {
        let scratch = Scratch::new("lines");
        scratch.create("log.txt", "a 2024-07-19T00Z\nb\n");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(&mut test, "dt tag-lines log.txt"),
            list(vec![
                ranged(&[("2024-07-19T00Z", 2, 16)], "a 2024-07-19T00Z"),
                ranged(&[], "b"),
            ])
        );
        assert!(error(&mut test, "dt tag-lines missing.txt").starts_with("missing.txt: "));
    }

    #[test]
    fn invalid_flags_are_reported() {
        let mut test = engine(None);
        assert_eq!(
            error(&mut test, "'x' | dt tag-lines --auto bogus"),
            "Invalid value for --auto: unknown automatic extractor name `bogus`"
        );
        assert!(error(&mut test, "'x' | dt tag-lines -e '('").starts_with("-e/--regex: "));
    }
}

mod tag_files {
    use super::*;

    #[test]
    fn positional() {
        let scratch = Scratch::new("positional");
        scratch.create("foo", "2025-03-15T00-04");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(&mut test, "dt tag-files foo"),
            plain(&["2025-03-15T00-04"], "foo")
        );
    }

    #[test]
    fn stdin() {
        let scratch = Scratch::new("stdin");
        scratch.create("foo", "2025-03-15T00-04");
        let mut test = engine(Some(&scratch.0));
        let expected = plain(&["2025-03-15T00-04"], "foo");
        assert_eq!(eval(&mut test, "'foo' | dt tag-files"), expected);
        assert_eq!(eval(&mut test, "\"foo\\n\" | dt tag-files"), expected);
        assert_eq!(eval(&mut test, "{name: foo} | dt tag-files"), expected);
        assert_eq!(
            eval(&mut test, "[foo {name: foo}] | dt tag-files"),
            list(vec![expected.clone(), expected])
        );
    }

    #[test]
    fn not_utf8() {
        let scratch = Scratch::new("not-utf8");
        scratch.create("foo", b"\xFF2025-03-15T00-04\xFF");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(&mut test, "dt tag-files foo"),
            plain(&["2025-03-15T00-04"], "foo")
        );
    }

    #[test]
    fn nothing() {
        let scratch = Scratch::new("nothing");
        scratch.create("foo", "2025-03-15T00-04");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(&mut test, "dt tag-files --auto none foo"),
            plain(&[], "foo")
        );
    }

    #[test]
    fn explicit_regex_disables_auto() {
        let scratch = Scratch::new("regex");
        scratch.create("foo", "2025-03-15T00-04 03/15/2025");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(
                &mut test,
                "dt tag-files -e '[0-9]{2}/[0-9]{2}/[0-9]{4}' foo"
            ),
            plain(&["03/15/2025"], "foo")
        );
    }

    #[test]
    fn explicit_regex_with_tag() {
        let scratch = Scratch::new("regex-tag");
        scratch.create("foo", "date: 03/15/2025\nSome text about 12/01/2024.\n");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(
                &mut test,
                "dt tag-files -e 'date: (?<tag>[0-9]{2}/[0-9]{2}/[0-9]{4})' foo"
            ),
            plain(&["03/15/2025"], "foo")
        );
    }

    #[test]
    fn explicit_regex_with_auto() {
        let scratch = Scratch::new("regex-auto");
        scratch.create("foo", "2025-03-15T00-04");
        scratch.create("bar", "03/15/2025");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(
                &mut test,
                "dt tag-files --auto datetime -e '[0-9]{2}/[0-9]{2}/[0-9]{4}' foo bar"
            ),
            list(vec![
                plain(&["2025-03-15T00-04"], "foo"),
                plain(&["03/15/2025"], "bar"),
            ])
        );
    }

    #[test]
    fn auto_time_zone() {
        let scratch = Scratch::new("tz");
        scratch.create(
            "foo",
            "America/New_York Pacific/Honolulu Antarctica/Troll Asia/Jerusalem",
        );
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(&mut test, "dt tag-files --all --auto timezone foo"),
            plain(
                &[
                    "America/New_York",
                    "Pacific/Honolulu",
                    "Antarctica/Troll",
                    "Asia/Jerusalem"
                ],
                "foo"
            )
        );
    }

    #[test]
    fn unreadable_files_are_skipped_in_lists_but_fail_alone() {
        let scratch = Scratch::new("skip");
        scratch.create("foo", "2025-03-15T00-04");
        scratch.create("bar", "2025-03-15T00+11");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(&mut test, "dt tag-files foo nonexist bar"),
            list(vec![
                plain(&["2025-03-15T00-04"], "foo"),
                plain(&["2025-03-15T00+11"], "bar"),
            ])
        );
        assert!(error(&mut test, "dt tag-files nonexist").starts_with("nonexist: "));
    }

    #[test]
    fn threads_and_memory_map_flags_keep_results_in_order() {
        let scratch = Scratch::new("threads");
        let names: Vec<String> = (0..24).map(|n| format!("f{n:02}")).collect();
        for (day, name) in names.iter().enumerate() {
            scratch.create(name, format!("2025-03-{:02}T00Z", day + 1));
        }
        let mut test = engine(Some(&scratch.0));
        let expected = list(
            names
                .iter()
                .enumerate()
                .map(|(day, name)| plain(&[&format!("2025-03-{:02}T00Z", day + 1)], name))
                .collect(),
        );
        let paths = names.join(" ");
        assert_eq!(
            eval(&mut test, &format!("dt tag-files -j 4 {paths}")),
            expected
        );
        assert_eq!(
            eval(
                &mut test,
                &format!("dt tag-files -j 1 --mmap --no-mmap {paths}")
            ),
            expected
        );
        assert_eq!(
            error(&mut test, "dt tag-files -j 0 f00"),
            "-j/--threads: number of threads must be greater than 0"
        );
    }
}

mod tag_stat {
    use super::*;

    fn tag_values(value: &Value) -> Vec<String> {
        let Value::Record { val, .. } = value else {
            panic!("expected a tagged record, got {value:?}");
        };
        let Some(Value::List { vals, .. }) = val.get("tags") else {
            panic!("expected tags");
        };
        vals.iter()
            .map(|tag| {
                // dt's datetime tags are Nushell dates.
                match tag.get_data_by_key("value") {
                    Some(Value::Date { val, .. }) => val.to_rfc3339(),
                    other => panic!("expected a date tag value, got {other:?}"),
                }
            })
            .collect()
    }

    #[test]
    fn kinds_become_date_tags_in_utc() {
        let scratch = Scratch::new("stat");
        scratch.create("foo", "x");
        scratch.create("bar", "y");
        let mut test = engine(Some(&scratch.0));
        let single = eval(&mut test, "dt tag-stat modified,accessed foo");
        let tags = tag_values(&single);
        assert_eq!(tags.len(), 2);
        assert!(tags.iter().all(|tag| tag.ends_with("+00:00")), "{tags:?}");

        let Value::List { vals, .. } = eval(&mut test, "[foo bar] | dt tag-stat [modify]") else {
            panic!("two paths make a list");
        };
        assert_eq!(vals.len(), 2);
        assert_eq!(vals[1].get_data_by_key("data"), Some(text("bar")));
    }

    #[test]
    fn failures_stop_the_command() {
        let scratch = Scratch::new("stat-fail");
        scratch.create("foo", "x");
        let mut test = engine(Some(&scratch.0));
        assert!(error(&mut test, "dt tag-stat modified foo nonexist").starts_with("nonexist: "));
        assert_eq!(
            error(&mut test, "dt tag-stat changed foo"),
            "unknown file metadata kind: `changed`"
        );
    }
}

#[cfg(unix)]
mod tag_exec {
    use super::*;

    #[test]
    fn output_lines_become_tags() {
        let scratch = Scratch::new("exec");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(
                &mut test,
                "[foo bar] | dt tag-exec sh -c 'echo \"$1\"; echo second' sh"
            ),
            list(vec![
                plain(&["foo", "second"], "foo"),
                plain(&["bar", "second"], "bar"),
            ])
        );
        // Flags after the command name are the command's arguments.
        assert_eq!(
            eval(&mut test, "'foo' | dt tag-exec echo -n1 --format=%cI"),
            plain(&["-n1 --format=%cI foo"], "foo")
        );
    }

    #[test]
    fn commands_see_the_nushell_directory_and_environment() {
        let scratch = Scratch::new("exec-env");
        let mut test = engine(Some(&scratch.0));
        let physical = scratch
            .0
            .canonicalize()
            .expect("scratch dir exists")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            eval(
                &mut test,
                "$env.DT_TAG_TEST = 'hello'; 'foo' | dt tag-exec sh -c 'echo $DT_TAG_TEST; pwd -P'"
            ),
            plain(&["hello", &physical], "foo")
        );
    }

    #[test]
    fn placeholders_follow_bttf() {
        let scratch = Scratch::new("exec-placeholders");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(&mut test, "'foo' | dt tag-exec echo 'a{}b' '{}'"),
            plain(&["afoob foo"], "foo")
        );
        assert_eq!(
            eval(&mut test, "'foo' | dt tag-exec echo '{'"),
            plain(&["{ foo"], "foo")
        );
        assert_eq!(
            eval(&mut test, r"'foo' | dt tag-exec echo '\{x\}'"),
            plain(&["{x}"], "foo")
        );
    }

    #[test]
    fn failing_commands_stop_with_their_status() {
        let scratch = Scratch::new("exec-failure");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            error(&mut test, "'foo' | dt tag-exec sh -c 'exit 3'"),
            r#"got exit status Some(3) when running "sh" "-c" "exit 3" "foo", stderr: "#
        );
    }
}

mod untag {
    use super::*;

    const LINES: &str = "2024-07-19T00Z 2024-07-21T00Z\\n2024-07-19T00Z 2024-07-22T00Z\\n";

    /// Each test gets its own directory, since tests run in parallel.
    fn files(name: &str) -> Scratch {
        let scratch = Scratch::new(name);
        scratch.create("foo", "2025-03-15T00-04 Springsteen 2024-10-01T00-04");
        scratch.create("bar", "2025-03-15T00+11 Zevon 2024-10-01T00+11");
        scratch.create("quux", "2025-03-15T00Z Helm 2024-10-01T00Z");
        scratch
    }

    #[test]
    fn basic() {
        let mut test = engine(None);
        assert_eq!(
            eval(&mut test, &format!("\"{LINES}\" | dt tag-lines | dt untag")),
            list(vec![
                text("2024-07-19T00Z 2024-07-21T00Z"),
                text("2024-07-19T00Z 2024-07-22T00Z"),
            ])
        );
    }

    #[test]
    fn substitute() {
        // bttf reparses with `time parse --format=rfc3339`, printing RFC 9557. Dates
        // drop the zone name, so `time-fmt -z` formats in the zone first.
        let mut test = engine(None);
        assert_eq!(
            eval(
                &mut test,
                &format!(
                    "\"{LINES}\" | dt tag-lines --all | dt format -z Etc/Unknown | dt untag --substitute"
                )
            ),
            list(vec![
                text("2024-07-19T00:00:00Z[Etc/Unknown] 2024-07-21T00:00:00Z[Etc/Unknown]"),
                text("2024-07-19T00:00:00Z[Etc/Unknown] 2024-07-22T00:00:00Z[Etc/Unknown]"),
            ])
        );
    }

    #[test]
    fn date_tags_substitute_as_rfc3339() {
        let mut test = engine(None);
        assert_eq!(
            eval(
                &mut test,
                &format!("\"{LINES}\" | dt tag-lines --all | dt in UTC | dt untag -s")
            ),
            list(vec![
                text("2024-07-19T00:00:00+00:00 2024-07-21T00:00:00+00:00"),
                text("2024-07-19T00:00:00+00:00 2024-07-22T00:00:00+00:00"),
            ])
        );
    }

    #[test]
    fn format_single_tag() {
        let scratch = files("untag-single");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(
                &mut test,
                "dt tag-files foo bar quux | dt untag -f '{tag}:{data}'"
            ),
            list(vec![
                text("2025-03-15T00-04:foo"),
                text("2025-03-15T00+11:bar"),
                text("2025-03-15T00Z:quux"),
            ])
        );
    }

    #[test]
    fn format_multi_tag() {
        let scratch = files("untag-multi");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(
                &mut test,
                "dt tag-files --all foo bar quux | dt untag -f '{tag}:{data}'"
            ),
            list(vec![
                text("2025-03-15T00-04:foo"),
                text("2024-10-01T00-04:foo"),
                text("2025-03-15T00+11:bar"),
                text("2024-10-01T00+11:bar"),
                text("2025-03-15T00Z:quux"),
                text("2024-10-01T00Z:quux"),
            ])
        );
    }

    #[test]
    fn format_escaping() {
        let scratch = files("untag-escaping");
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(
                &mut test,
                r"dt tag-files foo bar quux | dt untag -f '\{tag\}:\{data\}'"
            ),
            list(vec![text("{tag}:{data}"); 3])
        );
    }

    #[test]
    fn format_invalid_directive() {
        let mut test = engine(None);
        let record = "{tags: [{value: x}], data: y}";
        let message = |format: &str| format!("-f/--format: {format}");
        assert_eq!(
            error(
                &mut test,
                &format!("{record} | dt untag -f '{{tagg}}:{{data}}'")
            ),
            message(
                "unrecognized format directive `{tagg}`, allowed directives are `{tag}` and `{data}`"
            )
        );
        assert_eq!(
            error(
                &mut test,
                &format!("{record} | dt untag -f '{{tag:{{data}}'")
            ),
            message(
                "unrecognized format directive `{tag:{data}`, allowed directives are `{tag}` and \
                 `{data}`"
            )
        );
        assert_eq!(
            error(&mut test, &format!("{record} | dt untag -f '{{tag'")),
            message(
                "found unclosed brace, which might be an invalid format directive (to write a \
                 brace literally, escape it with a backslash)"
            )
        );
        let dangling = message(
            "found dangling backslash (to write a backslash literally, escape it with a backslash)",
        );
        assert_eq!(
            error(&mut test, &format!(r"{record} | dt untag -f 'abc\'")),
            dangling
        );
        assert_eq!(
            error(&mut test, &format!(r"{record} | dt untag -f '{{abc\'")),
            dangling
        );
    }

    #[test]
    fn json_lines_files_are_read_relative_to_the_current_directory() {
        let scratch = Scratch::new("untag-json");
        scratch.create(
            "tagged.jsonl",
            concat!(
                r#"{"tags":[{"value":"2025-03-15T00Z","range":[2,16]}],"data":{"text":"a 2025-03-15T00Z\n"}}"#,
                "\n",
                r#"{"data":{"bytes":"b\\xFF\n"}}"#,
                "\n",
            ),
        );
        let mut test = engine(Some(&scratch.0));
        assert_eq!(
            eval(&mut test, "dt untag tagged.jsonl -s"),
            list(vec![
                text("a 2025-03-15T00Z"),
                Value::test_binary(b"b\xFF".to_vec())
            ])
        );
    }
}
