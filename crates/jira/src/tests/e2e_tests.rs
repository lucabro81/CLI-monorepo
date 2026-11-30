//! End-to-end tests against a real Jira Cloud instance.
//!
//! # Prerequisites
//!
//! - `jira auth login` must have been run on this machine.
//! - The env var `JIRA_E2E_PROJECT` must be set to a writable Jira project key (e.g. `MER`) —
//!   either exported inline per run, or via a workspace-root `.env` file (see `.env.example`;
//!   loaded automatically by `setup()` below, an already-exported value always wins over `.env`).
//!
//! # Running
//!
//! ```sh
//! JIRA_E2E_PROJECT=MER cargo test -p jira -- --ignored
//! ```
//!
//! Run a single test:
//! ```sh
//! JIRA_E2E_PROJECT=MER cargo test -p jira e2e_cleanup -- --ignored
//! ```
//!
//! # Isolation
//!
//! Every issue created by these tests has `[jira-cli-e2e]` as a summary prefix.
//! `IssueGuard` deletes the issue on drop (even on test failure or panic).
//! If a guard is skipped due to a panic before the guard is created, run
//! `e2e_cleanup` to delete all orphaned test issues.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::Value;

use cli_fields::filter_fields;
use crate::auth::{self, Credentials};
use crate::client::JiraClient;
use crate::context;

// ── Constants ──────────────────────────────────────────────────────────────

const E2E_PREFIX: &str = "[jira-cli-e2e]";

/// JQL `~` (text search) does not match literal `[`/`]`, so a search for
/// `summary ~ "[jira-cli-e2e]"` returns zero results even though the indexed
/// text contains those characters. Use this bracket-free term for JQL
/// searches; `E2E_PREFIX` (with brackets) stays the actual summary prefix.
const E2E_CLEANUP_JQL_TERM: &str = "jira-cli-e2e";

// ── Helpers ─────────────────────────────────────────────────────────────────

/// Returns the project key from the environment, panicking with a clear message if unset.
fn project_key() -> String {
    std::env::var("JIRA_E2E_PROJECT")
        .expect("set JIRA_E2E_PROJECT to a writable Jira project key before running e2e tests")
}

/// Builds an authenticated `JiraClient` and returns the credentials alongside it
/// so they can be stored in an `IssueGuard`. Loads `.env` from the workspace
/// root first (if present) so `JIRA_E2E_PROJECT` doesn't need to be exported
/// inline every run — an already-exported value still takes precedence.
fn setup() -> (JiraClient, Credentials) {
    dotenvy::dotenv().ok();
    let config_dir = context::config_dir().expect("could not resolve config dir");
    let oauth_config = context::load_oauth_config(&auth::Identity::Service)
        .expect("app.json has no service section — run `jira init` first");
    let credentials =
        auth::load_credentials(&oauth_config, &auth::credentials_path(&config_dir, &auth::Identity::Service), &auth::Identity::Service)
            .expect("not authenticated — run `jira auth login` first");
    let client = JiraClient::new(&credentials);
    (client, credentials)
}

/// Builds an e2e issue summary with a timestamp suffix for uniqueness.
fn e2e_summary(label: &str) -> String {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    format!("{E2E_PREFIX} {label} {ts}")
}

/// Applies dot-notation `--select`-style projection to a value. Convenience wrapper
/// over `filter_fields` for use in assertions.
fn select(value: Value, paths: &str) -> Value {
    let parts: Vec<&str> = paths.split(',').collect();
    filter_fields(value, &parts)
}

