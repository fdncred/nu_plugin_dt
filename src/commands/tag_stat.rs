//! `dt tag-stat`: tag file paths with datetimes from file metadata, ported
//! from bttf's `cmd/tag/stat.rs` (MIT OR Unlicense).

use std::fs::Metadata;
use std::path::Path;

use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, SyntaxShape, Type, Value,
};

use crate::tag::{Data, Tag, Tagged};
use crate::{datetime, flags, parallel, tag_input};

/// Metadata kind names offered as completions (bttf's spellings).
const KIND_NAMES: &[&str] = &[
    "modified", "accessed", "created", "modify", "access", "create", "creation", "birth",
];

/// Tag file paths with their last modified, last accessed or creation times.
///
/// Each path becomes a `{tags, data}` record with the path as `data` and one
/// tag per requested metadata kind, in the order requested.
pub struct DtTagStat;

impl PluginCommand for DtTagStat {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt tag-stat"
    }

    fn signature(&self) -> Signature {
        let signature = Signature::build(self.name())
            .param(
                flags::completed_positional(
                    "kinds",
                    SyntaxShape::OneOf(vec![
                        SyntaxShape::String,
                        SyntaxShape::List(Box::new(SyntaxShape::String)),
                    ]),
                    "The metadata to extract: `modified`, `accessed` or `created` (also `modify`, \
                     `access`, `create`, `creation`, `birth`); several kinds as a comma \
                     separated string or a list",
                    KIND_NAMES,
                )
                .required(),
            )
            .rest(
                "paths",
                SyntaxShape::Filepath,
                "Files to tag; read from the pipeline when omitted",
            );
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
        "Tag file paths with their modified, accessed or created datetimes"
    }

    fn extra_description(&self) -> &str {
        "File paths come from the arguments or from the pipeline: one per line of a string or \
         byte stream (e.g. `^find .` output), or one per list element as a string or an \
         `ls`-style record (its `name` column). Relative paths are resolved against Nushell's \
         current directory, and `data` keeps each path as it was given (without bttf's \
         trailing newline). Kinds may also be given as a list, e.g. `[modified created]`.\n\n\
         The datetimes are Nushell dates in UTC (bttf prints them in `Etc/Unknown`); use \
         `dt in` to see them in a time zone. Whether a kind is available, or sensible, \
         depends on the platform and file system. Paths are processed on -j/--threads threads \
         and the output keeps the input order. A single path (one argument, or one piped \
         string or record) gives a single record; otherwise the output is a list, streamed \
         lazily, that stops at the first file that cannot be read, as bttf does."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec![
            "tag", "stat", "metadata", "mtime", "modified", "created", "accessed",
        ]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "dt tag-stat modified Cargo.toml",
                description: "Tag a file with its last modified datetime",
                result: None,
            },
            Example {
                example: "glob **/*.rs | dt tag-stat created",
                description: "Tag every Rust file in a directory tree with its creation datetime",
                result: None,
            },
            Example {
                example: "ls | dt tag-stat modified,accessed -j 2",
                description: "Tag directory entries with two datetimes each, on 2 threads",
                result: None,
            },
            Example {
                example: "ls | dt tag-stat [modified] | dt sort | dt untag -f '{data}'",
                description: "List files from least to most recently modified",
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
        let kinds = kinds_from_value(&call.req(0)?)?;
        let threads = parallel::threads(call)?;
        let paths = tag_input::paths(call, 1, input)?;
        let cwd = tag_input::current_dir(engine, head)?;
        tag_input::run_items(paths, threads, engine, head, move |given: String| {
            let resolved = tag_input::resolve(&given, &cwd);
            Ok(tag_path(&kinds, &resolved, given, head)?)
        })
    }
}

/// A kind of file metadata that holds a datetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MetadataKind {
    Modified,
    Accessed,
    Created,
}

impl MetadataKind {
    /// Reads this kind's datetime from `metadata`, with an unknown offset.
    fn get(self, metadata: &Metadata) -> anyhow::Result<ZonedDateTime> {
        // `anyhow::Context` adds the "failed to ..." prefix to the I/O error.
        use anyhow::Context as _;
        let time = match self {
            MetadataKind::Modified => metadata
                .modified()
                .context("failed to get last modified time")?,
            MetadataKind::Accessed => metadata
                .accessed()
                .context("failed to get last accessed time")?,
            MetadataKind::Created => metadata.created().context("failed to get created time")?,
        };
        Ok(Timestamp::try_from(time)?.to_zoned_datetime(TimeZone::unknown()))
    }
}

impl std::str::FromStr for MetadataKind {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> anyhow::Result<MetadataKind> {
        Ok(match s {
            "modify" | "modified" => MetadataKind::Modified,
            "access" | "accessed" => MetadataKind::Accessed,
            "create" | "created" | "creation" | "birth" => MetadataKind::Created,
            unknown => anyhow::bail!("unknown file metadata kind: `{unknown}`"),
        })
    }
}

