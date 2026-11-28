//! Tagged data, ported from bttf's `tag.rs` (MIT OR Unlicense).
//!
//! bttf's `tag` commands attach datetimes (or spans, or time zones) found in
//! arbitrary data to that data, as JSON lines. Here the same structure is a
//! Nushell record:
//!
//! ```text
//! {tags: [{value: "2025-03-15T10:23:00Z", range: [4, 24]}], data: "at 2025-03-15T10:23:00Z"}
//! ```
//!
//! `range` is the byte range of the tag within `data`, when it came from there.
//! Rows of an ordinary table can be processed the same way with `--columns`: the
//! listed cells play the role of tags, and the results are written back into the
//! row ([`Row`]).
//! On input, `tags` may be missing, and `data` may also be given in bttf's JSON
//! shape (`{text: "..."}` or `{bytes: "..."}`), so `open --raw x.jsonl | from json
//! --objects` works on bttf output.

use std::ops::Range;

use nu_protocol::ast::CellPath;
use nu_protocol::{LabeledError, Record, Span, Value, record};

/// Either a plain value or tagged data carrying zero or more values.
#[derive(Clone, Debug)]
pub enum MaybeTagged<T> {
    /// A value on its own, such as a datetime argument.
    Untagged(T),
    /// Data with values attached to it.
    Tagged(Tagged<T>),
    /// A table row whose `--columns` cells hold the values.
    Row(Row<T>),
}

impl<T> MaybeTagged<T> {
    /// Applies `f` to the plain value, or to every tag value.
    ///
    /// # Errors
    ///
    /// Returns the first error produced by `f`.
    pub fn try_map<U>(
        self,
        mut f: impl FnMut(T) -> Result<U, LabeledError>,
    ) -> Result<MaybeTagged<U>, LabeledError> {
        Ok(match self {
            MaybeTagged::Untagged(value) => MaybeTagged::Untagged(f(value)?),
            MaybeTagged::Tagged(tagged) => MaybeTagged::Tagged(tagged.try_map(f)?),
            MaybeTagged::Row(row) => MaybeTagged::Row(row.try_map(f)?),
        })
    }

    /// Converts to the value dt outputs, using `to_value` for each plain or tag value.
    pub fn into_value(self, span: Span, to_value: impl FnMut(T) -> Value) -> Value {
        match self {
            MaybeTagged::Untagged(value) => {
                // `mut` is needed to call an `FnMut` closure; shadowing makes it so.
                let mut to_value = to_value;
                to_value(value)
            }
            MaybeTagged::Tagged(tagged) => tagged.into_value(span, to_value),
            MaybeTagged::Row(row) => row.into_value(to_value),
        }
    }
}

/// A row of a table (a record) with some of its cells parsed into values.
///
/// Converting a row back to a value writes each cell's (possibly changed) value
/// into the record at its cell path, leaving the other columns alone.
#[derive(Clone, Debug)]
pub struct Row<T> {
    record: Value,
    cells: Vec<(CellPath, Option<T>)>,
}

impl<T> Row<T> {
    /// Parses the cells at `paths` of `record` with `parse`.
    ///
    /// # Errors
    ///
    /// Returns a `LabeledError` if `record` is not a record, a cell path does not
    /// exist in it, or a cell fails to parse.
    pub fn from_value(
        record: Value,
        paths: &[CellPath],
        mut parse: impl FnMut(&Value) -> Result<T, LabeledError>,
    ) -> Result<Row<T>, LabeledError> {
        if !matches!(record, Value::Record { .. }) {
            return Err(crate::datetime::type_error(
                "record (a table row) for --columns",
                &record,
            ));
        }
        let cells = paths
            .iter()
            .map(|path| {
                // `follow_cell_path` returns a `Cow`: borrowed when the cell can be
                // referenced in place, owned when it had to be computed.
                let cell = record
                    .follow_cell_path(&path.members)
                    .map_err(LabeledError::from)?;
                Ok((path.clone(), Some(parse(&cell)?)))
            })
            .collect::<Result<Vec<_>, LabeledError>>()?;
        Ok(Row { record, cells })
    }