/// Regression guard: `GET /rest/api/3/search/jql` is index-backed, so a freshly
/// created issue can be briefly invisible to search — even for an exact `issue =
/// KEY` match, which does not require text-search indexing and was assumed
/// immediate. Observed live: `issue = KEY` returned zero results immediately
/// after `create_issue`, then the same query found it ~5s later. Retries up to
/// ~10s (polling every 500ms) until at least `min_issues` are returned, so
/// search tests aren't flaky right after creating their own fixture issue.
fn search_expecting(
    client: &JiraClient,
    jql: &str,
    max_results: u32,
    fields: Option<&str>,
    min_issues: usize,
) -> Value {
    let timeout = std::time::Duration::from_secs(10);
    let start = std::time::Instant::now();
    loop {
        let result = client
            .search_issues(jql, max_results, None, fields)
            .expect("search should succeed");
        let count = result["issues"].as_array().map_or(0, Vec::len);
        if count >= min_issues || start.elapsed() >= timeout {
            return result;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

// ── IssueGuard ──────────────────────────────────────────────────────────────

/// RAII guard that deletes a Jira issue on drop.
///
/// Deletion is best-effort: errors (including 404 if the issue was already
/// deleted by the test itself) are silently ignored. Always passes
/// `delete_subtasks=true` to avoid 400 errors on issues with subtasks.
struct IssueGuard {
    key: String,
    credentials: Credentials,
}

impl IssueGuard {
    fn new(key: impl Into<String>, credentials: Credentials) -> Self {
        Self { key: key.into(), credentials }
    }
}

impl Drop for IssueGuard {
    fn drop(&mut self) {
        let client = JiraClient::new(&self.credentials);
        // 404 means already deleted — that's fine. Any other error is also
        // silently swallowed since we cannot propagate errors from Drop.
        let _ = client.delete_issue(&self.key, true);
    }
}

// ── Smoke tests ─────────────────────────────────────────────────────────────

#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_smoke_doctor() {
    let (report, all_ok) = crate::commands::doctor::run_doctor(&auth::Identity::Service)
        .expect("doctor should not fail with a CliError");

    assert!(all_ok, "doctor reported a failing check: {report}");
    assert_eq!(report["app_config"]["status"], "ok");
    assert_eq!(report["credentials"]["status"], "ok");
    assert_eq!(report["api"]["status"], "ok");
    assert_eq!(report["oauth_scopes"]["status"], "ok");
    assert_eq!(report["service_user"]["status"], "ok");
    assert_eq!(report["projects"]["status"], "ok");
    assert!(
        report["service_user"]["global_permissions"]
            .as_array()
            .is_some_and(|perms| perms.iter().any(|p| p == "BROWSE_PROJECTS")),
        "service account must have BROWSE_PROJECTS for e2e tests to work"
    );
}

#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_smoke_whoami() {
    let (client, _) = setup();
    let user = client.get_myself().expect("get_myself should succeed");

    assert!(user["accountId"].is_string(), "response must contain accountId");
    assert!(user["displayName"].is_string(), "response must contain displayName");
}

#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_renew_service_account_credentials() {
    // Regression: doctor's check_credentials previously called auth::refresh()
    // directly on an expired token. refresh() requires a refresh_token, which
    // service account (client_credentials) credentials don't have, so it
    // returned LoginError::Internal instead of renewing — doctor would report
    // "token expired and refresh failed: internal error: ..." for a perfectly
    // healthy service account. atlassian_auth::renew() must dispatch to
    // login_client_credentials() for credentials with refresh_token: None.
    let (_, creds) = setup();
    let oauth_config = context::load_oauth_config(&auth::Identity::Service)
        .expect("app.json has no service section — run `jira init` first");

    let mut expired = creds;
    expired.expires_at = 0;
    expired.refresh_token = None;

    let renewed = atlassian_auth::renew(&oauth_config, &expired)
        .expect("renew should renew service-account credentials via client_credentials");

    assert!(renewed.expires_at > 0, "renewed credentials must have a future expiry");
    assert_eq!(renewed.refresh_token, None, "client_credentials renewal yields no refresh_token");
}

// ── Issue lifecycle ──────────────────────────────────────────────────────────

#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_issue_lifecycle() {
    let (client, creds) = setup();
    let project = project_key();
    let summary = e2e_summary("lifecycle");

    // Create
    let created = client
        .create_issue(&project, "Task", &summary, None, None, None, None, &[])
        .expect("create_issue should succeed");
    let key = created["key"].as_str().expect("response must contain key").to_string();
    let _guard = IssueGuard::new(&key, creds);

    // Get
    let issue = client.get_issue(&key).expect("get_issue should succeed");
    assert_eq!(issue["fields"]["summary"], summary);
    assert_eq!(issue["key"], key);

    // Status must be non-empty
    assert!(
        issue["fields"]["status"]["name"].is_string(),
        "issue must have a status"
    );
}

