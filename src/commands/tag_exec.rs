//! `dt tag-exec`: tag file paths with the output of a command run for each
//! one, ported from bttf's `cmd/tag/exec.rs` (MIT OR Unlicense).

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use bstr::ByteSlice;
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, SyntaxShape, Type, Value,
};

use crate::tag::{Data, Tag, Tagged};
use crate::{parallel, tag_input};

/// Tag file paths by running an external command for each one.
///
/// Every line the command prints becomes a tag on the path. A typical use is
/// tagging files with a datetime from another tool, such as their last git
/// commit time.
pub struct DtTagExec;

impl PluginCommand for DtTagExec {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt tag-exec"
    }

    fn signature(&self) -> Signature {
        let signature = Signature::build(self.name())
            .required(
                "command",
                SyntaxShape::Any,
                "The external command to run: a name found in $env.PATH, or a path",
            )
            .rest(
                "args",
                SyntaxShape::Any,
                "Arguments for the command; `{}` in an argument is replaced with the file path, \
                 otherwise the path is passed as the last argument; `\\{` and `\\}` are literal \
                 braces (an argument using them also counts as interpolated, as in bttf)",
            )
            // Lets `-n1` and `--format=%cI` through as arguments of the command,
            // like a `def --wrapped` custom command.
            .allows_unknown_args();
        parallel::add_threads_flag(signature)
            .input_output_types(vec![
                (Type::Nothing, Type::Any),
                (Type::String, Type::Any),
                (
                    Type::List(Box::new(Type::Any)),
                    Type::List(Box::new(Type::Any)),
                ),
                (Type::record(), Type::Any),
                (Type::table(), Type::table()),
            ])
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Tag file paths with the output lines of an external command run for each path"
    }

    fn extra_description(&self) -> &str {
        "File paths come from the pipeline: one per line of a string or byte stream (e.g. \
         `^git ls-files` output), or one per list element as a string or an `ls`-style record \
         (its `name` column). Each command runs in Nushell's current directory with Nushell's \
         environment (a list-valued `$env.PATH` is joined), so relative paths and `$env` \
         changes behave as they do for Nushell's own external calls. The command's stdout \
         lines become the tags; a failing command stops the stream with its exit status and \
         stderr, as bttf does.\n\n\
         Flags after the command name are passed to the command, except dt's own -j/--threads \
         and -h/--help, which Nushell always reads itself; quote such arguments (e.g. `'-j'`) to \
         pass them to the command, and give -j before the command name. Commands run on \
         -j/--threads threads and the output keeps the input order. A single piped path (a \
         one-line string or one record) gives a single record; otherwise the output is a \
         list, streamed lazily. `data` keeps each path as given (without bttf's trailing \
         newline)."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["tag", "exec", "run", "command", "git", "external"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "^git ls-files | dt tag-exec git log -n1 --format=%cI",
                description: "Tag each file in a git repository with its last commit datetime",
                result: None,
            },
            Example {
                example: "^git ls-files | dt tag-exec git log -n1 --format=%cI | dt sort | dt untag -f '{tag} {data}'",
                description: "List git files from least to most recently committed",
                result: None,
            },
            Example {
                example: "ls *.jpg | dt tag-exec -j 4 exiftool -s3 -DateTimeOriginal '{}'",
                description: "Tag photos with their capture time, interpolating the path with `{}`, on 4 threads",
                result: None,
            },
            Example {
                example: "['notes/a.md' 'notes/b.md'] | dt tag-exec head -n1",
                description: "Tag a list of paths with their first line, e.g. a date header",
                result: None,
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
        let threads = parallel::threads(call)?;
        let parts = call
            .positional
            .iter()
            .map(|value| {
                value
                    .coerce_string()
                    .map_err(|_| crate::datetime::type_error("string command or argument", value))
            })
            .collect::<Result<Vec<String>, _>>()?;
        let template = CommandTemplate::new(parts).ok_or_else(|| {
            LabeledError::new("command requires at least a program name")
                .with_label("missing command", head)
        })?;
        let paths = tag_input::piped_paths(input, head)?;
        let cwd = tag_input::current_dir(engine, head)?;
        let environment = environment(engine.get_env_vars()?);
        tag_input::run_items(paths, threads, engine, head, move |given: String| {
            Ok(run_for(&template, &cwd, &environment, given, head)?)
        })
    }
}

/// A program and its arguments, which may contain `{}` placeholders.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CommandTemplate {
    program: String,
    args: Vec<String>,
}

impl CommandTemplate {
    /// Splits `parts` into the program and its arguments; `None` if empty.
    fn new(mut parts: Vec<String>) -> Option<CommandTemplate> {
        if parts.is_empty() {
            return None;
        }
        let program = parts.remove(0);
        Some(CommandTemplate {
            program,
            args: parts,
        })
    }

