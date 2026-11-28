//! Inputs and outputs of the tag commands, which mirror bttf's line oriented
//! stdin handling (`parse.rs`, `args/positional.rs`; MIT OR Unlicense).
//!
//! bttf reads file paths or data line by line from stdin. Here the pipeline
//! takes that role: a string or byte stream (such as `^git ls-files` output)
//! is split into lines, while a list carries one item per element. Everything
//! is lazy, so a large file or stream is never held in memory at once and
//! `| first N` stops early.
//!
//! Like every dt command, a single input value (one positional argument, or
//! a non-list pipeline value holding one line) gives a single output value;
//! anything else gives a list.

use std::fs::File;
use std::io::{BufRead, BufReader, Cursor};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use nu_plugin::{EngineInterface, EvaluatedCall};
use nu_protocol::{LabeledError, ListStream, PipelineData, ShellError, Span, Value};

/// A lazy sequence of input items, each of which may fail on its own.
///
/// `Box<dyn Iterator ...>` erases the concrete iterator type, so different
/// input sources share one type. `Send` lets it move to worker threads.
pub type Items<T> = Box<dyn Iterator<Item = Result<T, LabeledError>> + Send>;

/// Input items, and whether they came from a single value (one positional
/// argument or one non-list pipeline value).
pub struct Source<T> {
    items: Items<T>,
    single: bool,
}

/// What a [`Source`] turned out to hold.
pub enum Shape<T> {
    /// Exactly one item from a single value; the output is that item's value.
    One(Result<T, LabeledError>),
    /// Anything else; the output is a list.
    Many(Items<T>),
}

impl<T: Send + 'static> Source<T> {
    /// Wraps items that always produce a list (e.g. the lines of a file).
    pub fn many(items: Items<T>) -> Source<T> {
        Source {
            items,
            single: false,
        }
    }

    /// Wraps the one item of a single value (e.g. one piped record).
    pub fn one(item: Result<T, LabeledError>) -> Source<T> {
        Source {
            items: Box::new(std::iter::once(item)),
            single: true,
        }
    }

    /// The items, ignoring whether they came from a single value.
    pub fn into_items(self) -> Items<T> {
        self.items
    }

    /// Applies `f` to every item, keeping whether the source is a single value.
    pub fn map<U>(
        self,
        f: impl FnMut(Result<T, LabeledError>) -> Result<U, LabeledError> + Send + 'static,
    ) -> Source<U> {
        Source {
            items: Box::new(self.items.map(f)),
            single: self.single,
        }
    }

    /// Decides the output shape, looking ahead at most two items so that the
    /// input stays lazy.
    pub fn shape(mut self) -> Shape<T> {
        if !self.single {
            return Shape::Many(self.items);
        }
        let Some(first) = self.items.next() else {
            return Shape::Many(self.items);
        };
        match self.items.next() {
            None => Shape::One(first),
            // Put the two items taken back in front of the rest.
            Some(second) => Shape::Many(Box::new(
                std::iter::once(first)
                    .chain(std::iter::once(second))
                    .chain(self.items),
            )),
        }
    }
}

/// Why an input item produced no output value.
pub enum Failure {
    /// Stops the command, as bttf exits with this error.
    Stop(LabeledError),
    /// Skips the item, printing `command: message` on stderr, as bttf does for
    /// files it cannot read. Nushell passes a plugin's stderr to the terminal.
    Skip {
        /// The command name, so the message says where it comes from.
        command: &'static str,
        /// What went wrong with the item.
        message: String,
    },
}

// Implementing `From` lets `?` turn a `LabeledError` into a `Failure::Stop`.
impl From<LabeledError> for Failure {
    fn from(error: LabeledError) -> Failure {
        Failure::Stop(error)
    }
}

/// Builds a tag command's output by applying `f` to each input item.
///
/// A single item gives a single value, and its failure is the command's error.
/// Otherwise the output is a lazy list stream that keeps the input order while
/// `f` runs on `threads` threads, ending after the first stopping failure.
///
/// # Errors
///
/// Returns a `LabeledError` for a failing single item, or if no worker thread
/// could be started.
pub fn run_items<T, F>(
    source: Source<T>,
    threads: NonZeroUsize,
    engine: &EngineInterface,
    head: Span,
    f: F,
) -> Result<PipelineData, LabeledError>
where
    T: Send + 'static,
    F: Fn(T) -> Result<Value, Failure> + Send + Sync + 'static,
{
    let items = match source.shape() {
        Shape::One(item) => {
            return match f(item?) {
                Ok(value) => Ok(PipelineData::value(value, None)),
                Err(Failure::Stop(error)) => Err(error),
                // A single item cannot be skipped, so it is the command's error.
                Err(Failure::Skip { message, .. }) => {
                    Err(LabeledError::new(message).with_label("for this input", head))
                }
            };
        }
        Shape::Many(items) => items,
    };
    let results = crate::parallel::ordered_map(items, threads, move |item| {
        item.map_err(Failure::Stop).and_then(&f)
    })
    .map_err(|error| {
        LabeledError::new(format!("Failed to start worker threads: {error}"))
            .with_label("while starting", head)
    })?;
    // Results arrive in input order, so skip messages are printed in order too.
    let values = results.filter_map(move |result| match result {
        Ok(value) => Some(value),
        Err(Failure::Stop(error)) => Some(error_value(error, head)),
        Err(Failure::Skip { command, message }) => {
            eprintln!("{command}: {message}");
            None
        }
    });
    Ok(list_stream(stop_after_error(values), engine, head))
}