/// Regression test for #278: a description combining inline code in bold, a
/// nested list in a tight item, a code block in an item, a table and a
/// heading in a list item used to be rejected by Jira as invalid ADF (400).
#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_issue_create_rich_markdown() {
    let (client, creds) = setup();
    let project = project_key();
    let summary = e2e_summary("rich-markdown");
    let description = "## Steps\n\nRun **`scripts/deploy.ts`** and *`x`*.\n\n\
1. first\n   - nested\n2. second\n   ```\n   code\n   ```\n\n\
- # heading in item\n\n\
| a | b |\n|---|---|\n| **1** | `2` |\n";

    let created = client
        .create_issue(&project, "Task", &summary, Some(description), None, None, None, &[])
        .expect("create_issue with rich Markdown should be accepted by Jira");
    let key = created["key"].as_str().expect("response must contain key").to_string();
    let _guard = IssueGuard::new(&key, creds);

    let issue = client.get_issue(&key).expect("get_issue should succeed");
    let content = issue["fields"]["description"]["content"]
        .as_array()
        .expect("description must be an ADF doc");
    let types: Vec<&str> = content.iter().filter_map(|n| n["type"].as_str()).collect();
    assert!(types.contains(&"table"), "description must keep the table: {types:?}");
    let ordered = content
        .iter()
        .find(|n| n["type"] == "orderedList")
        .expect("description must keep the ordered list");
    let first_item = &ordered["content"][0]["content"];
    assert_eq!(first_item[1]["type"], "bulletList", "nested list must stay inside its item");
}

/// The ids and directions of `key`'s links: (link id, type name, outward key, inward key).
fn issue_links(client: &JiraClient, key: &str) -> Vec<(String, String, Option<String>, Option<String>)> {
    let issue = client.get_issue(key).expect("get_issue should succeed");
    issue["fields"]["issuelinks"]
        .as_array()
        .expect("issuelinks must be an array")
        .iter()
        .map(|link| {
            let key_of = |side: &str| link[side]["key"].as_str().map(str::to_string);
            (
                link["id"].as_str().unwrap_or_default().to_string(),
                link["type"]["name"].as_str().unwrap_or_default().to_string(),
                key_of("outwardIssue"),
                key_of("inwardIssue"),
            )
        })
        .collect()
}

/// #279: `issue link add` semantics end to end — FROM in inwardIssue reads
/// "FROM blocks TO", the id comes back from the Location header, and remove
/// deletes exactly that link.
#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_issue_link_lifecycle() {
    let (client, creds) = setup();
    let project = project_key();
    let from = client
        .create_issue(&project, "Task", &e2e_summary("link-from"), None, None, None, None, &[])
        .expect("create_issue (from) should succeed")["key"]
        .as_str()
        .expect("key")
        .to_string();
    let _from_guard = IssueGuard::new(&from, creds.clone());
    let to = client
        .create_issue(&project, "Task", &e2e_summary("link-to"), None, None, None, None, &[])
        .expect("create_issue (to) should succeed")["key"]
        .as_str()
        .expect("key")
        .to_string();
    let _to_guard = IssueGuard::new(&to, creds);

    let id = client
        .create_issue_link(&crate::commands::issue::build_issue_link_body(&from, &to, "Blocks"))
        .expect("create_issue_link should succeed")
        .expect("Location must carry the link id");

    // FROM sees TO as its outward issue ("FROM blocks TO"); TO sees FROM as inward.
    assert_eq!(issue_links(&client, &from), vec![(id.clone(), "Blocks".to_string(), Some(to.clone()), None)]);
    assert_eq!(issue_links(&client, &to), vec![(id.clone(), "Blocks".to_string(), None, Some(from.clone()))]);

    client.delete_issue_link(&id).expect("delete_issue_link should succeed");
    assert!(issue_links(&client, &from).is_empty(), "link must be gone after remove");
}

/// #279: `issue create --link` creates the issue already linked ("NEW <outward> KEY").
#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_issue_create_with_links() {
    let (client, creds) = setup();
    let project = project_key();
    let target = client
        .create_issue(&project, "Task", &e2e_summary("link-target"), None, None, None, None, &[])
        .expect("create_issue (target) should succeed")["key"]
        .as_str()
        .expect("key")
        .to_string();
    let _target_guard = IssueGuard::new(&target, creds.clone());

    let links = [("Relates".to_string(), target.clone())];
    let created = client
        .create_issue(&project, "Task", &e2e_summary("link-new"), None, None, None, None, &links)
        .expect("create_issue with a link should succeed")["key"]
        .as_str()
        .expect("key")
        .to_string();
    let _created_guard = IssueGuard::new(&created, creds);

    let found = issue_links(&client, &created);
    assert_eq!(found.len(), 1, "got {found:?}");
    assert_eq!((found[0].1.as_str(), found[0].2.as_deref()), ("Relates", Some(target.as_str())));
}