    /// The parsed cell values that are still present, in `--columns` order.
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.cells.iter().filter_map(|(_, value)| value.as_ref())
    }

    /// How many cells the row has values for.
    pub fn len(&self) -> usize {
        self.values().count()
    }

    /// Applies `f` to every cell value, or replaces it with null when `f` gives `None`.
    pub fn update(&mut self, mut f: impl FnMut(&T) -> Option<T>) {
        for (_, value) in &mut self.cells {
            *value = value.as_ref().and_then(&mut f);
        }
    }

    /// Forgets the parsed cells, so the row is output exactly as it came in.
    /// Filtering and sorting commands use this.
    pub fn unchanged(self) -> Row<T> {
        Row {
            record: self.record,
            cells: Vec::new(),
        }
    }

    /// Applies `f` to every cell value.
    ///
    /// # Errors
    ///
    /// Returns the first error produced by `f`.
    fn try_map<U>(
        self,
        mut f: impl FnMut(T) -> Result<U, LabeledError>,
    ) -> Result<Row<U>, LabeledError> {
        let cells = self
            .cells
            .into_iter()
            .map(|(path, value)| Ok((path, value.map(&mut f).transpose()?)))
            .collect::<Result<Vec<_>, LabeledError>>()?;
        Ok(Row {
            record: self.record,
            cells,
        })
    }

    /// Writes the cell values back into the record and returns it.
    fn into_value(self, mut to_value: impl FnMut(T) -> Value) -> Value {
        let mut record = self.record;
        let span = record.span();
        for (path, value) in self.cells {
            let new_value = value.map_or_else(|| Value::nothing(span), &mut to_value);
            // The path was read successfully when the row was parsed, so writing to
            // it cannot fail; if it somehow does, the cell keeps its old value.
            let _ = record.update_data_at_cell_path(&path.members, new_value);
        }
        record
    }
}

/// The original data a tag was extracted from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    /// Valid UTF-8 text.
    Text(String),
    /// Arbitrary bytes that are not valid UTF-8.
    Bytes(Vec<u8>),
}

impl Data {
    /// Builds data from bytes, as text when they are valid UTF-8.
    pub fn from_bytes(bytes: Vec<u8>) -> Data {
        match String::from_utf8(bytes) {
            Ok(text) => Data::Text(text),
            Err(error) => Data::Bytes(error.into_bytes()),
        }
    }

    /// The raw bytes of the data.
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Data::Text(text) => text.as_bytes(),
            Data::Bytes(bytes) => bytes,
        }
    }

    /// Converts to a Nushell string (text) or binary (bytes) value.
    pub fn to_value(&self, span: Span) -> Value {
        match self {
            Data::Text(text) => Value::string(text.clone(), span),
            Data::Bytes(bytes) => Value::binary(bytes.clone(), span),
        }
    }

    /// Reads data from a string, binary, or bttf's `{text}` / `{bytes}` record.
    fn from_value(value: &Value) -> Result<Data, LabeledError> {
        match value {
            Value::String { val, .. } => Ok(Data::Text(val.clone())),
            Value::Binary { val, .. } => Ok(Data::Bytes(val.to_vec())),
            Value::Record { val, .. } => {
                if let Some(Value::String { val: text, .. }) = val.get("text") {
                    Ok(Data::Text(text.clone()))
                } else if let Some(Value::String { val: escaped, .. }) = val.get("bytes") {
                    Ok(Data::from_bytes(unescape_bytes(escaped)))
                } else {
                    Err(
                        LabeledError::new("Tagged data record must have a `text` or `bytes` field")
                            .with_label("invalid tagged data", value.span()),
                    )
                }
            }
            other => Err(crate::datetime::type_error(
                "string or binary for `data`",
                other,
            )),
        }
    }
}

/// Data with tags attached.
#[derive(Clone, Debug)]
pub struct Tagged<T> {
    tags: Vec<Tag<T>>,
    data: Data,
}

