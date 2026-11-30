//! Handler for the `issue` command group and all its subcommands.
//!
//! Delegates all Jira API calls to `client::JiraClient`. Each subcommand
//! follows the same pattern: call the appropriate client method, map any
//! `ClientError` to `CliError`, then print the result as JSON (optionally
//! filtered via `--select`).
//!
//! Two subcommands contain non-trivial logic: `issue transition` fetches the
//! available transitions for an issue, matches the requested status name
//! case-insensitively, and fails with an actionable error listing valid
//! options if no match is found; `issue search` builds its `--stale-days`
//! JQL clause via `apply_stale_filter`. `issue link add` and `issue create
//! --link` resolve the link type the same way (`resolve_link_type`), since
//! Jira's own lookup is case-sensitive.

use crate::adf;
use crate::cli::{CommentCommand, IssueCommand, LinkCommand};
use crate::client::{ClientError, JiraClient};
use crate::auth::Identity;
use crate::context::{authenticated_client, client_error_to_cli, print_json};
use crate::error::CliError;

/// Dispatches an `IssueCommand` variant to the appropriate Jira API call.
///
/// `authenticated_client(identity)` is called per-arm rather than once up front, so
/// that free, local validation (`Delete`'s `--confirm` check) runs before
/// the network round-trip a token refresh may require — a caller who forgot
/// `--confirm` finds out immediately instead of waiting on (and possibly
/// being confused by) an unrelated auth failure.
// A flat dispatch match over every IssueCommand variant; each arm is a few lines
// that delegate straight to a client method. Splitting it up would add indirection
// without reducing complexity, so the line-count lint is allowed here rather than
// worked around structurally.
#[allow(clippy::too_many_lines)]
pub fn run(command: IssueCommand, select: cli_fields::Select<'_>, identity: &Identity) -> Result<(), CliError> {
    match command {
        IssueCommand::Search { jql, max_results, page_token, fields, stale_days } => {
            let client = authenticated_client(identity)?;
            let jql = apply_stale_filter(&jql, stale_days);
            let value = client
                .search_issues(&jql, max_results, page_token.as_deref(), fields.as_deref())
                .map_err(client_error_to_cli)?;
            print_json(&value, select)
        }
        IssueCommand::Get { key } => {
            let client = authenticated_client(identity)?;
            let mut value = client.get_issue(&key).map_err(client_error_to_cli)?;
            if let Some(url) = build_browse_url(client.site_url(), &key) {
                value["browse_url"] = serde_json::Value::String(url);
            }
            print_json(&value, select)
        }
        IssueCommand::Create {
            project,
            issue_type,
            summary,
            description,
            assignee,
            priority,
            parent,
            link,
        } => {
            // Parsed before authenticating: a malformed --link fails at once.
            let requested = link.iter().map(|value| parse_link_flag(value)).collect::<Result<Vec<_>, _>>()?;
            let client = authenticated_client(identity)?;
            let links = if requested.is_empty() {
                vec![]
            } else {
                let types = client.list_issue_link_types().map_err(client_error_to_cli)?;
                requested
                    .into_iter()
                    .map(|(type_name, key)| Ok((resolve_link_type(&types, &type_name)?.name, key)))
                    .collect::<Result<Vec<_>, CliError>>()?
            };
            check_single_link_type(&links)?;
            let mut value = client
                .create_issue(
                    &project,
                    &issue_type,
                    &summary,
                    description.as_deref(),
                    assignee.as_deref(),
                    priority.as_deref(),
                    parent.as_deref(),
                    &links,
                )
                .map_err(client_error_to_cli)?;
            if let Some(key) = value["key"].as_str()
                && let Some(url) = build_browse_url(client.site_url(), key)
            {
                value["browse_url"] = serde_json::Value::String(url);
            }
            // Exempt: POST /issue returns only {id, key, self}, plus a synthesized
            // browse_url when available — still small, fixed shape.
            print_json(&value, select.or_all())
        }
        IssueCommand::Delete {
            key,
            confirm,
            delete_subtasks,
        } => {
            if !confirm {
                return Err(CliError::DeleteNotConfirmed { key });
            }
            let client = authenticated_client(identity)?;
            client
                .delete_issue(&key, delete_subtasks)
                .map_err(client_error_to_cli)?;
            let result = serde_json::json!({"deleted": true, "key": key});
            // Exempt: synthesized by us, always small.
            print_json(&result, select.or_all())
        }
        IssueCommand::Transitions { key } => {
            let client = authenticated_client(identity)?;
            let value = client
                .list_transitions_json(&key)
                .map_err(client_error_to_cli)?;
            // Exempt: bounded workflow-transition list, no `expand` requested.
            print_json(&value, select.or_all())
        }
        IssueCommand::Assign { key, assignee, unassign } => {
            validate_assign_target(&key, assignee.as_deref(), unassign)?;
            let client = authenticated_client(identity)?;
            client
                .assign_issue(&key, assignee.as_deref())
                .map_err(client_error_to_cli)?;
            let result = serde_json::json!({"assigned": true, "key": key, "assignee": assignee});
            // Exempt: synthesized by us, always small.
            print_json(&result, select.or_all())
        }
        IssueCommand::Transition { key, to } => {
            let client = authenticated_client(identity)?;
            let transitions = client.get_transitions(&key).map_err(client_error_to_cli)?;
            let matched = transitions.iter().find(|t| t.name.eq_ignore_ascii_case(&to));
            let transition = matched.ok_or_else(|| {
                let available = transitions
                    .iter()
                    .map(|t| t.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                CliError::TransitionNotFound {
                    name: to.clone(),
                    available,
                }
            })?;
            client
                .apply_transition(&key, &transition.id)
                .map_err(client_error_to_cli)?;
            let result =
                serde_json::json!({"transitioned": true, "key": key, "to": transition.name});
            // Exempt: synthesized by us, always small.
            print_json(&result, select.or_all())
        }
        IssueCommand::Comment {
            command: CommentCommand::Add { key, body, mention },
        } => {
            let client = authenticated_client(identity)?;
            let content = build_comment_content(&client, &body, mention.as_deref())
                .map_err(client_error_to_cli)?;
            let value = client.add_comment(&key, &content).map_err(client_error_to_cli)?;
            // Exempt: a single comment object, fixed shape.
            print_json(&value, select.or_all())
        }
        IssueCommand::Comment {
            command: CommentCommand::Remove { key, id },
        } => {
            let client = authenticated_client(identity)?;
            client
                .delete_comment(&key, &id)
                .map_err(client_error_to_cli)?;
            let result = serde_json::json!({"deleted": true, "id": id});
            // Exempt: synthesized by us, always small.
            print_json(&result, select.or_all())
        }
        IssueCommand::Link {
            command: LinkCommand::Add { from, to, link_type },
        } => {
            let client = authenticated_client(identity)?;
            let types = client.list_issue_link_types().map_err(client_error_to_cli)?;
            let resolved = resolve_link_type(&types, &link_type)?;
            let id = client
                .create_issue_link(&build_issue_link_body(&from, &to, &resolved.name))
                .map_err(client_error_to_cli)?;
            let result = serde_json::json!({
                "linked": true,
                "id": id,
                "type": resolved.name,
                "from": from,
                "to": to,
                "description": link_description(&from, &to, &resolved),
            });
            // Exempt: synthesized by us, always small.
            print_json(&result, select.or_all())
        }
        IssueCommand::Link {
            command: LinkCommand::Types,
        } => {
            let client = authenticated_client(identity)?;
            let value = client.list_issue_link_types().map_err(client_error_to_cli)?;
            // Exempt: a short, site-configured list of link types.
            print_json(&value, select.or_all())
        }
        IssueCommand::Link {
            command: LinkCommand::Remove { id },
        } => {
            validate_link_id(&id)?;
            let client = authenticated_client(identity)?;
            client.delete_issue_link(&id).map_err(client_error_to_cli)?;
            let result = serde_json::json!({"deleted": true, "id": id});
            // Exempt: synthesized by us, always small.
            print_json(&result, select.or_all())
        }
    }
}

/// An issue link type: its name and the wording each side of a link reads with.
#[derive(Debug, PartialEq, Eq)]
struct LinkType {
    name: String,
    /// How the link's target reads ("is blocked by").
    inward: String,
    /// How the link's source reads ("blocks").
    outward: String,
}

/// Splits a `--link <TYPE>:<KEY>` value on its last `:` (issue keys never hold
/// one, type names may), trimming both parts. Either part empty is an error.
fn parse_link_flag(value: &str) -> Result<(String, String), CliError> {
    let invalid = || CliError::InvalidLinkFlag { value: value.to_string() };
    let (type_name, key) = value.rsplit_once(':').ok_or_else(invalid)?;
    let (type_name, key) = (type_name.trim(), key.trim());
    if type_name.is_empty() || key.is_empty() {
        return Err(invalid());
    }
    Ok((type_name.to_string(), key.to_string()))
}

/// Finds `wanted` among `GET /issueLinkType`'s types, ignoring case (Jira's own
/// lookup is case-sensitive), or fails listing every type with its wording.
fn resolve_link_type(types: &serde_json::Value, wanted: &str) -> Result<LinkType, CliError> {
    let field = |t: &serde_json::Value, name: &str| t[name].as_str().unwrap_or_default().to_string();
    let mut all: Vec<LinkType> = types["issueLinkTypes"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|t| LinkType { name: field(t, "name"), inward: field(t, "inward"), outward: field(t, "outward") })
        .collect();
    if let Some(found) = all.iter().position(|t| t.name.eq_ignore_ascii_case(wanted)) {
        return Ok(all.swap_remove(found));
    }
    let available = all
        .iter()
        .map(|t| format!("{} ({} / {})", t.name, t.outward, t.inward))
        .collect::<Vec<_>>()
        .join(", ");
    Err(CliError::LinkTypeNotFound { name: wanted.to_string(), available })
}

/// Jira's create accepts several links only when they share one type (mixed
/// types → 400 "Specify only one link type", verified live): refuse them
/// before anything is created. `links` hold resolved (exact) type names.
fn check_single_link_type(links: &[(String, String)]) -> Result<(), CliError> {
    let mut types: Vec<&str> = vec![];
    for (type_name, _) in links {
        if !types.contains(&type_name.as_str()) {
            types.push(type_name);
        }
    }
    if types.len() > 1 {
        return Err(CliError::MixedLinkTypes { types: types.join(", ") });
    }
    Ok(())
}

/// A link id is all digits. Checked before it goes into `DELETE /issueLink/{id}`:
/// anything else (`../issue/KAN-1`) could be normalized into another endpoint,
/// and `issue link remove` has no `--confirm`.
fn validate_link_id(id: &str) -> Result<(), CliError> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CliError::InvalidLinkId { id: id.to_string() });
    }
    Ok(())
}

