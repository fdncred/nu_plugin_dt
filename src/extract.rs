//! Finding tags in data with regexes, ported from bttf's `extract.rs` (MIT OR Unlicense).
//!
//! `dt tag-lines` and `dt tag-files` search data with user patterns
//! (`-e/--regex`) and/or built-in patterns (`--auto datetime|timezone`). All
//! patterns are compiled into one multi-pattern regex, so a single pass finds
//! the leftmost match of any of them; user patterns come first, so they win
//! ties. Matches of built-in datetime patterns are validated by actually
//! parsing them, which drops false positives such as `2025-13-45T99Z`.

use std::ops::Range;
use std::sync::LazyLock;

use jiff::fmt::{rfc2822, temporal};
use nu_plugin::EvaluatedCall;
use nu_protocol::{LabeledError, Signature, Span, SyntaxShape, Value};
use regex_automata::PatternID;
use regex_automata::meta::{self, Regex};
use regex_syntax::hir::Hir;

use crate::flags;

/// Values of `--auto` offered as completions.
pub const AUTO_KINDS: &[&str] = &["datetime", "timezone", "none"];

/// Name of the capture group whose match is used as the tag instead of the whole match.
const TAG_GROUP: &str = "tag";

/// Checks that a match of a pattern really is a tag.
///
/// A plain `fn` pointer (not a closure) suffices, since validators capture nothing.
type Validator = fn(&[u8]) -> bool;

/// Which built-in patterns to search for (`--auto`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auto {
    /// No built-in patterns.
    None,
    /// RFC 9557, RFC 3339, RFC 9110 and RFC 2822 datetimes.
    DateTime,
    /// IANA time zone identifiers known to the time zone database.
    TimeZone,
}

// Implementing `FromStr` is what makes `"datetime".parse::<Auto>()` work.
impl std::str::FromStr for Auto {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> anyhow::Result<Auto> {
        match s {
            "none" => Ok(Auto::None),
            "datetime" => Ok(Auto::DateTime),
            "timezone" => Ok(Auto::TimeZone),
            unknown => anyhow::bail!("unknown automatic extractor name `{unknown}`"),
        }
    }
}

/// A compiled searcher that finds tags in a haystack.
#[derive(Clone, Debug)]
pub struct Extractor {
    regex: Regex,
    /// One validator per pattern, indexed by pattern ID.
    validators: Vec<Validator>,
    /// The capture group index holding the tag, per pattern (0 is the whole match).
    tag_groups: Vec<usize>,
    /// Whether any pattern has a `tag` group, which requires the slower capture search.
    needs_captures: bool,
    all: bool,
}

impl Extractor {
    /// Returns the byte ranges of the tags found in `haystack`, leftmost first.
    ///
    /// Only the first valid tag is returned unless the extractor was built with
    /// `all`. The returned iterator borrows both `self` and `haystack` (the `'a`
    /// lifetime ties them together).
    pub fn find_iter<'a>(&'a self, haystack: &'a [u8]) -> impl Iterator<Item = Range<usize>> + 'a {
        let matches = if self.needs_captures {
            Matches::Captures {
                iter: self.regex.captures_iter(haystack),
                tag_groups: &self.tag_groups,
            }
        } else {
            Matches::Whole(self.regex.find_iter(haystack))
        };
        matches
            .filter(move |(pattern, range)| {
                self.validators
                    .get(pattern.as_usize())
                    .is_some_and(|validate| validate(&haystack[range.clone()]))
            })
            .map(|(_, range)| range)
            .take(if self.all { usize::MAX } else { 1 })
    }
}

/// The matches of an [`Extractor`]'s regex, as (pattern, tag range) pairs.
///
/// Searching for whole matches is cheaper than searching for capture groups, so
/// captures are only computed when some pattern names a `tag` group.
enum Matches<'r, 'h> {
    Whole(meta::FindMatches<'r, 'h>),
    Captures {
        iter: meta::CapturesMatches<'r, 'h>,
        tag_groups: &'r [usize],
    },
}

