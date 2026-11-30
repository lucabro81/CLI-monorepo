#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{
    apply_stale_filter, build_browse_url, build_issue_link_body, expand_mentions_in_content,
    check_single_link_type, link_description, validate_link_id, parse_body_segments, parse_link_flag,
    resolve_link_type, validate_assign_target, BodySegment, LinkType,
};
use crate::error::CliError;
use serde_json::json;

#[test]
fn apply_stale_filter_returns_jql_unchanged_when_stale_days_is_none() {
    assert_eq!(apply_stale_filter("project=KAN", None), "project=KAN");
}

#[test]
fn apply_stale_filter_appends_clause_when_no_order_by() {
    assert_eq!(
        apply_stale_filter("project=KAN AND status!=Done", Some(14)),
        "project=KAN AND status!=Done AND updated <= -14d"
    );
}

#[test]
fn apply_stale_filter_inserts_clause_before_order_by() {
    assert_eq!(
        apply_stale_filter("project=KAN ORDER BY created DESC", Some(7)),
        "project=KAN AND updated <= -7d ORDER BY created DESC"
    );
}

#[test]
fn apply_stale_filter_matches_order_by_case_insensitively() {
    assert_eq!(
        apply_stale_filter("project=KAN order by created desc", Some(7)),
        "project=KAN AND updated <= -7d order by created desc"
    );
}

#[test]
fn apply_stale_filter_zero_days_is_still_valid_jql() {
    assert_eq!(
        apply_stale_filter("project=KAN", Some(0)),
        "project=KAN AND updated <= -0d"
    );
}

#[test]
fn build_browse_url_joins_site_url_and_key() {
    assert_eq!(
        build_browse_url(Some("https://mysite.atlassian.net"), "KAN-1"),
        Some("https://mysite.atlassian.net/browse/KAN-1".to_string())
    );
}

#[test]
fn build_browse_url_trims_trailing_slash_on_site_url() {
    assert_eq!(
        build_browse_url(Some("https://mysite.atlassian.net/"), "KAN-1"),
        Some("https://mysite.atlassian.net/browse/KAN-1".to_string())
    );
}

#[test]
fn build_browse_url_returns_none_when_site_url_is_none() {
    assert_eq!(build_browse_url(None, "KAN-1"), None);
}

#[test]
fn build_browse_url_returns_none_when_site_url_is_only_a_slash() {
    assert_eq!(build_browse_url(Some("/"), "KAN-1"), None);
}

#[test]
fn build_browse_url_returns_none_when_site_url_is_empty_string() {
    assert_eq!(build_browse_url(Some(""), "KAN-1"), None);
}

#[test]
fn parse_body_segments_returns_empty_vec_for_empty_body() {
    assert_eq!(parse_body_segments(""), vec![]);
}

#[test]
fn parse_body_segments_returns_single_text_segment_when_no_placeholder() {
    assert_eq!(
        parse_body_segments("just plain text"),
        vec![BodySegment::Text("just plain text".to_string())]
    );
}

#[test]
fn parse_body_segments_returns_single_mention_when_body_is_only_a_placeholder() {
    assert_eq!(
        parse_body_segments("{{mention:5b10ac8d}}"),
        vec![BodySegment::Mention("5b10ac8d".to_string())]
    );
}

#[test]
fn parse_body_segments_splits_text_around_a_mid_sentence_placeholder() {
    assert_eq!(
        parse_body_segments("Thanks {{mention:5b10ac8d}} for the fix"),
        vec![
            BodySegment::Text("Thanks ".to_string()),
            BodySegment::Mention("5b10ac8d".to_string()),
            BodySegment::Text(" for the fix".to_string()),
        ]
    );
}

#[test]
fn parse_body_segments_handles_placeholder_at_start() {
    assert_eq!(
        parse_body_segments("{{mention:5b10ac8d}} thanks"),
        vec![
            BodySegment::Mention("5b10ac8d".to_string()),
            BodySegment::Text(" thanks".to_string()),
        ]
    );
}

#[test]
fn parse_body_segments_handles_placeholder_at_end() {
    assert_eq!(
        parse_body_segments("thanks {{mention:5b10ac8d}}"),
        vec![
            BodySegment::Text("thanks ".to_string()),
            BodySegment::Mention("5b10ac8d".to_string()),
        ]
    );
}