#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_issue_create_with_parent() {
    // Subtask issue type names are project/site-specific — this project's
    // (MER) subtask type is the Italian-localized "Sottotask", not
    // "Subtask"/"Sub-task" (verified live via GET /issue/createmeta). If
    // JIRA_E2E_PROJECT ever points elsewhere, this constant may need updating.
    let subtask_type = "Sottotask";

    let (client, creds) = setup();
    let project = project_key();

    let parent_summary = e2e_summary("parent-issue");
    let parent = client
        .create_issue(&project, "Task", &parent_summary, None, None, None, None, &[])
        .expect("create_issue (parent) should succeed");
    let parent_key = parent["key"].as_str().expect("key missing").to_string();
    let _parent_guard = IssueGuard::new(&parent_key, creds.clone());

    let child_summary = e2e_summary("child-issue");
    let child = client
        .create_issue(
            &project,
            subtask_type,
            &child_summary,
            None,
            None,
            None,
            Some(&parent_key),
            &[],
        )
        .expect("create_issue (child, with parent) should succeed");
    let child_key = child["key"].as_str().expect("key missing").to_string();
    let _child_guard = IssueGuard::new(&child_key, creds);

    let issue = client.get_issue(&child_key).expect("get_issue should succeed");
    assert_eq!(issue["fields"]["parent"]["key"], parent_key);
}

#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_issue_select_projection() {
    let (client, creds) = setup();
    let project = project_key();
    let summary = e2e_summary("select-projection");

    let created = client
        .create_issue(&project, "Task", &summary, None, None, None, None, &[])
        .expect("create_issue should succeed");
    let key = created["key"].as_str().expect("key missing").to_string();
    let _guard = IssueGuard::new(&key, creds);

    let issue = client.get_issue(&key).expect("get_issue should succeed");

    // Apply --select equivalent: fields.summary,fields.status.name
    let projected = select(issue, "key,fields.summary,fields.status.name");

    // Requested fields present
    assert_eq!(projected["key"], key);
    assert_eq!(projected["fields"]["summary"], summary);
    assert!(projected["fields"]["status"]["name"].is_string());

    // Unrequested fields absent
    assert!(projected["fields"]["assignee"].is_null() || projected["fields"].get("assignee").is_none(),
        "assignee should not appear in projected output");
    assert!(projected["fields"].get("description").is_none()
        || projected["fields"]["description"].is_null());
}

// ── Comment lifecycle ────────────────────────────────────────────────────────

#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_comment_lifecycle() {
    let (client, creds) = setup();
    let project = project_key();
    let summary = e2e_summary("comment-lifecycle");
    let comment_body = format!("{E2E_PREFIX} test comment body");

    // Create issue
    let created = client
        .create_issue(&project, "Task", &summary, None, None, None, None, &[])
        .expect("create_issue should succeed");
    let key = created["key"].as_str().expect("key missing").to_string();
    let _guard = IssueGuard::new(&key, creds);

    // Add comment
    let comment = client
        .add_comment(
            &key,
            &[serde_json::json!({
                "type": "paragraph",
                "content": [{"type": "text", "text": comment_body}]
            })],
        )
        .expect("add_comment should succeed");
    let comment_id = comment["id"].as_str().expect("comment id missing").to_string();

    // Verify comment present via issue get --select
    let issue = client.get_issue(&key).expect("get_issue should succeed");
    let comments = &issue["fields"]["comment"]["comments"];
    let found = comments
        .as_array()
        .expect("comments must be an array")
        .iter()
        .any(|c| c["id"] == comment_id);
    assert!(found, "comment {comment_id} not found in issue comments");

    // Remove comment
    client
        .delete_comment(&key, &comment_id)
        .expect("delete_comment should succeed");

    // Verify comment gone
    let issue = client.get_issue(&key).expect("get_issue after delete should succeed");
    let comments_after = issue["fields"]["comment"]["comments"]
        .as_array()
        .expect("comments must be an array");
    let still_present = comments_after.iter().any(|c| c["id"] == comment_id);
    assert!(!still_present, "comment {comment_id} should have been deleted");
}

// ── Transition ───────────────────────────────────────────────────────────────