impl Iterator for Matches<'_, '_> {
    type Item = (PatternID, Range<usize>);

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Matches::Whole(iter) => iter.next().map(|found| (found.pattern(), found.range())),
            Matches::Captures { iter, tag_groups } => loop {
                // `?` on an `Option` returns `None` from `next` when the search is done.
                let captures = iter.next()?;
                let Some(pattern) = captures.pattern() else {
                    continue;
                };
                // A `tag` group that did not take part in the match (e.g. in
                // `(?<tag>a)|b` matching `b`) yields no tag, as in bttf.
                let group = tag_groups.get(pattern.as_usize()).copied().unwrap_or(0);
                if let Some(span) = captures.get_group(group) {
                    return Some((pattern, span.range()));
                }
            },
        }
    }
}

/// Collects the extraction settings and compiles them into an [`Extractor`].
#[derive(Clone, Debug, Default)]
pub struct ExtractorBuilder {
    auto: Option<Auto>,
    patterns: Vec<Hir>,
    all: bool,
}

impl ExtractorBuilder {
    /// Sets which built-in patterns to use.
    ///
    /// When unset, this defaults to [`Auto::DateTime`] if no user patterns were
    /// added and to [`Auto::None`] otherwise.
    pub fn auto(mut self, auto: Auto) -> ExtractorBuilder {
        self.auto = Some(auto);
        self
    }

    /// Adds a user pattern. A capture group named `tag` selects the tag text
    /// within the match.
    ///
    /// # Errors
    ///
    /// Returns an error if `pattern` is not a valid regex.
    pub fn pattern(mut self, pattern: &str) -> anyhow::Result<ExtractorBuilder> {
        self.patterns
            .push(regex_syntax::Parser::new().parse(pattern)?);
        Ok(self)
    }

    /// Sets whether to return every tag rather than only the first one.
    pub fn all(mut self, all: bool) -> ExtractorBuilder {
        self.all = all;
        self
    }

    /// Compiles the patterns into an extractor.
    ///
    /// # Errors
    ///
    /// Returns an error if the combined regex cannot be built (e.g. it is too big).
    pub fn build(&self) -> anyhow::Result<Extractor> {
        let mut patterns: Vec<&Hir> = self.patterns.iter().collect();
        let mut validators: Vec<Validator> = vec![accept; patterns.len()];
        // Built-in patterns go after the user's, so leftmost-first matching
        // prefers the user's patterns when both match at the same position.
        match self.effective_auto() {
            Auto::None => {}
            Auto::DateTime => {
                for (hir, validator) in AUTO_DATE_TIME.iter() {
                    patterns.push(hir);
                    validators.push(*validator);
                }
            }
            Auto::TimeZone => {
                patterns.push(&AUTO_TIME_ZONE);
                validators.push(accept);
            }
        }
        let regex = Regex::builder()
            // bttf measured datetime patterns to search ~10% faster without
            // prefilters, which mostly end up as a `[0-9]` false-positive factory.
            .configure(Regex::config().auto_prefilter(false))
            .build_many_from_hir(&patterns)?;
        let tag_groups: Vec<usize> = (0..regex.pattern_len())
            .map(|index| {
                PatternID::new(index)
                    .ok()
                    .and_then(|pattern| regex.group_info().to_index(pattern, TAG_GROUP))
                    .unwrap_or(0)
            })
            .collect();
        let needs_captures = tag_groups.iter().any(|&group| group != 0);
        Ok(Extractor {
            regex,
            validators,
            tag_groups,
            needs_captures,
            all: self.all,
        })
    }

    fn effective_auto(&self) -> Auto {
        self.auto.unwrap_or(if self.patterns.is_empty() {
            Auto::DateTime
        } else {
            Auto::None
        })
    }
}

/// Adds the extraction flags shared by `dt tag-lines` and `dt tag-files`.
pub fn add_flags(signature: Signature) -> Signature {
    let pattern_shape = || {
        SyntaxShape::OneOf(vec![
            SyntaxShape::String,
            SyntaxShape::List(Box::new(SyntaxShape::String)),
        ])
    };
    signature
        .named(
            "regex",
            pattern_shape(),
            "A pattern (or list of patterns) for extracting tags; a capture group named `tag` \
             selects the tag within each match (repeatable)",
            Some('e'),
        )
        .named("regexp", pattern_shape(), "An alias for --regex", None)
        .param(flags::completed_flag(
            "auto",
            None,
            SyntaxShape::String,
            "Built-in tags to extract: `datetime` (the default without --regex), `timezone` or \
             `none` (the default with --regex)",
            AUTO_KINDS,
        ))
        .switch(
            "all",
            "Extract every matching tag instead of only the first one",
            None,
        )
}