/// Splits a reader into lines without their `\n` or `\r\n` terminators, like
/// Nushell's `lines`. A final line without a terminator is kept.
pub struct ByteLines<R> {
    reader: R,
    span: Span,
    done: bool,
}

impl<R: BufRead> ByteLines<R> {
    /// Reads lines from `reader`; I/O errors are labeled with `span`.
    pub fn new(reader: R, span: Span) -> ByteLines<R> {
        ByteLines {
            reader,
            span,
            done: false,
        }
    }
}

impl<R: BufRead> Iterator for ByteLines<R> {
    type Item = Result<Vec<u8>, LabeledError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let mut line = Vec::new();
        match self.reader.read_until(b'\n', &mut line) {
            Ok(0) => {
                self.done = true;
                None
            }
            Ok(_) => {
                strip_line_terminator(&mut line);
                Some(Ok(line))
            }
            Err(error) => {
                self.done = true;
                Some(Err(LabeledError::new(format!(
                    "Failed to read input: {error}"
                ))
                .with_label("while reading lines", self.span)))
            }
        }
    }
}

/// Removes one trailing `\n` or `\r\n`.
pub fn strip_line_terminator(line: &mut Vec<u8>) {
    if line.last() == Some(&b'\n') {
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
    }
}

/// Reads the lines of data piped into a command (`dt tag-lines`, `dt untag`).
///
/// Strings, binaries and byte streams are split into lines; each element of a
/// list (or list stream) is one line and must be a string or binary.
///
/// # Errors
///
/// Returns a `LabeledError` if there is no input or it has an unsupported type.
pub fn piped_lines(input: PipelineData, head: Span) -> Result<Source<Vec<u8>>, LabeledError> {
    // Only a plain (non-list, non-stream) value counts as a single input.
    let single = matches!(input, PipelineData::Value(..));
    let items: Items<Vec<u8>> = match input {
        PipelineData::ByteStream(stream, _) => {
            let span = stream.span();
            match stream.reader() {
                Some(reader) => Box::new(ByteLines::new(reader, span)),
                None => Box::new(std::iter::empty()),
            }
        }
        PipelineData::ListStream(stream, _) => Box::new(stream.into_iter().map(line_of)),
        PipelineData::Value(Value::List { vals, .. }, _) => {
            return Ok(Source::many(Box::new(vals.into_iter().map(line_of))));
        }
        PipelineData::Value(
            Value::String {
                val, internal_span, ..
            },
            _,
        ) => Box::new(ByteLines::new(Cursor::new(val.into_bytes()), internal_span)),
        PipelineData::Value(
            Value::Binary {
                val, internal_span, ..
            },
            _,
        ) => Box::new(ByteLines::new(Cursor::new(val.into_owned()), internal_span)),
        PipelineData::Empty | PipelineData::Value(Value::Nothing { .. }, _) => {
            return Err(no_input(
                head,
                "a file path argument or lines from the pipeline",
            ));
        }
        PipelineData::Value(other, _) => {
            return Err(crate::datetime::type_error(
                "string, binary or list of lines",
                &other,
            ));
        }
    };
    Ok(Source { items, single })
}

/// Reads the lines of the file at `path`, which was given as `given`.
///
/// # Errors
///
/// Returns a `LabeledError` if the file cannot be opened.
pub fn file_lines(path: &Path, given: &str, span: Span) -> Result<Source<Vec<u8>>, LabeledError> {
    let file = File::open(path).map_err(|error| {
        LabeledError::new(format!("{given}: {error}")).with_label("could not open this file", span)
    })?;
    Ok(Source::many(Box::new(ByteLines::new(
        BufReader::new(file),
        span,
    ))))
}

