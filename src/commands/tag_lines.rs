//! `dt tag-lines`: tag datetimes (or other patterns) found in lines of data,
//! ported from bttf's `cmd/tag/lines.rs` (MIT OR Unlicense).

use std::num::NonZeroUsize;

use nu_plugin::{EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    Category, Example, LabeledError, PipelineData, Signature, Span, Spanned, SyntaxShape, Type,
    Value, record,
};

use crate::extract::{self, Extractor};
use crate::tag::{Data, Tag, Tagged};
use crate::tag_input;

/// Tag line oriented data.
///
/// Each line becomes a `{tags, data}` record whose tags carry the byte range
/// of the matched text within the line, so `dt untag --substitute` can put
/// reformatted values back in place.
pub struct DtTagLines;

impl PluginCommand for DtTagLines {
    type Plugin = crate::DtPlugin;

    fn name(&self) -> &str {
        "dt tag-lines"
    }

    fn signature(&self) -> Signature {
        let signature = Signature::build(self.name()).optional(
            "path",
            SyntaxShape::Filepath,
            "A file to read lines from; lines come from the pipeline when omitted",
        );
        extract::add_flags(signature)
            .input_output_types(vec![
                (Type::Nothing, Type::Any),
                (Type::String, Type::Any),
                (Type::Binary, Type::Any),
                (
                    Type::List(Box::new(Type::Any)),
                    Type::List(Box::new(Type::Any)),
                ),
            ])
            .category(Category::Date)
    }

    fn description(&self) -> &str {
        "Tag each line of data with the datetimes (or other patterns) found in it"
    }