/// Builds the extractor described by a call's `-e/--regex`, `--regexp`,
/// `--auto` and `--all` flags.
///
/// Patterns keep the order they were given in, across both pattern flags and
/// repeated flags, since earlier patterns take priority.
///
/// # Errors
///
/// Returns a `LabeledError` if a pattern or `--auto` value is invalid.
pub fn from_call(call: &EvaluatedCall) -> Result<Extractor, LabeledError> {
    let mut builder = ExtractorBuilder::default();
    // `call.named` holds the flags in the order they were written.
    for (name, value) in &call.named {
        if name.item != "regex" && name.item != "regexp" {
            continue;
        }
        let Some(value) = value else { continue };
        for pattern in pattern_values(value)? {
            builder = builder.pattern(&pattern.item).map_err(|e| {
                LabeledError::new(format!("-e/--regex: {e}"))
                    .with_label("invalid regex", pattern.span)
            })?;
        }
    }
    if let Some(auto) = flags::parsed_flag(call, "auto", |name| name.parse::<Auto>())? {
        builder = builder.auto(auto);
    }
    builder = builder.all(call.has_flag("all")?);
    builder.build().map_err(|e| {
        LabeledError::new(format!("Failed to build the tag extractor: {e:#}"))
            .with_label("while compiling these patterns", call.head)
    })
}

/// Reads one pattern or a list of patterns, with the span of each.
fn pattern_values(value: &Value) -> Result<Vec<nu_protocol::Spanned<String>>, LabeledError> {
    let spanned = |text: &str, span: Span| nu_protocol::Spanned {
        item: text.to_string(),
        span,
    };
    match value {
        Value::String { val, .. } => Ok(vec![spanned(val, value.span())]),
        Value::List { vals, .. } => vals
            .iter()
            .map(|item| match item {
                Value::String { val, .. } => Ok(spanned(val, item.span())),
                other => Err(crate::datetime::type_error("regex string", other)),
            })
            .collect(),
        other => Err(crate::datetime::type_error(
            "regex string or list of strings",
            other,
        )),
    }
}

/// IANA time zone names as one alternation, longest names first so that
/// leftmost-first matching behaves like leftmost-longest.
///
/// `LazyLock` builds this on first use and then keeps it for the life of the
/// plugin process, so later calls skip the parse.
static AUTO_TIME_ZONE: LazyLock<Hir> = LazyLock::new(|| {
    let mut names: Vec<&str> = crate::timezone::available()
        .iter()
        .map(String::as_str)
        .collect();
    // `Reverse` flips the sort order, so the longest names come first.
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    let pattern = names
        .iter()
        .map(|name| regex_syntax::escape(name))
        .collect::<Vec<String>>()
        .join("|");
    regex_syntax::Parser::new()
        .parse(&pattern)
        .expect("escaped time zone names always form a valid regex")
});

/// The built-in datetime patterns with their validators, parsed once.
static AUTO_DATE_TIME: LazyLock<Vec<(Hir, Validator)>> = LazyLock::new(|| {
    AUTO_DATE_TIME_PATTERNS
        .iter()
        .map(|&(pattern, validator)| {
            let hir = regex_syntax::Parser::new()
                .parse(pattern)
                .expect("built-in datetime patterns are valid regexes");
            (hir, validator)
        })
        .collect()
});