#[test]
fn parse_body_segments_handles_back_to_back_placeholders_with_no_text_between() {
    assert_eq!(
        parse_body_segments("{{mention:aaa}}{{mention:bbb}}"),
        vec![
            BodySegment::Mention("aaa".to_string()),
            BodySegment::Mention("bbb".to_string()),
        ]
    );
}

#[test]
fn parse_body_segments_handles_multiple_placeholders_with_text_between() {
    assert_eq!(
        parse_body_segments("hi {{mention:aaa}} and {{mention:bbb}} bye"),
        vec![
            BodySegment::Text("hi ".to_string()),
            BodySegment::Mention("aaa".to_string()),
            BodySegment::Text(" and ".to_string()),
            BodySegment::Mention("bbb".to_string()),
            BodySegment::Text(" bye".to_string()),
        ]
    );
}

#[test]
fn parse_body_segments_preserves_colons_inside_account_id() {
    // Some Jira account IDs (Connect app users) contain colons, e.g. "qm:1234:abcd".
    // The parser must not treat the colon as a delimiter.
    assert_eq!(
        parse_body_segments("{{mention:qm:1234:abcd}}"),
        vec![BodySegment::Mention("qm:1234:abcd".to_string())]
    );
}

#[test]
fn parse_body_segments_treats_unterminated_placeholder_as_literal_text() {
    // Missing closing "}}" — an LLM-generated malformed placeholder should not
    // silently swallow the rest of the comment; it is kept as plain text instead.
    assert_eq!(
        parse_body_segments("hello {{mention:no-closing-brace"),
        vec![BodySegment::Text("hello {{mention:no-closing-brace".to_string())]
    );
}

#[test]
fn validate_assign_target_ok_with_assignee_only() {
    assert!(validate_assign_target("KAN-5", Some("account-id-123"), false).is_ok());
}

#[test]
fn validate_assign_target_ok_with_unassign_only() {
    assert!(validate_assign_target("KAN-5", None, true).is_ok());
}

#[test]
fn validate_assign_target_err_with_neither_assignee_nor_unassign() {
    // clap's `conflicts_with` rules out passing both --assignee and --unassign
    // together, but does not require at least one of them — this runtime check
    // covers the "neither" case, e.g. `jira issue assign KAN-5` alone.
    let result = validate_assign_target("KAN-5", None, false);
    assert!(result.is_err());
}

#[test]
fn expand_mentions_leaves_text_only_tree_unchanged() {
    let mut content = vec![json!({
        "type": "paragraph",
        "content": [{"type": "text", "text": "no mentions here"}]
    })];
    let expected = content.clone();
    expand_mentions_in_content(&mut content, &mut |id| Ok(format!("@{id}"))).expect("should succeed");
    assert_eq!(content, expected);
}

#[test]
fn expand_mentions_replaces_a_mention_only_node() {
    let mut content = vec![json!({
        "type": "paragraph",
        "content": [{"type": "text", "text": "{{mention:5b10ac8d}}"}]
    })];
    expand_mentions_in_content(&mut content, &mut |id| Ok(format!("Display {id}"))).expect("should succeed");
    assert_eq!(
        content,
        vec![json!({
            "type": "paragraph",
            "content": [{
                "type": "mention",
                "attrs": {"id": "5b10ac8d", "text": "@Display 5b10ac8d"}
            }]
        })]
    );
}

#[test]
fn expand_mentions_splits_mid_string_mention_preserving_marks() {
    let mut content = vec![json!({
        "type": "paragraph",
        "content": [{
            "type": "text",
            "text": "Thanks {{mention:5b10ac8d}} for the fix",
            "marks": [{"type": "strong"}]
        }]
    })];
    expand_mentions_in_content(&mut content, &mut |id| Ok(format!("@{id}"))).expect("should succeed");
    assert_eq!(
        content,
        vec![json!({
            "type": "paragraph",
            "content": [
                {"type": "text", "text": "Thanks ", "marks": [{"type": "strong"}]},
                {"type": "mention", "attrs": {"id": "5b10ac8d", "text": "@@5b10ac8d"}},
                {"type": "text", "text": " for the fix", "marks": [{"type": "strong"}]}
            ]
        })]
    );
}