#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_transition() {
    let (client, creds) = setup();
    let project = project_key();
    let summary = e2e_summary("transition");

    // Create issue
    let created = client
        .create_issue(&project, "Task", &summary, None, None, None, None, &[])
        .expect("create_issue should succeed");
    let key = created["key"].as_str().expect("key missing").to_string();
    let _guard = IssueGuard::new(&key, creds);

    // Get initial status
    let issue = client.get_issue(&key).expect("get_issue should succeed");
    let initial_status = issue["fields"]["status"]["name"]
        .as_str()
        .expect("status name missing")
        .to_string();

    // Get available transitions
    let transitions = client
        .get_transitions(&key)
        .expect("get_transitions should succeed");
    assert!(!transitions.is_empty(), "issue must have at least one transition available");

    // Pick first transition that leads to a different status than the current one
    let target = transitions
        .iter()
        .find(|t| !t.name.eq_ignore_ascii_case(&initial_status))
        .unwrap_or(&transitions[0]);

    // Apply transition
    client
        .apply_transition(&key, &target.id)
        .expect("apply_transition should succeed");

    // Verify new status
    let issue_after = client.get_issue(&key).expect("get_issue after transition should succeed");
    let new_status = issue_after["fields"]["status"]["name"]
        .as_str()
        .expect("status name missing after transition");
    assert_eq!(
        new_status, target.name,
        "issue status should match the applied transition"
    );
}

// ── Assign ───────────────────────────────────────────────────────────────────

#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_assign_lifecycle() {
    let (client, creds) = setup();
    let project = project_key();
    let summary = e2e_summary("assign-lifecycle");

    // Create issue, unassigned by default
    let created = client
        .create_issue(&project, "Task", &summary, None, None, None, None, &[])
        .expect("create_issue should succeed");
    let key = created["key"].as_str().expect("key missing").to_string();
    let _guard = IssueGuard::new(&key, creds);

    let account_id = client
        .get_myself()
        .expect("get_myself should succeed")["accountId"]
        .as_str()
        .expect("accountId missing")
        .to_string();

    // Assign to self
    client
        .assign_issue(&key, Some(&account_id))
        .expect("assign_issue should succeed");
    let issue = client.get_issue(&key).expect("get_issue should succeed");
    assert_eq!(issue["fields"]["assignee"]["accountId"], account_id);

    // Unassign
    client
        .assign_issue(&key, None)
        .expect("assign_issue(None) should succeed");
    let issue_after = client.get_issue(&key).expect("get_issue after unassign should succeed");
    assert!(
        issue_after["fields"]["assignee"].is_null(),
        "assignee should be null after unassigning"
    );
}

// ── Search ───────────────────────────────────────────────────────────────────

#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_search_simple() {
    let (client, creds) = setup();
    let project = project_key();
    let summary = e2e_summary("search-simple");

    let created = client
        .create_issue(&project, "Task", &summary, None, None, None, None, &[])
        .expect("create_issue should succeed");
    let key = created["key"].as_str().expect("key missing").to_string();
    let _guard = IssueGuard::new(&key, creds);

    // Search by exact key
    let jql = format!("issue = {key}");
    let results = search_expecting(&client, &jql, 10, Some("summary,status"), 1);

    let issues = results["issues"].as_array().expect("issues must be array");
    assert_eq!(issues.len(), 1, "should find exactly one issue");
    assert_eq!(issues[0]["key"], key);
    assert_eq!(issues[0]["fields"]["summary"], summary);
}

#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_search_complex() {
    let (client, creds) = setup();
    let project = project_key();
    let summary = e2e_summary("search-complex");

    let created = client
        .create_issue(&project, "Task", &summary, None, None, None, None, &[])
        .expect("create_issue should succeed");
    let key = created["key"].as_str().expect("key missing").to_string();
    let _guard = IssueGuard::new(&key, creds);

    // Multi-condition JQL: exact key + type + status + ORDER BY. Uses
    // search_expecting (see its doc comment) rather than raw text `summary ~`,
    // since even this exact-match form needs the search index to catch up.
    let issue = client.get_issue(&key).expect("get_issue should succeed");
    let status_name = issue["fields"]["status"]["name"]
        .as_str()
        .expect("status name missing")
        .to_string();

    let jql = format!(
        "issue = {key} AND issuetype = Task AND status = \"{status_name}\" ORDER BY created DESC"
    );
    let results = search_expecting(&client, &jql, 50, Some("summary,status,issuetype"), 1);

    let issues = results["issues"].as_array().expect("issues must be array");
    assert_eq!(issues.len(), 1, "complex search should return exactly our issue");
    assert_eq!(issues[0]["key"], key);
    assert_eq!(issues[0]["fields"]["issuetype"]["name"], "Task");
}