/// Patterns for well specified datetime formats only, so that a match is very
/// likely a real datetime. False positives are filtered by the validators.
const AUTO_DATE_TIME_PATTERNS: &[(&str, Validator)] = &[
    // RFC 9557, e.g. 2025-11-05T16:13:00.123456789-04:00[America/New_York]
    (
        r"(?x)
        [0-9]{4}-?[0-9]{2}-?[0-9]{2}
        (?:T|\x20)
        [0-9]{2}(:?[0-9]{2}(:?[0-9]{2})?)?(?:[.,][0-9]{1,9})?
        (?:Z|[-+][0-9]{2}(:?[0-9]{2})?)?
        \[[^\]]+\]
        ",
        validate_rfc9557,
    ),
    // RFC 3339, e.g. 2025-11-05T16:13:00.123456789Z
    (
        r"(?x)
        [0-9]{4}-?[0-9]{2}-?[0-9]{2}
        (?:T|\x20)
        [0-9]{2}(:?[0-9]{2}(:?[0-9]{2})?)?(?:[.,][0-9]{1,9})?
        (?:Z|[-+][0-9]{2}(:?[0-9]{2})?)
        ",
        validate_rfc3339,
    ),
    // RFC 9110, e.g. Tue, 04 Mar 2025 20:12:47 GMT
    (
        r"(?x)
        (?:Sun|Mon|Tue|Wed|Thu|Fri|Sat),
        \x20
        [0-9]{2}
        \x20
        (?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)
        \x20
        [0-9]{4}
        \x20
        [0-9]{2}:[0-9]{2}:[0-9]{2}
        \x20
        GMT
        ",
        validate_rfc2822,
    ),
    // RFC 2822, e.g. Sat, 13 Jul 2024 15:09:59 -0400
    (
        r"(?x)
        (?:(?:Sun|Mon|Tue|Wed|Thu|Fri|Sat),\x20)?
        [0-9]{1,2}
        \x20
        (?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)
        \x20
        [0-9]{4}
        \x20
        [0-9]{2}:[0-9]{2}:[0-9]{2}
        \x20
        (?:
            (?:[-+][0-9]{4})
            |
            (?:UT|GMT|EST|EDT|CST|CDT|MST|MDT|PST|PDT)
        )
        ",
        validate_rfc2822,
    ),
];

static TEMPORAL_PARSER: temporal::DateTimeParser = temporal::DateTimeParser::new();
static RFC2822_PARSER: rfc2822::DateTimeParser = rfc2822::DateTimeParser::new();

/// Accepts every match: user patterns and time zone names are not validated.
fn accept(_bytes: &[u8]) -> bool {
    true
}

fn validate_rfc9557(bytes: &[u8]) -> bool {
    TEMPORAL_PARSER.parse_zoned_datetime(bytes).is_ok()
}

fn validate_rfc3339(bytes: &[u8]) -> bool {
    TEMPORAL_PARSER.parse_timestamp(bytes).is_ok()
}