impl<T> Tagged<T> {
    /// Creates tagged data with no tags yet.
    pub fn new(data: Data) -> Tagged<T> {
        Tagged {
            tags: Vec::new(),
            data,
        }
    }

    /// Adds a tag, returning the updated tagged data (builder style).
    pub fn tag(mut self, tag: Tag<T>) -> Tagged<T> {
        self.tags.push(tag);
        self
    }

    /// The tags, in order.
    pub fn tags(&self) -> &[Tag<T>] {
        &self.tags
    }

    /// Splits into tags and data, for consumers such as `dt untag`.
    pub fn into_parts(self) -> (Vec<Tag<T>>, Data) {
        (self.tags, self.data)
    }

    /// Applies `f` to every tag value, keeping ranges.
    ///
    /// # Errors
    ///
    /// Returns the first error produced by `f`.
    pub fn try_map<U>(
        self,
        mut f: impl FnMut(T) -> Result<U, LabeledError>,
    ) -> Result<Tagged<U>, LabeledError> {
        let tags = self
            .tags
            .into_iter()
            .map(|tag| tag.try_map(&mut f))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Tagged {
            tags,
            data: self.data,
        })
    }

    /// Keeps only the tags whose value satisfies `predicate`, which may also
    /// replace the value in place.
    pub fn retain(&mut self, mut predicate: impl FnMut(&mut T) -> bool) {
        self.tags.retain_mut(|tag| predicate(&mut tag.value));
    }

    /// Converts to a `{tags: [...], data: ...}` record.
    pub fn into_value(self, span: Span, mut to_value: impl FnMut(T) -> Value) -> Value {
        let tags = self
            .tags
            .into_iter()
            .map(|tag| {
                let mut tag_record = record! { "value" => to_value(tag.value) };
                if let Some(range) = tag.range {
                    let bound =
                        |offset: usize| Value::int(i64::try_from(offset).unwrap_or(i64::MAX), span);
                    tag_record.push(
                        "range",
                        Value::list(vec![bound(range.start), bound(range.end)], span),
                    );
                }
                Value::record(tag_record, span)
            })
            .collect();
        Value::record(
            record! {
                "tags" => Value::list(tags, span),
                "data" => self.data.to_value(span),
            },
            span,
        )
    }

    /// Reads tagged data from a record, parsing each tag value with `parse`.
    ///
    /// # Errors
    ///
    /// Returns a `LabeledError` if the record does not have the tagged data shape
    /// or a tag value fails to parse.
    pub fn from_record(
        record: &Record,
        span: Span,
        mut parse: impl FnMut(&Value) -> Result<T, LabeledError>,
    ) -> Result<Tagged<T>, LabeledError> {
        let data = record.get("data").ok_or_else(|| {
            LabeledError::new("Tagged data must be a record with a `data` field")
                .with_label("missing `data`", span)
        })?;
        let mut tagged = Tagged::new(Data::from_value(data)?);
        let tags = match record.get("tags") {
            None | Some(Value::Nothing { .. }) => return Ok(tagged),
            Some(Value::List { vals, .. }) => vals,
            Some(other) => return Err(crate::datetime::type_error("list of tags", other)),
        };
        for tag in tags {
            let Value::Record {
                val: tag_record, ..
            } = tag
            else {
                return Err(crate::datetime::type_error("tag record", tag));
            };
            let value = tag_record.get("value").ok_or_else(|| {
                LabeledError::new("Each tag must have a `value` field")
                    .with_label("missing `value`", tag.span())
            })?;
            let mut parsed = Tag::new(parse(value)?);
            if let Some(range) = tag_record.get("range") {
                parsed = parsed.with_range(parse_range(range)?);
            }
            tagged = tagged.tag(parsed);
        }
        Ok(tagged)
    }
}

/// One value attached to tagged data, with its byte range in the data if known.
#[derive(Clone, Debug)]
pub struct Tag<T> {
    value: T,
    range: Option<Range<usize>>,
}

impl<T> Tag<T> {
    /// Creates a tag without a range.
    pub fn new(value: T) -> Tag<T> {
        Tag { value, range: None }
    }