/// Parses comma separated kinds from a string, or from each string of a list.
fn kinds_from_value(value: &Value) -> Result<Vec<MetadataKind>, LabeledError> {
    let parse = |text: &str, span: Span| {
        text.split(',')
            .map(|kind| {
                kind.parse::<MetadataKind>().map_err(|error| {
                    LabeledError::new(format!("{error}")).with_label("invalid metadata kind", span)
                })
            })
            .collect::<Result<Vec<_>, _>>()
    };
    let kinds = match value {
        Value::String { val, .. } => parse(val, value.span())?,
        Value::List { vals, .. } => {
            let mut kinds = Vec::with_capacity(vals.len());
            for item in vals {
                let Value::String { val, .. } = item else {
                    return Err(datetime::type_error("metadata kind string", item));
                };
                kinds.extend(parse(val, item.span())?);
            }
            kinds
        }
        other => {
            return Err(datetime::type_error(
                "metadata kind or list of kinds",
                other,
            ));
        }
    };
    if kinds.is_empty() {
        return Err(
            LabeledError::new("command requires at least one file metadata kind")
                .with_label("no kinds given", value.span()),
        );
    }
    Ok(kinds)
}

/// Tags `given` (the path as the user wrote it) with each kind's datetime.
///
/// The metadata is read once per file, however many kinds are requested.
fn tag_path(
    kinds: &[MetadataKind],
    path: &Path,
    given: String,
    span: Span,
) -> Result<Value, LabeledError> {
    let failed = |error: &dyn std::fmt::Display| {
        LabeledError::new(format!("{given}: {error}"))
            .with_label("while reading file metadata", span)
    };
    let metadata = std::fs::metadata(path).map_err(|error| failed(&error))?;
    let tags = kinds
        .iter()
        .map(|kind| kind.get(&metadata).map(Tag::new))
        .collect::<anyhow::Result<Vec<_>>>()
        // `{:#}` prints the anyhow error with its causes, e.g. "failed to ...: reason".
        .map_err(|error| failed(&format_args!("{error:#}")))?;
    Ok(tags
        .into_iter()
        .fold(Tagged::new(Data::Text(given)), Tagged::tag)
        .into_value(span, |datetime| datetime::to_value(&datetime, span)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_accept_bttf_spellings_lists_and_commas() {
        let kinds = kinds_from_value(&Value::test_string("modify,accessed,birth")).expect("valid");
        assert_eq!(
            kinds,
            vec![
                MetadataKind::Modified,
                MetadataKind::Accessed,
                MetadataKind::Created
            ]
        );
        let list = Value::test_list(vec![
            Value::test_string("creation"),
            Value::test_string("modified,access"),
        ]);
        assert_eq!(
            kinds_from_value(&list).expect("valid"),
            vec![
                MetadataKind::Created,
                MetadataKind::Modified,
                MetadataKind::Accessed
            ]
        );
        for name in KIND_NAMES {
            assert!(name.parse::<MetadataKind>().is_ok(), "{name} should parse");
        }
        assert!(kinds_from_value(&Value::test_string("changed")).is_err());
        assert!(kinds_from_value(&Value::test_list(vec![])).is_err());
    }

    #[test]
    fn paths_are_tagged_in_kind_order_as_utc_dates() {
        let path = std::env::temp_dir().join(format!("dt-tag-stat-{}", std::process::id()));
        std::fs::write(&path, b"x").expect("write scratch file");
        let value = tag_path(
            &[MetadataKind::Modified, MetadataKind::Accessed],
            &path,
            "scratch".to_string(),
            Span::test_data(),
        );
        let _ = std::fs::remove_file(&path);
        let Ok(Value::Record { val, .. }) = value else {
            panic!("expected a tagged record, got {value:?}");
        };
        assert_eq!(val.get("data"), Some(&Value::test_string("scratch")));
        let Some(Value::List { vals: tags, .. }) = val.get("tags") else {
            panic!("expected tags");
        };
        assert_eq!(tags.len(), 2);
        for tag in tags {
            // File times are Nushell dates in UTC (bttf prints them in `Etc/Unknown`).
            let Some(Value::Date { val, .. }) = tag.get_data_by_key("value") else {
                panic!("tag value is a date: {tag:?}");
            };
            assert_eq!(val.offset().seconds(), 0);
        }
    }

    #[test]
    fn missing_files_name_the_given_path() {
        let error = tag_path(
            &[MetadataKind::Modified],
            Path::new("/definitely/not/here"),
            "nonexist".to_string(),
            Span::test_data(),
        )
        .expect_err("missing file");
        assert!(error.msg.starts_with("nonexist: "), "{}", error.msg);
    }
}