/// Also validates RFC 9110 datetimes, which are a subset of RFC 2822.
fn validate_rfc2822(bytes: &[u8]) -> bool {
    RFC2822_PARSER.parse_zoned_datetime(bytes).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(builder: ExtractorBuilder, haystack: &str) -> Vec<(String, Range<usize>)> {
        let extractor = builder.build().expect("extractor should build");
        extractor
            .find_iter(haystack.as_bytes())
            .map(|range| (haystack[range.clone()].to_string(), range))
            .collect()
    }

    #[test]
    fn auto_datetime_is_the_default_and_finds_the_first_tag() {
        let found = tags(
            ExtractorBuilder::default(),
            "2025-03-15T00-04 yadda 2025-10-08T17:54Z",
        );
        assert_eq!(found, vec![("2025-03-15T00-04".to_string(), 0..16)]);
    }

    #[test]
    fn all_finds_every_tag() {
        let found = tags(
            ExtractorBuilder::default().all(true),
            "2025-03-15T00-04 yadda 2025-10-08T17:54Z",
        );
        assert_eq!(
            found,
            vec![
                ("2025-03-15T00-04".to_string(), 0..16),
                ("2025-10-08T17:54Z".to_string(), 23..40),
            ]
        );
    }

    #[test]
    fn every_builtin_datetime_format_is_recognized() {
        let haystack = "a 2025-11-05T16:13:00-05:00[America/New_York] b 2025-11-05T16:13:00.5Z \
                        c Tue, 04 Mar 2025 20:12:47 GMT d Sat, 13 Jul 2024 15:09:59 -0400";
        let found: Vec<String> = tags(ExtractorBuilder::default().all(true), haystack)
            .into_iter()
            .map(|(tag, _)| tag)
            .collect();
        assert_eq!(
            found,
            vec![
                "2025-11-05T16:13:00-05:00[America/New_York]",
                "2025-11-05T16:13:00.5Z",
                "Tue, 04 Mar 2025 20:12:47 GMT",
                "Sat, 13 Jul 2024 15:09:59 -0400",
            ]
        );
    }

    #[test]
    fn invalid_datetimes_are_skipped_by_validation() {
        let found = tags(
            ExtractorBuilder::default(),
            "2025-13-45T99Z then 2025-03-15T00Z",
        );
        assert_eq!(found, vec![("2025-03-15T00Z".to_string(), 20..34)]);
        // 2025-03-04 was a Tuesday, so the RFC 2822 parser rejects this.
        assert!(tags(ExtractorBuilder::default(), "Fri, 04 Mar 2025 20:12:47 GMT").is_empty());
    }

    #[test]
    fn explicit_regex_disables_auto_unless_requested() {
        let haystack = "2025-03-15T00-04 03/15/2025";
        let pattern = r"[0-9]{2}/[0-9]{2}/[0-9]{4}";
        let user_only = ExtractorBuilder::default()
            .pattern(pattern)
            .expect("valid pattern");
        assert_eq!(
            tags(user_only, haystack),
            vec![("03/15/2025".to_string(), 17..27)]
        );
        let with_auto = ExtractorBuilder::default()
            .pattern(pattern)
            .expect("valid pattern")
            .auto(Auto::DateTime);
        assert_eq!(
            tags(with_auto, haystack),
            vec![("2025-03-15T00-04".to_string(), 0..16)]
        );
    }

    #[test]
    fn tag_group_selects_part_of_the_match() {
        let builder = ExtractorBuilder::default()
            .pattern(r"(?<tag>\S+ [0-9]{1,2}, [0-9]{4}):")
            .expect("valid pattern");
        assert_eq!(
            tags(builder, "July 2, 1995: I did something."),
            vec![("July 2, 1995".to_string(), 0..12)]
        );
        let builder = ExtractorBuilder::default()
            .pattern(r"date: (?<tag>[0-9]{2}/[0-9]{2}/[0-9]{4})")
            .expect("valid pattern");
        assert_eq!(
            tags(builder, "date: 03/15/2025\nSome text about 12/01/2024.\n"),
            vec![("03/15/2025".to_string(), 6..16)]
        );
    }

    #[test]
    fn auto_none_without_patterns_finds_nothing() {
        assert!(
            tags(
                ExtractorBuilder::default().auto(Auto::None),
                "2025-03-15T00-04"
            )
            .is_empty()
        );
    }

    #[test]
    fn time_zones_are_found_with_auto_timezone() {
        let found: Vec<String> = tags(
            ExtractorBuilder::default().auto(Auto::TimeZone).all(true),
            "America/New_York Pacific/Honolulu Antarctica/Troll Asia/Jerusalem",
        )
        .into_iter()
        .map(|(tag, _)| tag)
        .collect();
        assert_eq!(
            found,
            vec![
                "America/New_York",
                "Pacific/Honolulu",
                "Antarctica/Troll",
                "Asia/Jerusalem"
            ]
        );
    }

    #[test]
    fn non_utf8_haystacks_are_searched() {
        let extractor = ExtractorBuilder::default()
            .build()
            .expect("extractor should build");
        let haystack = b"\xFF2025-03-15T00-04\xFF";
        let found: Vec<Range<usize>> = extractor.find_iter(haystack).collect();
        assert_eq!(found, vec![1..17]);
    }

    #[test]
    fn auto_names_parse_and_bad_patterns_are_rejected() {
        for name in AUTO_KINDS {
            assert!(name.parse::<Auto>().is_ok(), "{name} should parse");
        }
        assert!("dates".parse::<Auto>().is_err());
        assert!(ExtractorBuilder::default().pattern("(unclosed").is_err());
    }
}