    /// Sets the byte range of the tag within its data.
    pub fn with_range(self, range: Range<usize>) -> Tag<T> {
        Tag {
            range: Some(range),
            ..self
        }
    }

    /// The tag's value.
    pub fn value(&self) -> &T {
        &self.value
    }

    /// The tag's byte range within its data, if known.
    pub fn range(&self) -> Option<Range<usize>> {
        self.range.clone()
    }

    /// Applies `f` to the value, keeping the range.
    fn try_map<U>(
        self,
        f: impl FnOnce(T) -> Result<U, LabeledError>,
    ) -> Result<Tag<U>, LabeledError> {
        Ok(Tag {
            value: f(self.value)?,
            range: self.range,
        })
    }
}

/// Converts JSON (such as one line of bttf's tagged data) to the equivalent
/// Nushell value.
pub fn json_to_value(json: serde_json::Value, span: Span) -> Value {
    match json {
        serde_json::Value::Null => Value::nothing(span),
        serde_json::Value::Bool(flag) => Value::bool(flag, span),
        serde_json::Value::Number(number) => match number.as_i64() {
            Some(int) => Value::int(int, span),
            None => Value::float(number.as_f64().unwrap_or(f64::NAN), span),
        },
        serde_json::Value::String(text) => Value::string(text, span),
        serde_json::Value::Array(items) => Value::list(
            items
                .into_iter()
                .map(|item| json_to_value(item, span))
                .collect(),
            span,
        ),
        serde_json::Value::Object(fields) => Value::record(
            fields
                .into_iter()
                .map(|(name, field)| (name, json_to_value(field, span)))
                .collect(),
            span,
        ),
    }
}

/// Parses a `[start, end]` byte range.
fn parse_range(value: &Value) -> Result<Range<usize>, LabeledError> {
    let invalid = || {
        LabeledError::new("A tag range must be a list of two non-negative integers [start, end]")
            .with_label("invalid range", value.span())
    };
    let Value::List { vals, .. } = value else {
        return Err(invalid());
    };
    let bound = |value: &Value| match value {
        Value::Int { val, .. } => usize::try_from(*val).ok(),
        _ => None,
    };
    match vals.as_slice() {
        [start, end] => match (bound(start), bound(end)) {
            (Some(start), Some(end)) if start <= end => Ok(start..end),
            _ => Err(invalid()),
        },
        _ => Err(invalid()),
    }
}

