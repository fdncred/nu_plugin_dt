//! `dt tag-files`: tag file paths with the datetimes (or other patterns)
//! found in the files' contents, ported from bttf's `cmd/tag/files.rs` and the
//! `MemoryMapper` from `args/flags.rs` (MIT OR Unlicense).

use std::fs::File;
use std::io::Read;
use std::path::Path;

use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, SyntaxShape, Type, Value,
};

use crate::extract::{self, Extractor};
use crate::parallel;
use crate::tag::{Data, Tag, Tagged};
use crate::tag_input::{self, Failure};

/// Files at most this big are read onto the heap even when memory maps are
/// enabled; opening many small maps in parallel is slower (as in bttf).
const MMAP_THRESHOLD: u64 = 10 * (1 << 20);

/// Tag file paths by searching their contents via regex.
///
/// Each path becomes a `{tags, data}` record with the path as `data`. Tags
/// have no range, since they come from the file rather than from the path.
pub struct DtTagFiles;

impl PluginCommand for DtTagFiles {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt tag-files"
    }

    fn signature(&self) -> Signature {
        let signature = Signature::build(self.name()).rest(
            "paths",
            SyntaxShape::Filepath,
            "Files to search and tag; read from the pipeline when omitted",
        );
        let signature = parallel::add_threads_flag(extract::add_flags(signature));
        signature
            .switch(
                "mmap",
                "Read files via memory maps when they are large (the default, except on macOS)",
                None,
            )
            .switch("no-mmap", "Never read files via memory maps", None)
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
        "Tag file paths with the datetimes (or other patterns) found in each file's contents"
    }

    fn extra_description(&self) -> &str {
        "File paths come from the arguments or from the pipeline: one per line of a string or \
         byte stream (e.g. `^fd -t f` output), or one per list element as a string or an \
         `ls`-style record (its `name` column), so `ls *.pdf | dt tag-files` covers shell \
         globbing. Relative paths are resolved against Nushell's current directory, and `data` \
         keeps each path as it was given (without bttf's trailing newline).\n\n\
         By default, RFC 9557, RFC 3339, RFC 2822 and RFC 9110 timestamps are extracted (only \
         the first one per file unless --all is given); -e/--regex adds your own patterns. Each \
         file is searched as a whole, so patterns may match across lines. Files are searched on \
         -j/--threads threads and the output keeps the input order. A single path (one \
         argument, or one piped string or record) gives a single record; otherwise the output \
         is a list, streamed lazily.\n\n\
         As in bttf, a file in a list that cannot be read (e.g. a directory or a missing file) \
         is skipped with a message on stderr instead of stopping the command; for a single \
         path, that is the command's error. With --mmap, a file that is \
         truncated while it is searched can crash the plugin process; use --no-mmap if that is \
         a concern. When both are given, the last one wins."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["tag", "files", "extract", "regex", "search", "contents"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "ls *.pdf | dt tag-files",
                description: "Tag PDF files with the first standard datetime found in each",
                result: None,
            },
            Example {
                example: "dt tag-files notes.txt journal.txt --all",
                description: "Tag files with every datetime they contain",
                result: None,
            },
            Example {
                example: r#"glob public/**/*.html | dt tag-files -e '<span class="post-meta">(?<tag>\S+ [0-9]{1,2}, [0-9]{4})'"#,
                description: "Extract blog publish dates with a capture group named `tag`",
                result: None,
            },
            Example {
                example: "ls | where type == file | dt tag-files --auto timezone --all -j 4",
                description: "Tag files with the IANA time zone names they mention, on 4 threads",
                result: None,
            },
            Example {
                example: "ls *.log | dt tag-files | dt sort | dt untag -f '{tag} {data}'",
                description: "List log files by the first timestamp in each",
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
        let extractor = extract::from_call(call)?;
        let mapper = MemoryMapper::from_call(call);
        let threads = parallel::threads(call)?;
        let paths = tag_input::paths(call, 0, input)?;
        let cwd = tag_input::current_dir(engine, head)?;
        tag_input::run_items(paths, threads, engine, head, move |given: String| {
            let resolved = tag_input::resolve(&given, &cwd);
            // bttf reports unreadable files on stderr and carries on.
            tag_file(&extractor, mapper, &resolved, given, head).map_err(|message| Failure::Skip {
                command: "dt tag-files",
                message,
            })
        })
    }
}

