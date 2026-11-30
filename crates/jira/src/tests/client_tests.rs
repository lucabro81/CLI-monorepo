#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Issue #240: every request goes through `send`, which renews a token
//! answered 401 once and repeats the request with the new one.

use std::cell::RefCell;
use std::rc::Rc;

use super::{link_id_from_location, ClientError, JiraClient};
use crate::auth::Credentials;
use crate::error::CliError;
use crate::test_support::mock_server;

const REVOKED: &str = r#"{"error":"token revoked"}"#;

fn credentials() -> Credentials {
    Credentials {
        access_token: "at-revoked".to_string(),
        refresh_token: Some("rt".to_string()),
        expires_at: u64::MAX,
        cloud_id: "cid".to_string(),
        site_url: None,
    }
}

/// A client against `url` whose renewer records the rejected tokens and answers `result` once.
fn client(url: &str, result: Result<&str, CliError>) -> (JiraClient, Rc<RefCell<Vec<String>>>) {
    let rejected = Rc::new(RefCell::new(vec![]));
    let log = Rc::clone(&rejected);
    let result = RefCell::new(Some(result.map(str::to_string)));
    let client = JiraClient::new(&credentials()).with_base_url(url).with_renewer(Box::new(move |token: &str| {
        log.borrow_mut().push(token.to_string());
        result.borrow_mut().take().expect("renewed twice")
    }));
    (client, rejected)
}

fn bearer(request: &str) -> String {
    let lower = request.to_ascii_lowercase();
    let start = lower.find("authorization: bearer ").unwrap() + "authorization: bearer ".len();
    request[start..].lines().next().unwrap().to_string()
}

fn expired_login() -> CliError {
    CliError::UserLoginExpired { reason: "400: invalid_grant".to_string(), id: "alice".to_string() }
}

