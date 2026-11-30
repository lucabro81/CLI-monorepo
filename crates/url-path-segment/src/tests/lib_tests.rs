#![allow(clippy::unwrap_used, clippy::expect_used)]
// Regression tests for #286: caller values were put into API paths raw, so
// `../../KAN-2` reached another endpoint (DELETE /issue/KAN-2) and `?` moved
// the rest of the path into the query.

use super::{encode, encode_query_value, InvalidSegment};

#[test]
fn a_plain_key_or_id_is_unchanged() {
    for value in ["KAN-1", "35660", "my-repo_slug.v2", "AbC~123"] {
        assert_eq!(encode(value).unwrap(), value);
    }
}

#[test]
fn slashes_become_part_of_the_segment() {
    assert_eq!(encode("../../KAN-2").unwrap(), "..%2F..%2FKAN-2");
    assert_eq!(encode("a/b").unwrap(), "a%2Fb");
}

#[test]
fn query_and_fragment_delimiters_are_encoded() {
    assert_eq!(encode("KAN-1?x=1").unwrap(), "KAN-1%3Fx=1");
    assert_eq!(encode("a#b").unwrap(), "a%23b");
}

#[test]
fn percent_is_encoded_so_an_encoded_dot_segment_stays_literal() {
    // url normalizes %2e%2e like ".." — encoding % keeps it a plain value.
    assert_eq!(encode("%2e%2e").unwrap(), "%252e%252e");
}

#[test]
fn space_backslash_and_non_ascii_are_encoded() {
    assert_eq!(encode("a b").unwrap(), "a%20b");
    assert_eq!(encode(r"a\b").unwrap(), "a%5Cb");
    assert_eq!(encode("pàgina").unwrap(), "p%C3%A0gina");
}

#[test]
fn empty_dot_and_dot_dot_are_refused() {
    // url drops "." and ".." segments even when pushed one by one.
    for value in ["", ".", ".."] {
        assert_eq!(encode(value), Err(InvalidSegment { value: value.to_string() }));
    }
}

#[test]
fn the_error_names_the_value() {
    assert_eq!(
        InvalidSegment { value: "..".to_string() }.to_string(),
        "'..' can't be part of an API path (empty, '.' and '..' are refused): check the id or key you passed"
    );
}

#[test]
fn a_query_value_keeps_only_unreserved_characters() {
    assert_eq!(encode_query_value("OPEN"), "OPEN");
    assert_eq!(encode_query_value("src/main-v2_x.rs~"), "src%2Fmain-v2_x.rs~");
}

#[test]
fn a_query_value_cannot_add_parameters_or_cut_the_url() {
    assert_eq!(encode_query_value("OPEN&page=9"), "OPEN%26page%3D9");
    assert_eq!(encode_query_value("a#b?c d+e%"), "a%23b%3Fc%20d%2Be%25");
}