#[test]
fn expand_mentions_recurses_into_bullet_list_items() {
    let mut content = vec![json!({
        "type": "bulletList",
        "content": [{
            "type": "listItem",
            "content": [{
                "type": "paragraph",
                "content": [{"type": "text", "text": "ping {{mention:aaa}}"}]
            }]
        }]
    })];
    expand_mentions_in_content(&mut content, &mut |id| Ok(format!("@{id}"))).expect("should succeed");
    assert_eq!(
        content,
        vec![json!({
            "type": "bulletList",
            "content": [{
                "type": "listItem",
                "content": [{
                    "type": "paragraph",
                    "content": [
                        {"type": "text", "text": "ping "},
                        {"type": "mention", "attrs": {"id": "aaa", "text": "@@aaa"}}
                    ]
                }]
            }]
        })]
    );
}

#[test]
fn expand_mentions_recurses_into_headings() {
    let mut content = vec![json!({
        "type": "heading",
        "attrs": {"level": 2},
        "content": [{"type": "text", "text": "{{mention:bbb}} review"}]
    })];
    expand_mentions_in_content(&mut content, &mut |id| Ok(format!("@{id}"))).expect("should succeed");
    assert_eq!(
        content,
        vec![json!({
            "type": "heading",
            "attrs": {"level": 2},
            "content": [
                {"type": "mention", "attrs": {"id": "bbb", "text": "@@bbb"}},
                {"type": "text", "text": " review"}
            ]
        })]
    );
}

#[test]
fn expand_mentions_handles_multiple_mentions_in_one_node() {
    let mut content = vec![json!({
        "type": "paragraph",
        "content": [{"type": "text", "text": "hi {{mention:aaa}} and {{mention:bbb}} bye"}]
    })];
    expand_mentions_in_content(&mut content, &mut |id| Ok(format!("@{id}"))).expect("should succeed");
    assert_eq!(
        content,
        vec![json!({
            "type": "paragraph",
            "content": [
                {"type": "text", "text": "hi "},
                {"type": "mention", "attrs": {"id": "aaa", "text": "@@aaa"}},
                {"type": "text", "text": " and "},
                {"type": "mention", "attrs": {"id": "bbb", "text": "@@bbb"}},
                {"type": "text", "text": " bye"}
            ]
        })]
    );
}

#[test]
fn expand_mentions_propagates_resolver_error() {
    let mut content = vec![json!({
        "type": "paragraph",
        "content": [{"type": "text", "text": "{{mention:unknown}}"}]
    })];
    let result = expand_mentions_in_content(&mut content, &mut |_id| {
        Err(crate::client::ClientError::Request("lookup failed".to_string()))
    });
    assert!(result.is_err());
}

// --- issue link (#279) ---

fn link_types_response() -> serde_json::Value {
    json!({"issueLinkTypes": [
        {"id": "10000", "name": "Blocks", "inward": "is blocked by", "outward": "blocks"},
        {"id": "10003", "name": "Relates", "inward": "relates to", "outward": "relates to"},
        {"id": "10300", "name": "Problem/Incident", "inward": "is caused by", "outward": "causes"}
    ]})
}

fn blocks() -> LinkType {
    LinkType { name: "Blocks".into(), inward: "is blocked by".into(), outward: "blocks".into() }
}

#[test]
fn parse_link_flag_splits_type_and_key() {
    assert_eq!(parse_link_flag("Blocks:KAN-1").unwrap(), ("Blocks".to_string(), "KAN-1".to_string()));
}

#[test]
fn parse_link_flag_keeps_a_type_name_with_spaces_and_colons() {
    // Issue keys never contain ':', so the split is on the last one.
    assert_eq!(
        parse_link_flag("Cloners: copy:KAN-1").unwrap(),
        ("Cloners: copy".to_string(), "KAN-1".to_string())
    );
}

#[test]
fn parse_link_flag_trims_whitespace() {
    assert_eq!(parse_link_flag(" Relates : KAN-1 ").unwrap(), ("Relates".to_string(), "KAN-1".to_string()));
}

#[test]
fn parse_link_flag_rejects_missing_colon_empty_type_or_empty_key() {
    for bad in ["KAN-1", "Blocks:", ":KAN-1", ":", ""] {
        match parse_link_flag(bad) {
            Err(CliError::InvalidLinkFlag { value }) => assert_eq!(value, bad),
            other => panic!("{bad:?}: unexpected {other:?}"),
        }
    }
}