#[test]
fn a_401_renews_once_and_repeats_a_get_with_the_new_token() {
    let (url, server) = mock_server(&[("401 Unauthorized", REVOKED), ("200 OK", r#"{"ok":true}"#)]);
    let (client, rejected) = client(&url, Ok("at-fresh"));

    let value = client.get_myself().unwrap();

    let requests = server.join().unwrap();
    assert_eq!(value, serde_json::json!({"ok": true}));
    assert_eq!(*rejected.borrow(), ["at-revoked"]);
    assert_eq!((bearer(&requests[0]), bearer(&requests[1])), ("at-revoked".to_string(), "at-fresh".to_string()));
    assert_eq!(requests[0].lines().next(), requests[1].lines().next());
    assert_eq!(client.access_token(), "at-fresh");
}

#[test]
fn a_retried_post_sends_the_same_body_again() {
    let (url, server) = mock_server(&[("401 Unauthorized", REVOKED), ("200 OK", "{}")]);
    let (client, _) = client(&url, Ok("at-fresh"));

    client.apply_transition("KEY-1", "31").unwrap();

    let requests = server.join().unwrap();
    assert!(requests[1].starts_with("POST "), "got {}", requests[1]);
    assert_eq!(requests[0].split("\r\n\r\n").nth(1), requests[1].split("\r\n\r\n").nth(1));
    assert!(requests[1].ends_with(r#"{"transition":{"id":"31"}}"#), "got {}", requests[1]);
}

#[test]
fn a_retried_delete_succeeds_with_the_new_token() {
    let (url, server) = mock_server(&[("401 Unauthorized", REVOKED), ("204 No Content", "")]);
    let (client, _) = client(&url, Ok("at-fresh"));

    client.delete_comment("KEY-1", "10").unwrap();

    let requests = server.join().unwrap();
    assert!(requests[1].starts_with("DELETE "), "got {}", requests[1]);
    assert_eq!(bearer(&requests[1]), "at-fresh");
}

#[test]
fn a_second_401_is_returned_as_a_status_error_without_renewing_again() {
    let (url, server) = mock_server(&[("401 Unauthorized", REVOKED), ("401 Unauthorized", REVOKED)]);
    let (client, rejected) = client(&url, Ok("at-fresh"));

    let err = client.get_myself().unwrap_err();

    server.join().unwrap();
    assert!(matches!(err, ClientError::Status { status: 401, ref body } if body == REVOKED), "got {err:?}");
    assert_eq!(rejected.borrow().len(), 1);
}

#[test]
fn a_refused_renewal_is_returned_as_the_renewal_error() {
    // Issue #240: the person ended their session, so the refresh is refused
    // too; the error must reach the user as UserLoginExpired (exit 3).
    let (url, server) = mock_server(&[("401 Unauthorized", REVOKED)]);
    let (client, _) = client(&url, Err(expired_login()));

    let err = client.get_myself().unwrap_err();

    server.join().unwrap();
    match err {
        ClientError::Renewal(e) => assert!(matches!(*e, CliError::UserLoginExpired { ref id, .. } if id == "alice")),
        other => panic!("expected Renewal, got {other:?}"),
    }
}

#[test]
fn other_errors_do_not_renew() {
    let (url, server) = mock_server(&[("403 Forbidden", "{}")]);
    let (client, rejected) = client(&url, Ok("unused"));

    let err = client.get_myself().unwrap_err();

    server.join().unwrap();
    assert!(matches!(err, ClientError::Status { status: 403, .. }), "got {err:?}");
    assert!(rejected.borrow().is_empty());
}

#[test]
fn without_a_renewer_a_401_is_returned_as_is() {
    let (url, server) = mock_server(&[("401 Unauthorized", REVOKED)]);
    let client = JiraClient::new(&credentials()).with_base_url(&url);

    let err = client.get_myself().unwrap_err();

    server.join().unwrap();
    assert!(matches!(err, ClientError::Status { status: 401, .. }), "got {err:?}");
}

// --- issue links (#279) ---

/// `mock_server` writes `status` right after "HTTP/1.1 ", so a header can ride along on it.
const CREATED_WITH_LOCATION: &str =
    "201 Created\r\nLocation: https://api.atlassian.com/ex/jira/cid/rest/api/3/issueLink/35660";

fn body(request: &str) -> serde_json::Value {
    serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap()
}

#[test]
fn create_issue_link_posts_the_body_and_returns_the_id_from_location() {
    let (url, server) = mock_server(&[(CREATED_WITH_LOCATION, "")]);
    let (client, _) = client(&url, Ok("unused"));
    let link = serde_json::json!({"type": {"name": "Blocks"}, "inwardIssue": {"key": "A-1"}, "outwardIssue": {"key": "B-2"}});

    let id = client.create_issue_link(&link).unwrap();

    let requests = server.join().unwrap();
    assert_eq!(id.as_deref(), Some("35660"));
    assert!(requests[0].starts_with("POST /rest/api/3/issueLink "), "got {}", requests[0]);
    assert_eq!(body(&requests[0]), link);
}

#[test]
fn create_issue_link_without_location_returns_no_id() {
    let (url, server) = mock_server(&[("201 Created", "")]);
    let (client, _) = client(&url, Ok("unused"));

    let id = client.create_issue_link(&serde_json::json!({})).unwrap();

    server.join().unwrap();
    assert_eq!(id, None);
}

#[test]
fn list_issue_link_types_gets_the_link_type_endpoint() {
    let (url, server) = mock_server(&[("200 OK", r#"{"issueLinkTypes":[]}"#)]);
    let (client, _) = client(&url, Ok("unused"));

    let value = client.list_issue_link_types().unwrap();

    let requests = server.join().unwrap();
    assert_eq!(value, serde_json::json!({"issueLinkTypes": []}));
    assert!(requests[0].starts_with("GET /rest/api/3/issueLinkType "), "got {}", requests[0]);
}

#[test]
fn delete_issue_link_deletes_by_id() {
    let (url, server) = mock_server(&[("204 No Content", "")]);
    let (client, _) = client(&url, Ok("unused"));

    client.delete_issue_link("35660").unwrap();

    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("DELETE /rest/api/3/issueLink/35660 "), "got {}", requests[0]);
}

#[test]
fn create_issue_with_links_adds_them_under_update_issuelinks() {
    // Verified live: outwardIssue=X on the new issue reads "NEW <outward> X".
    let (url, server) = mock_server(&[("201 Created", r#"{"id":"1","key":"K-3","self":"s"}"#)]);
    let (client, _) = client(&url, Ok("unused"));
    let links = [("Relates".to_string(), "K-1".to_string()), ("Blocks".to_string(), "K-2".to_string())];

    client.create_issue("K", "Task", "s", None, None, None, None, &links).unwrap();

    let requests = server.join().unwrap();
    assert_eq!(
        body(&requests[0])["update"],
        serde_json::json!({"issuelinks": [
            {"add": {"type": {"name": "Relates"}, "outwardIssue": {"key": "K-1"}}},
            {"add": {"type": {"name": "Blocks"}, "outwardIssue": {"key": "K-2"}}}
        ]})
    );
}

#[test]
fn create_issue_without_links_sends_no_update() {
    let (url, server) = mock_server(&[("201 Created", r#"{"id":"1","key":"K-3","self":"s"}"#)]);
    let (client, _) = client(&url, Ok("unused"));

    client.create_issue("K", "Task", "s", None, None, None, None, &[]).unwrap();

    let requests = server.join().unwrap();
    assert!(body(&requests[0]).get("update").is_none(), "got {}", requests[0]);
}

#[test]
fn link_id_from_location_takes_the_last_path_segment() {
    assert_eq!(
        link_id_from_location("https://api.atlassian.com/ex/jira/abc/rest/api/3/issueLink/35660").as_deref(),
        Some("35660")
    );
}

#[test]
fn link_id_from_location_ignores_a_trailing_slash() {
    assert_eq!(link_id_from_location("https://x/rest/api/3/issueLink/35660/").as_deref(), Some("35660"));
}

#[test]
fn link_id_from_location_rejects_a_url_without_an_id() {
    assert_eq!(link_id_from_location("https://x/rest/api/3/issueLink/"), None);
    assert_eq!(link_id_from_location(""), None);
}


// --- caller values in paths (#286) ---
// Regression tests: values were put into paths raw, so `../../KAN-2` turned
// comment remove into DELETE /issue/KAN-2, and `?` moved the path into the query.

#[test]
fn a_traversal_comment_id_stays_inside_the_comment_path() {
    // Before #286 this sent DELETE /rest/api/3/issue/KAN-2: the whole issue.
    let (url, server) = mock_server(&[("404 Not Found", "{}")]);
    let (client, _) = client(&url, Ok("unused"));

    let _ = client.delete_comment("KAN-1", "../../KAN-2");

    let requests = server.join().unwrap();
    assert!(
        requests[0].starts_with("DELETE /rest/api/3/issue/KAN-1/comment/..%2F..%2FKAN-2 "),
        "got {}",
        requests[0]
    );
}

#[test]
fn a_dot_dot_comment_id_fails_before_any_request() {
    let (url, server) = mock_server(&[]);
    let (client, _) = client(&url, Ok("unused"));

    let result = client.delete_comment("KAN-1", "..");

    assert!(server.join().unwrap().is_empty(), "no request may reach the server");
    match result {
        Err(ClientError::InvalidPathSegment(e)) => assert_eq!(e.value, ".."),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_dot_dot_issue_key_fails_before_any_request() {
    let (url, server) = mock_server(&[]);
    let (client, _) = client(&url, Ok("unused"));

    let result = client.get_issue("..");

    assert!(server.join().unwrap().is_empty());
    assert!(matches!(result, Err(ClientError::InvalidPathSegment(_))), "got {result:?}");
}

#[test]
fn a_key_with_a_slash_or_question_mark_stays_one_segment() {
    let (url, server) = mock_server(&[("200 OK", "{}"), ("200 OK", "{}")]);
    let (client, _) = client(&url, Ok("unused"));

    client.get_issue("KAN-1/comment").unwrap();
    client.get_issue("KAN-1?x=1").unwrap();

    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("GET /rest/api/3/issue/KAN-1%2Fcomment "), "got {}", requests[0]);
    assert!(requests[1].starts_with("GET /rest/api/3/issue/KAN-1%3Fx=1 "), "got {}", requests[1]);
}

#[test]
fn plain_keys_and_ids_keep_today_s_paths() {
    let (url, server) = mock_server(&[("200 OK", "{}"), ("204 No Content", ""), ("200 OK", "{}")]);
    let (client, _) = client(&url, Ok("unused"));

    client.get_issue("KAN-1").unwrap();
    client.delete_comment("KAN-1", "10012").unwrap();
    client.list_transitions_json("KAN-1").unwrap();

    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("GET /rest/api/3/issue/KAN-1 "), "got {}", requests[0]);
    assert!(requests[1].starts_with("DELETE /rest/api/3/issue/KAN-1/comment/10012 "), "got {}", requests[1]);
    assert!(requests[2].starts_with("GET /rest/api/3/issue/KAN-1/transitions "), "got {}", requests[2]);
}