    fn extra_description(&self) -> &str {
        "Lines come from a file given as the argument, or from the pipeline: a string or byte \
         stream (e.g. `open --raw access.log`) is split into lines, and each element of a list \
         is one line. Relative paths are resolved against Nushell's current directory. By \
         default, RFC 9557, RFC 3339, RFC 2822 and RFC 9110 timestamps are extracted (only the \
         first one per line unless --all is given). Use -e/--regex for your own patterns and \
         `dt parse` to turn what they match into datetimes.\n\n\
         Each line becomes a `{tags: [{value, range}], data}` record. A single piped value \
         holding one line gives a single record; files, lists, streams and multi-line strings \
         give a list, streamed lazily. Unlike bttf's JSON lines, `data` holds the line without its `\\n` or `\\r\\n` \
         terminator, and records always have a `tags` column, even when it is empty."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["tag", "lines", "extract", "log", "regex", "timestamp"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "'2025-03-15T00-04: yadda yadda yadda' | dt tag-lines",
                description: "Tag the first datetime in a line, with its byte range (one line gives one record)",
                result: Some(tagged(
                    &[("2025-03-15T00-04", 0, 16)],
                    "2025-03-15T00-04: yadda yadda yadda",
                )),
            },
            Example {
                example: "'2025-03-15T00-04 yadda 2025-10-08T17:54Z' | dt tag-lines --all",
                description: "Tag every datetime in a line",
                result: Some(tagged(
                    &[("2025-03-15T00-04", 0, 16), ("2025-10-08T17:54Z", 23, 40)],
                    "2025-03-15T00-04 yadda 2025-10-08T17:54Z",
                )),
            },
            Example {
                example: r"'July 2, 1995: I did something.' | dt tag-lines -e '(?<tag>\S+ [0-9]{1,2}, [0-9]{4}):'",
                description: "Use a custom regex; a group named `tag` selects the tag within the match",
                result: Some(tagged(
                    &[("July 2, 1995", 0, 12)],
                    "July 2, 1995: I did something.",
                )),
            },
            Example {
                example: "['Hopper America/New_York' 'Lovelace Asia/Kolkata'] | dt tag-lines --auto timezone",
                description: "Tag IANA time zone names, one list element per line",
                result: Some(Value::test_list(vec![
                    tagged(&[("America/New_York", 7, 23)], "Hopper America/New_York"),
                    tagged(&[("Asia/Kolkata", 9, 21)], "Lovelace Asia/Kolkata"),
                ])),
            },
            Example {
                example: "\"booted 2024-07-19T00Z\\nno timestamp here\" | dt tag-lines",
                description: "Split a string into lines; lines without a match get no tags",
                result: Some(Value::test_list(vec![
                    tagged(&[("2024-07-19T00Z", 7, 21)], "booted 2024-07-19T00Z"),
                    tagged(&[], "no timestamp here"),
                ])),
            },
            Example {
                example: "'deployed at 2025-03-15T14:23:00Z' | dt tag-lines | dt in Asia/Kolkata | dt untag --substitute",
                description: "Localize a timestamp in place by tagging, converting and substituting it",
                result: Some(Value::test_string("deployed at 2025-03-15T19:53:00+05:30")),
            },
            Example {
                example: "dt tag-lines access.log | dt in system | dt untag --substitute",
                description: "Rewrite the timestamps of a log file in the system time zone",
                result: None,
            },
            Example {
                example: "open --raw access.log | dt tag-lines -e '[0-9]{2}/[A-Z][a-z]{2}/[0-9]{4}' --auto datetime",
                description: "Combine a custom pattern with the built-in datetime patterns",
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
        let lines = match call.opt::<Spanned<String>>(0)? {
            Some(path) => {
                let cwd = tag_input::current_dir(engine, path.span)?;
                let resolved = tag_input::resolve(&path.item, &cwd);
                tag_input::file_lines(&resolved, &path.item, path.span)?
            }
            None => tag_input::piped_lines(input, head)?,
        };
        // Lines are cheap to tag, so they are tagged inline as the output is
        // read. `move` hands `extractor` to the closure, which the stream keeps.
        tag_input::run_items(lines, NonZeroUsize::MIN, engine, head, move |line| {
            Ok(tag_line(&extractor, line, head)?)
        })
    }
}

/// Tags one line, recording each tag's byte range within the line.
fn tag_line(extractor: &Extractor, line: Vec<u8>, span: Span) -> Result<Value, LabeledError> {
    let data = Data::from_bytes(line);
    let haystack = data.as_bytes();
    let tags = extractor
        .find_iter(haystack)
        .map(
            |range| match std::str::from_utf8(&haystack[range.clone()]) {
                Ok(text) => Ok(Tag::new(text.to_string()).with_range(range)),
                Err(_) => Err(LabeledError::new(format!(
                    "Tag {:?} is not valid UTF-8",
                    String::from_utf8_lossy(&haystack[range])
                ))
                .with_label("while tagging this input", span)),
            },
        )
        .collect::<Result<Vec<_>, _>>()?;
    // `fold` adds the tags one by one, starting from untagged data.
    Ok(tags
        .into_iter()
        .fold(Tagged::new(data), Tagged::tag)
        .into_value(span, |value| Value::string(value, span)))
}

/// Builds an expected `{tags, data}` record for the examples.
fn tagged(tags: &[(&str, i64, i64)], data: &str) -> Value {
    let tags = tags
        .iter()
        .map(|&(value, start, end)| {
            Value::test_record(record! {
                "value" => Value::test_string(value),
                "range" => Value::test_list(vec![Value::test_int(start), Value::test_int(end)]),
            })
        })
        .collect();
    Value::test_record(record! {
        "tags" => Value::test_list(tags),
        "data" => Value::test_string(data),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::ExtractorBuilder;

    #[test]
    fn lines_get_tags_with_ranges() {
        let extractor = ExtractorBuilder::default()
            .build()
            .expect("extractor builds");
        let value = tag_line(
            &extractor,
            b"2025-03-15T00-04: yadda yadda yadda".to_vec(),
            Span::test_data(),
        )
        .expect("tagging succeeds");
        assert_eq!(
            value,
            tagged(
                &[("2025-03-15T00-04", 0, 16)],
                "2025-03-15T00-04: yadda yadda yadda"
            )
        );
    }

    #[test]
    fn non_utf8_lines_keep_their_bytes() {
        let extractor = ExtractorBuilder::default()
            .build()
            .expect("extractor builds");
        let value = tag_line(
            &extractor,
            b"\xFF 2025-03-15T00Z".to_vec(),
            Span::test_data(),
        )
        .expect("tagging succeeds");
        let Value::Record { val, .. } = value else {
            panic!("expected a tagged record");
        };
        assert_eq!(
            val.get("data"),
            Some(&Value::test_binary(b"\xFF 2025-03-15T00Z".to_vec()))
        );
    }
}
