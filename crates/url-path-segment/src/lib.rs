//! Turns a caller-supplied value (an issue key, a page id, a workspace slug...)
//! into exactly one URL path segment, for this workspace's CLIs. See root
//! CLAUDE.md's "Shared library: crates/url-path-segment" (#286).

/// A value that can't be one path segment.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("'{value}' can't be part of an API path")]
pub struct InvalidSegment {
    pub value: String,
}

use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};

/// What can't appear raw in one path segment: the path, query and fragment
/// delimiters (`/ ? #`), `%` (so an encoded `%2e%2e` stays literal instead of
/// being normalized like `..`), `\` (treated as `/` by URL parsers), space and
/// the characters `url` itself encodes in a path. Non-ASCII is always encoded.
const SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'/')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

/// Returns `value` encoded as exactly one URL path segment, so it can't reach
/// another endpoint or the query string. `""`, `.` and `..` are refused: URL
/// parsers drop or resolve them, even percent-encoded.
pub fn encode(value: &str) -> Result<String, InvalidSegment> {
    if matches!(value, "" | "." | "..") {
        return Err(InvalidSegment { value: value.to_string() });
    }
    Ok(utf8_percent_encode(value, SEGMENT).to_string())
}

#[cfg(test)]
#[path = "tests/lib_tests.rs"]
mod tests;