/// "FROM <outward> TO", e.g. "KAN-1 blocks KAN-2".
fn link_description(from: &str, to: &str, link_type: &LinkType) -> String {
    format!("{from} {} {to}", link_type.outward)
}

/// `POST /issueLink`'s body. Verified live: `inwardIssue` is the side that reads
/// with the outward wording, so FROM goes there ("FROM blocks TO").
pub(crate) fn build_issue_link_body(from: &str, to: &str, type_name: &str) -> serde_json::Value {
    serde_json::json!({
        "type": {"name": type_name},
        "inwardIssue": {"key": from},
        "outwardIssue": {"key": to}
    })
}

/// Adds an `updated <= -Nd` condition to a JQL query, filtering to issues not
/// updated in at least `stale_days` days — JQL's own relative-date syntax,
/// evaluated server-side by Jira; no separate API call is needed to compute
/// staleness. `ORDER BY` must be the final clause in JQL, so the condition is
/// inserted right before it (case-insensitively) rather than appended blindly.
fn apply_stale_filter(jql: &str, stale_days: Option<u32>) -> String {
    let Some(days) = stale_days else {
        return jql.to_string();
    };
    let clause = format!("updated <= -{days}d");
    match jql.to_ascii_lowercase().find("order by") {
        Some(index) => format!("{} AND {} {}", jql[..index].trim_end(), clause, &jql[index..]),
        None => format!("{} AND {clause}", jql.trim_end()),
    }
}