    /// The arguments for `path`: placeholders replaced, or the path appended
    /// when no argument has a placeholder.
    fn args_for<'a>(&'a self, path: &'a str) -> Vec<Cow<'a, str>> {
        let mut replaced_any = false;
        let mut args: Vec<Cow<'a, str>> = self
            .args
            .iter()
            .map(|arg| {
                let (arg, replaced) = interpolate(arg, path);
                replaced_any |= replaced;
                arg
            })
            .collect();
        if !replaced_any {
            args.push(Cow::Borrowed(path));
        }
        args
    }
}

/// Replaces each `{}` in `arg` with `path`, also turning `\x` escapes into `x`.
///
/// Returns the new argument and whether it counts as interpolated, which stops
/// the path from also being appended. As in bttf, that is the case whenever
/// the text changed, so an argument with escaped braces alone (`\{x\}`) counts
/// too. An argument without any `{` is left alone (backslashes included), and
/// one that ends in the middle of an escape or a brace is left unchanged.
fn interpolate<'a>(arg: &'a str, path: &str) -> (Cow<'a, str>, bool) {
    if !arg.contains('{') {
        return (Cow::Borrowed(arg), false);
    }
    let mut out = String::with_capacity(arg.len() + path.len());
    let mut chars = arg.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(escaped) => out.push(escaped),
                None => return (Cow::Borrowed(arg), false),
            },
            '{' => match chars.next() {
                Some('}') => out.push_str(path),
                Some(other) => {
                    out.push('{');
                    out.push(other);
                }
                None => return (Cow::Borrowed(arg), false),
            },
            other => out.push(other),
        }
    }
    if out == arg {
        (Cow::Borrowed(arg), false)
    } else {
        (Cow::Owned(out), true)
    }
}