#[test]
fn invalid_link_flag_error_shows_the_expected_form() {
    let message = parse_link_flag("KAN-1").unwrap_err().to_string();
    assert!(message.contains("--link KAN-1"), "{message}");
    assert!(message.contains("<TYPE>:<KEY>"), "{message}");
    assert!(message.contains("jira issue link types"), "{message}");
}

#[test]
fn resolve_link_type_matches_the_exact_name() {
    assert_eq!(resolve_link_type(&link_types_response(), "Blocks").unwrap(), blocks());
}

#[test]
fn resolve_link_type_ignores_case() {
    // Jira's own lookup is case-sensitive (`relates` → 404, verified live).
    assert_eq!(resolve_link_type(&link_types_response(), "bLoCkS").unwrap(), blocks());
}

#[test]
fn resolve_link_type_unknown_lists_every_type_with_its_wording() {
    match resolve_link_type(&link_types_response(), "Nope") {
        Err(CliError::LinkTypeNotFound { name, available }) => {
            assert_eq!(name, "Nope");
            assert_eq!(
                available,
                "Blocks (blocks / is blocked by), Relates (relates to / relates to), \
Problem/Incident (causes / is caused by)"
            );
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn resolve_link_type_on_an_unexpected_response_reports_no_types() {
    match resolve_link_type(&json!({}), "Blocks") {
        Err(CliError::LinkTypeNotFound { available, .. }) => assert_eq!(available, ""),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn link_description_reads_from_to_with_the_outward_wording() {
    assert_eq!(link_description("KAN-1", "KAN-2", &blocks()), "KAN-1 blocks KAN-2");
}

#[test]
fn build_issue_link_body_puts_from_in_inward_issue() {
    // Verified live: inwardIssue=A, outwardIssue=B with type Blocks reads "A blocks B".
    assert_eq!(
        build_issue_link_body("KAN-1", "KAN-2", "Blocks"),
        json!({
            "type": {"name": "Blocks"},
            "inwardIssue": {"key": "KAN-1"},
            "outwardIssue": {"key": "KAN-2"}
        })
    );
}

#[test]
fn link_type_not_found_error_names_the_type_the_list_and_the_discovery_command() {
    let message = resolve_link_type(&link_types_response(), "Nope").unwrap_err().to_string();
    assert!(message.contains("'Nope'"), "{message}");
    assert!(message.contains("Blocks (blocks / is blocked by)"), "{message}");
    assert!(message.contains("jira issue link types"), "{message}");
}

// Regression guard for #279: Jira's create accepts several links only when they
// share one type (Relates + Blocks → 400 "Specify only one link type", verified live).

fn links(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(t, k)| ((*t).to_string(), (*k).to_string())).collect()
}

#[test]
fn check_single_link_type_accepts_no_links_one_link_or_one_shared_type() {
    assert!(check_single_link_type(&links(&[])).is_ok());
    assert!(check_single_link_type(&links(&[("Blocks", "K-1")])).is_ok());
    assert!(check_single_link_type(&links(&[("Relates", "K-1"), ("Relates", "K-2")])).is_ok());
}

#[test]
fn check_single_link_type_rejects_mixed_types_naming_them_and_the_fallback() {
    match check_single_link_type(&links(&[("Relates", "K-1"), ("Blocks", "K-2"), ("Relates", "K-3")])) {
        Err(error @ CliError::MixedLinkTypes { .. }) => {
            let message = error.to_string();
            assert!(message.contains("Relates, Blocks"), "{message}");
            assert!(message.contains("jira issue link add"), "{message}");
        }
        other => panic!("unexpected {other:?}"),
    }
}

// Regression guard: the link id goes into DELETE /issueLink/{id}; a non-numeric
// value such as `../issue/KAN-1` would be normalized into another endpoint
// (DELETE /issue/KAN-1) by URL parsing, and `link remove` has no --confirm.

#[test]
fn validate_link_id_accepts_digits() {
    assert!(validate_link_id("35660").is_ok());
}

#[test]
fn validate_link_id_rejects_anything_but_digits() {
    for bad in ["", "../issue/KAN-1", "KAN-1", "35660/", " 35660", "3566a", "-1"] {
        match validate_link_id(bad) {
            Err(error @ CliError::InvalidLinkId { .. }) => {
                let message = error.to_string();
                assert!(message.contains("fields.issuelinks.id"), "{bad:?}: {message}");
            }
            other => panic!("{bad:?}: unexpected {other:?}"),
        }
    }
}