/// Builds a browsable ticket link (e.g. "<https://mysite.atlassian.net/browse/KAN-1>")
/// from the stored site URL and an issue key. `None` when `site_url` is `None`
/// (credentials predate the `site_url` field — re-run `jira auth login`) or
/// resolves to an empty string once its trailing slash is trimmed.
fn build_browse_url(site_url: Option<&str>, key: &str) -> Option<String> {
    let trimmed = site_url?.trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    Some(format!("{trimmed}/browse/{key}"))
}

/// Validates that `issue assign` was given exactly one target. `clap`'s
/// `conflicts_with` on `--assignee`/`--unassign` already rules out both being
/// passed together; this covers the remaining case where neither is passed.
fn validate_assign_target(key: &str, assignee: Option<&str>, unassign: bool) -> Result<(), CliError> {
    if assignee.is_none() && !unassign {
        return Err(CliError::AssignMissingTarget { key: key.to_string() });
    }
    Ok(())
}

/// A single piece of a comment `--body`: literal text, or a `{{mention:ACCOUNT_ID}}`
/// placeholder resolved to that account ID.
#[derive(Debug, PartialEq)]
enum BodySegment {
    Text(String),
    Mention(String),
}

/// Splits `body` on the `{{mention:ACCOUNT_ID}}` placeholder syntax into an ordered
/// sequence of text and mention segments. An unterminated placeholder (missing the
/// closing `}}`) is kept as literal text rather than silently dropped, since an
/// LLM-generated malformed placeholder shouldn't eat the rest of the comment.
fn parse_body_segments(body: &str) -> Vec<BodySegment> {
    const MARKER: &str = "{{mention:";
    let mut segments = Vec::new();
    let mut rest = body;

    while let Some(marker_start) = rest.find(MARKER) {
        let after_marker_start = &rest[marker_start + MARKER.len()..];
        let Some(end) = after_marker_start.find("}}") else {
            break;
        };
        let before = &rest[..marker_start];
        if !before.is_empty() {
            segments.push(BodySegment::Text(before.to_string()));
        }
        segments.push(BodySegment::Mention(after_marker_start[..end].to_string()));
        rest = &after_marker_start[end + 2..];
    }
    if !rest.is_empty() {
        segments.push(BodySegment::Text(rest.to_string()));
    }
    segments
}