/// Collects file paths from positional arguments starting at `start`, or from
/// the pipeline when there are none (see [`piped_paths`]).
///
/// # Errors
///
/// Returns a `LabeledError` if there is no input or an argument is not a path.
pub fn paths(
    call: &EvaluatedCall,
    start: usize,
    input: PipelineData,
) -> Result<Source<String>, LabeledError> {
    let arguments: Vec<Value> = call.rest(start)?;
    if arguments.is_empty() {
        return piped_paths(input, call.head);
    }
    let paths = arguments
        .iter()
        .map(path_of)
        .collect::<Result<Vec<String>, LabeledError>>()?;
    Ok(Source {
        single: paths.len() == 1,
        items: Box::new(paths.into_iter().map(Ok)),
    })
}

/// Reads file paths from the pipeline.
///
/// Strings and byte streams hold one path per line. Lists (and list streams)
/// hold one path per element, as a string or an `ls`-style record with a
/// `name` column; a single such record is accepted too.
///
/// # Errors
///
/// Returns a `LabeledError` if there is no input or it has an unsupported type.
pub fn piped_paths(input: PipelineData, head: Span) -> Result<Source<String>, LabeledError> {
    let line_to_path = move |line: Result<Vec<u8>, LabeledError>| {
        line.and_then(|bytes| {
            String::from_utf8(bytes).map_err(|error| {
                LabeledError::new(format!(
                    "File path `{}` is not valid UTF-8",
                    String::from_utf8_lossy(error.as_bytes())
                ))
                .with_label("in this input", head)
            })
        })
    };
    Ok(match input {
        PipelineData::ByteStream(..) | PipelineData::Value(Value::String { .. }, _) => {
            piped_lines(input, head)?.map(line_to_path)
        }
        PipelineData::ListStream(stream, _) => {
            Source::many(Box::new(stream.into_iter().map(|value| path_of(&value))))
        }
        PipelineData::Value(Value::List { vals, .. }, _) => {
            Source::many(Box::new(vals.into_iter().map(|value| path_of(&value))))
        }
        PipelineData::Value(record @ Value::Record { .. }, _) => Source::one(path_of(&record)),
        PipelineData::Empty | PipelineData::Value(Value::Nothing { .. }, _) => {
            return Err(no_input(
                head,
                "file paths as arguments or from the pipeline",
            ));
        }
        PipelineData::Value(other, _) => {
            return Err(crate::datetime::type_error(
                "file path or list of file paths",
                &other,
            ));
        }
    })
}

/// Reads a file path from a string, glob or `ls`-style record (its `name` column).
///
/// # Errors
///
/// Returns a `LabeledError` if the value is none of those.
pub fn path_of(value: &Value) -> Result<String, LabeledError> {
    match value {
        Value::String { val, .. } | Value::Glob { val, .. } => Ok(val.clone()),
        Value::Record { val, .. } => match val.get("name") {
            Some(Value::String { val: name, .. }) => Ok(name.clone()),
            _ => Err(
                LabeledError::new("A file path record must have a string `name` column")
                    .with_label("missing `name`", value.span()),
            ),
        },
        // Errors flowing in from upstream (e.g. a failed `ls`) pass through.
        Value::Error { error, .. } => Err(LabeledError::from(*error.clone())),
        other => Err(crate::datetime::type_error("file path", other)),
    }
}

/// The caller's current directory, which relative paths are resolved against.
///
/// # Errors
///
/// Returns a `LabeledError` if the engine cannot report it.
pub fn current_dir(engine: &EngineInterface, span: Span) -> Result<PathBuf, LabeledError> {
    engine
        .get_current_dir()
        .map(PathBuf::from)
        .map_err(|error| {
            LabeledError::new(format!("Failed to get the current directory: {error}"))
                .with_label("while resolving file paths", span)
        })
}

/// Resolves a path the way Nushell's own file commands do: `~` and `...` are
/// expanded and relative paths are joined to `cwd`.
pub fn resolve(path: &str, cwd: &Path) -> PathBuf {
    nu_path::expand_path_with(path, cwd, true)
}

/// Wraps output values in a lazy list stream that honors Ctrl-C.
pub fn list_stream(
    values: impl Iterator<Item = Value> + Send + 'static,
    engine: &EngineInterface,
    head: Span,
) -> PipelineData {
    PipelineData::list_stream(
        ListStream::new(values, head, engine.signals().clone()),
        None,
    )
}

/// Ends `values` right after the first error, as bttf stops at its first failure.
pub fn stop_after_error(values: impl Iterator<Item = Value>) -> impl Iterator<Item = Value> {
    // `scan` threads a piece of state (here: "an error was seen") through the
    // iteration, and returning `None` ends it.
    values.scan(false, |failed, value| {
        if *failed {
            return None;
        }
        *failed = value.is_error();
        Some(value)
    })
}

/// Converts an item error into an error value for a list stream.
pub fn error_value(error: LabeledError, span: Span) -> Value {
    Value::error(ShellError::from(error), span)
}