#[test]
#[ignore = "e2e: requires credentials and JIRA_E2E_PROJECT"]
fn e2e_search_pagination() {
    // Self-contained: creates two issues of its own and paginates over exactly
    // those two via `issue in (...)`, so the result set is unaffected by issues
    // created/deleted by other tests running concurrently.
    let (client, creds) = setup();
    let project = project_key();

    let created1 = client
        .create_issue(&project, "Task", &e2e_summary("pagination-1"), None, None, None, None, &[])
        .expect("create_issue (1) should succeed");
    let key1 = created1["key"].as_str().expect("key missing").to_string();
    let _guard1 = IssueGuard::new(&key1, creds.clone());

    let created2 = client
        .create_issue(&project, "Task", &e2e_summary("pagination-2"), None, None, None, None, &[])
        .expect("create_issue (2) should succeed");
    let key2 = created2["key"].as_str().expect("key missing").to_string();
    let _guard2 = IssueGuard::new(&key2, creds);

    let jql = format!("issue in ({key1}, {key2}) ORDER BY id ASC");

    // Page 1 — must return 1 issue and a nextPageToken. Uses search_expecting
    // (see its doc comment) since both fixture issues were just created and may
    // not be indexed for search yet.
    let page1 = search_expecting(&client, &jql, 1, Some("summary"), 1);

    let issues_p1 = page1["issues"].as_array().expect("issues must be array");
    assert_eq!(issues_p1.len(), 1, "page 1 should return exactly 1 issue");

    let next_token = page1["nextPageToken"]
        .as_str()
        .expect("nextPageToken must be present — query must have 2 issues")
        .to_string();

    // Page 2 — must return the other issue
    let page2 = client
        .search_issues(&jql, 1, Some(&next_token), Some("summary"))
        .expect("page 2 search should succeed");

    let issues_p2 = page2["issues"].as_array().expect("issues must be array");
    assert_eq!(issues_p2.len(), 1, "page 2 should return exactly 1 issue");

    let key_p1 = issues_p1[0]["key"].as_str().expect("key missing in p1");
    let key_p2 = issues_p2[0]["key"].as_str().expect("key missing in p2");
    assert_ne!(key_p1, key_p2, "page 2 must return a different issue than page 1");
    assert_eq!(key_p1, key1, "page 1 should return the first issue (ORDER BY id ASC)");
    assert_eq!(key_p2, key2, "page 2 should return the second issue (ORDER BY id ASC)");
}

// ── Cleanup (recovery) ───────────────────────────────────────────────────────

/// Finds and deletes all issues with the `[jira-cli-e2e]` prefix in the target project.
///
/// Run this after a test run where some tests panicked before their guards were
/// set up, or to clean up any issues left over from a previous interrupted session:
///
/// ```sh
/// JIRA_E2E_PROJECT=MER cargo test -p jira e2e_cleanup -- --ignored
/// ```
#[test]
#[ignore = "e2e: recovery — deletes all [jira-cli-e2e] issues in JIRA_E2E_PROJECT"]
fn e2e_cleanup() {
    let (client, _) = setup();
    let project = project_key();

    let jql = format!(
        "project = {project} AND summary ~ \"{E2E_CLEANUP_JQL_TERM}\" ORDER BY created ASC"
    );

    // Paginate through all results and delete each one.
    let mut page_token: Option<String> = None;
    let mut deleted = 0usize;
    let mut failures: Vec<(String, String)> = Vec::new();

    loop {
        let results = client
            .search_issues(&jql, 50, page_token.as_deref(), Some("summary"))
            .expect("cleanup search should succeed");

        let issues = results["issues"].as_array().expect("issues must be array");
        if issues.is_empty() {
            break;
        }

        for issue in issues {
            let key = issue["key"].as_str().expect("key missing");
            match client.delete_issue(key, true) {
                Ok(()) => {
                    deleted += 1;
                    println!("deleted {key}");
                }
                Err(e) => {
                    eprintln!("failed to delete {key}: {e}");
                    failures.push((key.to_string(), e.to_string()));
                }
            }
        }

        match results["nextPageToken"].as_str() {
            Some(token) => page_token = Some(token.to_string()),
            None => break,
        }
    }

    println!("e2e_cleanup: deleted {deleted} issue(s)");

    // Fail loudly (even without --nocapture) if any deletion failed, so a
    // systematic problem (e.g. missing DELETE_ISSUES permission) is visible
    // instead of silently reporting "deleted 0 issue(s)" as a passing test.
    assert!(
        failures.is_empty(),
        "{} issue(s) could not be deleted, e.g. {}: {}",
        failures.len(),
        failures[0].0,
        failures[0].1
    );
}