/// Builds the ADF block-node content for `issue comment add`: `body` parsed as
/// Markdown via [`adf::markdown_to_adf_content`], with any
/// `{{mention:ACCOUNT_ID}}` placeholders inside its text nodes expanded to real
/// ADF mention nodes via [`expand_mentions_in_content`], plus an optional
/// leading paragraph for `--mention` tagging a user at the start of the comment.
fn build_comment_content(
    client: &JiraClient,
    body: &str,
    mention: Option<&str>,
) -> Result<Vec<serde_json::Value>, ClientError> {
    let mut content = adf::markdown_to_adf_content(body);
    expand_mentions_in_content(&mut content, &mut |id| mention_display_name(client, id))?;

    if let Some(account_id) = mention {
        let display_name = mention_display_name(client, account_id)?;
        content.insert(
            0,
            serde_json::json!({
                "type": "paragraph",
                "content": [build_mention_node(account_id, &display_name), build_text_node(" ")]
            }),
        );
    }
    Ok(content)
}

/// Recursively walks `content` (an ADF block-node tree, as produced by
/// [`adf::markdown_to_adf_content`]) and expands any `{{mention:ACCOUNT_ID}}`
/// placeholder found inside a leaf `text` node's `text` field into a real ADF
/// `mention` node, splitting that text node into a `text`/`mention`/`text`
/// sequence as needed (reusing [`parse_body_segments`] on the node's string).
/// The surviving text pieces keep the original node's `marks`; mention nodes
/// carry no marks, matching this crate's existing mention-node shape.
/// `resolve` is called once per mention found, so tests can inject a canned
/// closure instead of making real `GET /rest/api/3/user` calls (production
/// passes [`mention_display_name`]).
fn expand_mentions_in_content(
    content: &mut Vec<serde_json::Value>,
    resolve: &mut impl FnMut(&str) -> Result<String, ClientError>,
) -> Result<(), ClientError> {
    let mut expanded = Vec::with_capacity(content.len());
    for mut node in content.drain(..) {
        if node["type"] == "text" {
            let text = node["text"].as_str().unwrap_or_default().to_string();
            let segments = parse_body_segments(&text);
            if segments.len() == 1 && matches!(segments[0], BodySegment::Text(_)) {
                // No mention placeholder in this node — keep it unchanged.
                expanded.push(node);
                continue;
            }
            let marks = node.get("marks").cloned();
            for segment in segments {
                match segment {
                    BodySegment::Text(text) => {
                        let mut text_node = build_text_node(&text);
                        if let Some(marks) = &marks {
                            text_node["marks"] = marks.clone();
                        }
                        expanded.push(text_node);
                    }
                    BodySegment::Mention(account_id) => {
                        let display_name = resolve(&account_id)?;
                        expanded.push(build_mention_node(&account_id, &display_name));
                    }
                }
            }
        } else {
            if let Some(inner) = node.get_mut("content").and_then(|c| c.as_array_mut()) {
                let mut inner_content = std::mem::take(inner);
                expand_mentions_in_content(&mut inner_content, resolve)?;
                node["content"] = serde_json::Value::Array(inner_content);
            }
            expanded.push(node);
        }
    }
    *content = expanded;
    Ok(())
}

/// Resolves `account_id` to its current display name via `GET /rest/api/3/user`, for
/// use as the fallback label on an ADF mention node. Falls back to the account ID
/// itself if the response is missing `displayName` (malformed-but-200 response) —
/// a genuine lookup failure (e.g. unknown account ID) still surfaces as a `ClientError`.
fn mention_display_name(client: &JiraClient, account_id: &str) -> Result<String, ClientError> {
    let user = client.get_user(account_id)?;
    Ok(user["displayName"].as_str().unwrap_or(account_id).to_string())
}

fn build_text_node(text: &str) -> serde_json::Value {
    serde_json::json!({"type": "text", "text": text})
}

fn build_mention_node(account_id: &str, display_name: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "mention",
        "attrs": {"id": account_id, "text": format!("@{display_name}")}
    })
}

#[cfg(test)]
#[path = "../tests/commands/issue_tests.rs"]
mod tests;