/// Reads one line of data from a list element.
fn line_of(value: Value) -> Result<Vec<u8>, LabeledError> {
    match value {
        Value::String { val, .. } => Ok(val.into_bytes()),
        // `SharedCow::into_owned` copies only if the bytes are shared elsewhere.
        Value::Binary { val, .. } => Ok(val.into_owned()),
        Value::Error { error, .. } => Err(LabeledError::from(*error)),
        other => Err(crate::datetime::type_error("string or binary line", &other)),
    }
}

fn no_input(head: Span, expected: &str) -> LabeledError {
    LabeledError::new("No input provided").with_label(format!("expected {expected}"), head)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<Vec<u8>> {
        ByteLines::new(Cursor::new(text.as_bytes().to_vec()), Span::test_data())
            .collect::<Result<Vec<_>, _>>()
            .expect("reading from memory cannot fail")
    }

    #[test]
    fn lines_drop_lf_and_crlf_terminators() {
        assert_eq!(
            lines("a\nb\r\nc"),
            vec![b"a".to_vec(), b"b".to_vec(), b"c".to_vec()]
        );
        assert_eq!(
            lines("a\n\nb\n"),
            vec![b"a".to_vec(), Vec::new(), b"b".to_vec()]
        );
        assert!(lines("").is_empty());
    }

    #[test]
    fn piped_strings_split_into_lines_and_lists_do_not() {
        let head = Span::test_data();
        let piped = |value: Value| match piped_lines(PipelineData::value(value, None), head)
            .expect("supported input")
            .shape()
        {
            Shape::One(line) => vec![line.expect("valid line")],
            Shape::Many(lines) => lines.collect::<Result<Vec<_>, _>>().expect("valid lines"),
        };
        assert_eq!(
            piped(Value::test_string("x\ny")),
            vec![b"x".to_vec(), b"y".to_vec()]
        );
        let list = Value::test_list(vec![Value::test_string("x\ny")]);
        assert_eq!(piped(list), vec![b"x\ny".to_vec()]);
        assert!(piped_lines(PipelineData::empty(), head).is_err());
        assert!(piped_lines(PipelineData::value(Value::test_int(1), None), head).is_err());
    }

    #[test]
    fn paths_come_from_strings_and_ls_records() {
        let record = Value::test_record(nu_protocol::record! {
            "name" => Value::test_string("src/lib.rs"),
            "type" => Value::test_string("file"),
        });
        assert_eq!(path_of(&record).expect("ls record"), "src/lib.rs");
        assert_eq!(path_of(&Value::test_string("a b")).expect("string"), "a b");
        assert!(path_of(&Value::test_int(3)).is_err());

        let head = Span::test_data();
        let piped = piped_paths(PipelineData::value(Value::test_string("a\nb"), None), head)
            .expect("supported input");
        let Shape::Many(paths) = piped.shape() else {
            panic!("two lines make a list");
        };
        let paths: Vec<String> = paths.collect::<Result<_, _>>().expect("valid paths");
        assert_eq!(paths, vec!["a", "b"]);
    }

    #[test]
    fn single_values_with_one_item_are_single() {
        let head = Span::test_data();
        let shape = |input: PipelineData| piped_paths(input, head).expect("supported").shape();
        assert!(matches!(
            shape(PipelineData::value(Value::test_string("a"), None)),
            Shape::One(Ok(path)) if path == "a"
        ));
        let record = Value::test_record(nu_protocol::record! { "name" => Value::test_string("b") });
        assert!(matches!(
            shape(PipelineData::value(record, None)),
            Shape::One(Ok(_))
        ));
        let list = Value::test_list(vec![Value::test_string("a")]);
        assert!(matches!(
            shape(PipelineData::value(list, None)),
            Shape::Many(_)
        ));
        assert!(matches!(
            shape(PipelineData::value(Value::test_string(""), None)),
            Shape::Many(_)
        ));
    }

    #[test]
    fn relative_paths_resolve_against_the_given_directory() {
        let cwd = Path::new("/work/dir");
        assert_eq!(
            resolve("notes.txt", cwd),
            PathBuf::from("/work/dir/notes.txt")
        );
        assert_eq!(resolve("/abs/file", cwd), PathBuf::from("/abs/file"));
    }

    #[test]
    fn streams_stop_after_the_first_error() {
        let span = Span::test_data();
        let values = vec![
            Value::test_int(1),
            error_value(LabeledError::new("boom"), span),
            Value::test_int(2),
        ];
        let kept: Vec<Value> = stop_after_error(values.into_iter()).collect();
        assert_eq!(kept.len(), 2);
        assert!(kept[1].is_error());
    }
}