/// Reverses bstr's `escape_bytes` (used by bttf for non-UTF-8 data): `\xNN`,
/// `\0`, `\t`, `\n`, `\r`, `\\`, `\'` and `\"` escapes; everything else is literal.
fn unescape_bytes(escaped: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(escaped.len());
    let mut chars = escaped.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let mut buffer = [0; 4];
            bytes.extend_from_slice(c.encode_utf8(&mut buffer).as_bytes());
            continue;
        }
        match chars.next() {
            Some('0') => bytes.push(0),
            Some('t') => bytes.push(b'\t'),
            Some('n') => bytes.push(b'\n'),
            Some('r') => bytes.push(b'\r'),
            Some('x') => {
                let hex: String = chars.by_ref().take(2).collect();
                match u8::from_str_radix(&hex, 16) {
                    Ok(byte) => bytes.push(byte),
                    Err(_) => bytes.extend_from_slice(format!("\\x{hex}").as_bytes()),
                }
            }
            Some(other) => {
                let mut buffer = [0; 4];
                bytes.extend_from_slice(other.encode_utf8(&mut buffer).as_bytes());
            }
            None => bytes.push(b'\\'),
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_string(value: &Value) -> Result<String, LabeledError> {
        Ok(value.as_str().map_err(LabeledError::from)?.to_string())
    }

    #[test]
    fn records_round_trip() {
        let span = Span::test_data();
        let input = Value::test_record(record! {
            "tags" => Value::test_list(vec![Value::test_record(record! {
                "value" => Value::test_string("2025-03-15T10:23:00Z"),
                "range" => Value::test_list(vec![Value::test_int(3), Value::test_int(23)]),
            })]),
            "data" => Value::test_string("at 2025-03-15T10:23:00Z"),
        });
        let Value::Record { val, .. } = &input else {
            unreachable!("test input is a record");
        };
        let tagged = Tagged::from_record(val, span, parse_string).expect("valid tagged data");
        assert_eq!(tagged.tags()[0].range(), Some(3..23));
        assert_eq!(tagged.into_value(span, Value::test_string), input);
    }

    #[test]
    fn bttf_json_shapes_are_accepted() {
        let span = Span::test_data();
        let text = record! { "data" => Value::test_record(record! { "text" => Value::test_string("hi") }) };
        let tagged = Tagged::from_record(&text, span, parse_string).expect("text data");
        assert!(tagged.tags().is_empty());
        assert_eq!(tagged.into_parts().1, Data::Text("hi".to_string()));

        let bytes = record! { "data" => Value::test_record(record! { "bytes" => Value::test_string("a\\xFFb\\n") }) };
        let tagged = Tagged::from_record(&bytes, span, parse_string).expect("bytes data");
        assert_eq!(
            tagged.into_parts().1,
            Data::Bytes(vec![b'a', 0xFF, b'b', b'\n'])
        );
    }

    fn path(members: &[&str]) -> CellPath {
        use nu_protocol::ast::PathMember;
        use nu_protocol::casing::Casing;
        CellPath {
            members: members
                .iter()
                .map(|member| PathMember::test_string(*member, false, Casing::Sensitive))
                .collect(),
        }
    }

    #[test]
    fn rows_parse_listed_cells_and_write_them_back() {
        let record = Value::test_record(record! {
            "a" => Value::test_string("1"),
            "nested" => Value::test_record(record! { "b" => Value::test_string("2") }),
            "other" => Value::test_string("untouched"),
        });
        let row = Row::from_value(
            record,
            &[path(&["a"]), path(&["nested", "b"])],
            parse_string,
        )
        .expect("both cells exist");
        assert_eq!(row.values().cloned().collect::<Vec<_>>(), ["1", "2"]);
        assert_eq!(row.len(), 2);

        let mapped = row
            .try_map(|value| Ok(format!("<{value}>")))
            .expect("mapping succeeds")
            .into_value(Value::test_string);
        assert_eq!(
            mapped,
            Value::test_record(record! {
                "a" => Value::test_string("<1>"),
                "nested" => Value::test_record(record! { "b" => Value::test_string("<2>") }),
                "other" => Value::test_string("untouched"),
            })
        );
    }

    #[test]
    fn row_updates_null_missing_values_and_unchanged_keeps_the_record() {
        let record = Value::test_record(record! {
            "a" => Value::test_string("keep"),
            "b" => Value::test_string("drop"),
        });
        let mut row = Row::from_value(record.clone(), &[path(&["a"]), path(&["b"])], parse_string)
            .expect("cells exist");
        row.update(|value| (value == "keep").then(|| value.to_uppercase()));
        assert_eq!(row.len(), 1);
        assert_eq!(
            row.clone().into_value(Value::test_string),
            Value::test_record(record! {
                "a" => Value::test_string("KEEP"),
                "b" => Value::test_nothing(),
            })
        );
        assert_eq!(row.unchanged().into_value(Value::test_string), record);
    }

    #[test]
    fn rows_reject_missing_columns_and_non_records() {
        let record = Value::test_record(record! { "a" => Value::test_string("1") });
        assert!(Row::from_value(record, &[path(&["missing"])], parse_string).is_err());
        assert!(Row::from_value(Value::test_string("x"), &[path(&["a"])], parse_string).is_err());
    }

    #[test]
    fn malformed_ranges_are_rejected() {
        let span = Span::test_data();
        let record = record! {
            "tags" => Value::test_list(vec![Value::test_record(record! {
                "value" => Value::test_string("x"),
                "range" => Value::test_list(vec![Value::test_int(5), Value::test_int(2)]),
            })]),
            "data" => Value::test_string("data"),
        };
        assert!(Tagged::from_record(&record, span, parse_string).is_err());
    }
}