/// Runs the command for `given` and tags it with the command's stdout lines.
fn run_for(
    template: &CommandTemplate,
    cwd: &Path,
    environment: &[(String, String)],
    given: String,
    span: Span,
) -> Result<Value, LabeledError> {
    let args = template.args_for(&given);
    let describe = || describe(&template.program, &args);
    let output = Command::new(program_path(&template.program, cwd))
        .args(args.iter().map(|arg| arg.as_ref()))
        .current_dir(cwd)
        .env_clear()
        .envs(environment.iter().map(|(name, value)| (name, value)))
        // `output` captures stdout and stderr and gives the child no stdin, so
        // it can never touch the plugin's own stdio (the plugin protocol).
        .output()
        .map_err(|error| {
            LabeledError::new(format!("failed to run {}: {error}", describe()))
                .with_label("while running this command", span)
        })?;
    if !output.status.success() {
        return Err(LabeledError::new(format!(
            "got exit status {:?} when running {}, stderr: {}",
            output.status.code(),
            describe(),
            String::from_utf8_lossy(&output.stderr),
        ))
        .with_label("command failed", span));
    }
    // bstr's `lines` splits on `\n` and drops `\r\n` terminators too.
    let tags = output
        .stdout
        .lines()
        .enumerate()
        .map(|(index, line)| match line.to_str() {
            Ok(text) => Ok(Tag::new(text.to_string())),
            Err(_) => Err(LabeledError::new(format!(
                "on line {} from command {}, tag {:?} is not valid UTF-8",
                index + 1,
                describe(),
                line.as_bstr(),
            ))
            .with_label("while reading command output", span)),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(tags
        .into_iter()
        .fold(Tagged::new(Data::Text(given)), Tagged::tag)
        .into_value(span, |value| Value::string(value, span)))
}

/// Resolves a program written as a path (`./run.sh`, `~/bin/x`) against the
/// caller's directory; bare names are looked up in the child's `PATH`.
fn program_path(program: &str, cwd: &Path) -> PathBuf {
    let is_path = program.starts_with('~') || program.contains(std::path::is_separator);
    if is_path {
        tag_input::resolve(program, cwd)
    } else {
        PathBuf::from(program)
    }
}

/// Formats a command line for messages, e.g. `"git" "log" "-n1" "a.rs"`.
fn describe(program: &str, args: &[Cow<'_, str>]) -> String {
    std::iter::once(program)
        .chain(args.iter().map(|arg| arg.as_ref()))
        .map(|part| format!("{part:?}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Converts Nushell's environment to strings the way Nushell does for its own
/// external commands: values that coerce to strings are kept, a list-valued
/// `PATH` is joined with the platform separator (expanding `~`), and anything
/// else (closures, records, ...) is left out.
fn environment(variables: HashMap<String, Value>) -> Vec<(String, String)> {
    variables
        .into_iter()
        .filter_map(|(name, value)| {
            let text = environment_string(&name, &value)?;
            Some((name, text))
        })
        .collect()
}

fn environment_string(name: &str, value: &Value) -> Option<String> {
    if let Ok(text) = value.coerce_string() {
        return Some(text);
    }
    let Value::List { vals, .. } = value else {
        return None;
    };
    if !name.eq_ignore_ascii_case("PATH") {
        return None;
    }
    let directories = vals
        .iter()
        .filter_map(|directory| directory.coerce_str().ok())
        .map(|directory| nu_path::expand_tilde(&*directory));
    std::env::join_paths(directories)
        .ok()
        .map(|joined| joined.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(parts: &[&str]) -> CommandTemplate {
        CommandTemplate::new(parts.iter().map(|part| part.to_string()).collect())
            .expect("non-empty command")
    }

    fn args(parts: &[&str], path: &str) -> Vec<String> {
        template(parts)
            .args_for(path)
            .into_iter()
            .map(Cow::into_owned)
            .collect()
    }

    #[test]
    fn placeholders_are_replaced_or_the_path_is_appended() {
        assert_eq!(args(&["echo", "a{}b", "{}"], "foo"), vec!["afoob", "foo"]);
        assert_eq!(
            args(&["git", "log", "-n1"], "foo"),
            vec!["log", "-n1", "foo"]
        );
        assert_eq!(args(&["echo"], "foo"), vec!["foo"]);
    }

    #[test]
    fn incomplete_braces_and_escapes_are_left_alone() {
        // bttf: `echo '{'` runs `echo { foo`.
        assert_eq!(args(&["echo", "{"], "foo"), vec!["{", "foo"]);
        assert_eq!(args(&["echo", r"{}\"], "foo"), vec![r"{}\", "foo"]);
        assert_eq!(args(&["echo", r"a\b"], "foo"), vec![r"a\b", "foo"]);
        assert_eq!(args(&["echo", "{{}"], "foo"), vec!["{{}", "foo"]);
    }

    #[test]
    fn escaped_braces_count_as_interpolation_like_bttf() {
        // bttf runs `echo {x}` here, without the path: any change to an
        // argument counts as interpolation.
        assert_eq!(args(&["echo", r"\{x\}"], "foo"), vec!["{x}"]);
        assert_eq!(args(&["echo", r"\{{}\}"], "foo"), vec!["{foo}"]);
    }

    #[test]
    fn commands_run_in_the_given_directory_and_environment() {
        let cwd = std::env::temp_dir();
        let environment = vec![
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
            ("DT_TEST_VALUE".to_string(), "2025-03-15T00Z".to_string()),
        ];
        let value = run_for(
            &template(&[
                "sh",
                "-c",
                "echo \"$DT_TEST_VALUE\"; echo \"$1\"",
                "sh",
                "{}",
            ]),
            &cwd,
            &environment,
            "some path".to_string(),
            Span::test_data(),
        )
        .expect("command succeeds");
        let tag = |text: &str| {
            Value::test_record(nu_protocol::record! { "value" => Value::test_string(text) })
        };
        assert_eq!(
            value,
            Value::test_record(nu_protocol::record! {
                "tags" => Value::test_list(vec![tag("2025-03-15T00Z"), tag("some path")]),
                "data" => Value::test_string("some path"),
            })
        );
    }

    #[test]
    fn failing_commands_report_their_exit_status() {
        let environment = vec![("PATH".to_string(), "/usr/bin:/bin".to_string())];
        let error = run_for(
            &template(&["sh", "-c", "exit 3"]),
            &std::env::temp_dir(),
            &environment,
            "foo".to_string(),
            Span::test_data(),
        )
        .expect_err("command fails");
        assert_eq!(
            error.msg,
            r#"got exit status Some(3) when running "sh" "-c" "exit 3" "foo", stderr: "#
        );
    }

    #[test]
    fn environment_values_become_strings_like_nushell_externals() {
        let mut variables = HashMap::new();
        variables.insert("NAME".to_string(), Value::test_string("value"));
        variables.insert("COUNT".to_string(), Value::test_int(3));
        variables.insert(
            "PATH".to_string(),
            Value::test_list(vec![
                Value::test_string("/usr/bin"),
                Value::test_string("/bin"),
            ]),
        );
        variables.insert(
            "RECORD".to_string(),
            Value::test_record(nu_protocol::Record::new()),
        );
        let mut converted = environment(variables);
        converted.sort();
        let separator = if cfg!(windows) { ";" } else { ":" };
        assert_eq!(
            converted,
            vec![
                ("COUNT".to_string(), "3".to_string()),
                ("NAME".to_string(), "value".to_string()),
                ("PATH".to_string(), format!("/usr/bin{separator}/bin")),
            ]
        );
    }

    #[test]
    fn programs_written_as_paths_resolve_against_the_caller_directory() {
        let cwd = Path::new("/work");
        assert_eq!(program_path("git", cwd), PathBuf::from("git"));
        assert_eq!(program_path("./run.sh", cwd), PathBuf::from("/work/run.sh"));
        assert_eq!(program_path("/bin/sh", cwd), PathBuf::from("/bin/sh"));
    }
}