/// Searches the file at `path` and tags `given` (the path as the user wrote it).
fn tag_file(
    extractor: &Extractor,
    mapper: MemoryMapper,
    path: &Path,
    given: String,
    span: Span,
) -> Result<Value, String> {
    let contents = mapper
        .open(path)
        .map_err(|error| format!("{given}: {error}"))?;
    let haystack = contents.as_bytes();
    let tags = extractor
        .find_iter(haystack)
        .map(|range| {
            std::str::from_utf8(&haystack[range])
                .map(|text| Tag::new(text.to_string()))
                .map_err(|error| format!("{given}: tag is not valid UTF-8: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(tags
        .into_iter()
        .fold(Tagged::new(Data::Text(given)), Tagged::tag)
        .into_value(span, |value| Value::string(value, span)))
}

/// Chooses how file contents are read: memory mapped or onto the heap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MemoryMapper {
    enabled: bool,
}

impl MemoryMapper {
    /// Reads `--mmap` / `--no-mmap`; the last one given wins, as with bttf's
    /// command line. Without either, memory maps are used except on macOS,
    /// where they tend to be slower (ripgrep makes the same choice).
    fn from_call(call: &EvaluatedCall) -> MemoryMapper {
        let mut enabled = !cfg!(target_os = "macos");
        for (name, value) in &call.named {
            // `--mmap=false` sets nothing, like an absent switch.
            let set = !matches!(value, Some(Value::Bool { val: false, .. }));
            match name.item.as_str() {
                "mmap" if set => enabled = true,
                "no-mmap" if set => enabled = false,
                _ => {}
            }
        }
        MemoryMapper { enabled }
    }

    /// Returns the contents of the file at `path`.
    fn open(self, path: &Path) -> std::io::Result<Contents> {
        if !self.enabled {
            return std::fs::read(path).map(Contents::Heap);
        }
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        if length <= MMAP_THRESHOLD {
            let mut contents = Vec::with_capacity(usize::try_from(length).unwrap_or(0));
            file.read_to_end(&mut contents)?;
            return Ok(Contents::Heap(contents));
        }
        // SAFETY: a memory map is only sound while no one modifies or truncates
        // the file. Like bttf (and ripgrep), we assume files being searched are
        // not changing; users who cannot assume that pass --no-mmap.
        let map = unsafe { memmap2::Mmap::map(&file)? };
        // The advice is only a hint, so failing to give it is not an error.
        #[cfg(unix)]
        let _ = map.advise(memmap2::Advice::Sequential);
        Ok(Contents::Mapped(map))
    }
}

/// File contents, either memory mapped or on the heap.
enum Contents {
    Mapped(memmap2::Mmap),
    Heap(Vec<u8>),
}

impl Contents {
    fn as_bytes(&self) -> &[u8] {
        match self {
            Contents::Mapped(map) => map,
            Contents::Heap(bytes) => bytes,
        }
    }
}

#[cfg(test)]
mod tests {
    use nu_protocol::record;

    use super::*;
    use crate::extract::{Auto, ExtractorBuilder};

    /// A scratch directory under the system temp dir, removed when dropped.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir =
                std::env::temp_dir().join(format!("dt-tag-files-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("create scratch dir");
            Scratch(dir)
        }

        fn file(&self, name: &str, contents: &[u8]) -> std::path::PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, contents).expect("write scratch file");
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn expected(tags: &[&str], data: &str) -> Value {
        let tags = tags
            .iter()
            .map(|tag| Value::test_record(record! { "value" => Value::test_string(*tag) }))
            .collect();
        Value::test_record(record! {
            "tags" => Value::test_list(tags),
            "data" => Value::test_string(data),
        })
    }

    fn tag(builder: ExtractorBuilder, path: &Path, given: &str) -> Result<Value, String> {
        let extractor = builder.build().expect("extractor builds");
        let mapper = MemoryMapper { enabled: false };
        tag_file(
            &extractor,
            mapper,
            path,
            given.to_string(),
            Span::test_data(),
        )
    }

    #[test]
    fn files_are_tagged_by_contents() {
        let scratch = Scratch::new("contents");
        let foo = scratch.file("foo", b"2025-03-15T00-04");
        assert_eq!(
            tag(ExtractorBuilder::default(), &foo, "foo"),
            Ok(expected(&["2025-03-15T00-04"], "foo"))
        );
        let binary = scratch.file("binary", b"\xFF2025-03-15T00-04\xFF");
        assert_eq!(
            tag(ExtractorBuilder::default(), &binary, "binary"),
            Ok(expected(&["2025-03-15T00-04"], "binary"))
        );
        assert_eq!(
            tag(ExtractorBuilder::default().auto(Auto::None), &foo, "foo"),
            Ok(expected(&[], "foo"))
        );
    }

    #[test]
    fn patterns_search_the_whole_file() {
        let scratch = Scratch::new("patterns");
        let foo = scratch.file("foo", b"date: 03/15/2025\nSome text about 12/01/2024.\n");
        let builder = ExtractorBuilder::default()
            .pattern(r"date: (?<tag>[0-9]{2}/[0-9]{2}/[0-9]{4})")
            .expect("valid pattern");
        assert_eq!(
            tag(builder, &foo, "foo"),
            Ok(expected(&["03/15/2025"], "foo"))
        );
        let multi = scratch.file("multi", b"2025-03-15T00-04 Springsteen 2024-10-01T00-04");
        assert_eq!(
            tag(ExtractorBuilder::default().all(true), &multi, "multi"),
            Ok(expected(&["2025-03-15T00-04", "2024-10-01T00-04"], "multi"))
        );
    }

    #[test]
    fn unreadable_files_report_the_given_path() {
        let scratch = Scratch::new("missing");
        let error = tag(ExtractorBuilder::default(), &scratch.0.join("nope"), "nope")
            .expect_err("missing file");
        assert!(error.starts_with("nope: "), "{error}");
    }

    #[test]
    fn memory_mapped_and_heap_reads_agree() {
        let scratch = Scratch::new("mmap");
        let mut big = vec![b'x'; usize::try_from(MMAP_THRESHOLD).expect("fits") + 1];
        big.extend_from_slice(b" 2025-03-15T00Z");
        let path = scratch.file("big", &big);
        let mapped = MemoryMapper { enabled: true }
            .open(&path)
            .expect("mapped read");
        assert!(matches!(mapped, Contents::Mapped(_)));
        let heap = MemoryMapper { enabled: false }
            .open(&path)
            .expect("heap read");
        assert_eq!(mapped.as_bytes(), heap.as_bytes());
    }
}
