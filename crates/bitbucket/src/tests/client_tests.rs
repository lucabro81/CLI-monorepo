#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Issue #240: every request goes through `send`, which renews a token
//! answered 401 once and repeats the request with the new one.

use std::cell::RefCell;
use std::rc::Rc;

use super::{ClientError, BitbucketClient};
use crate::auth::Credentials;
use crate::endpoints::Changes;
use crate::error::CliError;
use crate::test_support::mock_server;

const REVOKED: &str = r#"{"error":"token revoked"}"#;

fn credentials() -> Credentials {
    Credentials {
        access_token: "at-revoked".to_string(),
        expires_at: u64::MAX,
        scopes: vec![],
        refresh_token: Some("rt".to_string()),
    }
}

/// A client against `url` whose renewer records the rejected tokens and answers `result` once.
fn client(url: &str, result: Result<&str, CliError>) -> (BitbucketClient, Rc<RefCell<Vec<String>>>) {
    let rejected = Rc::new(RefCell::new(vec![]));
    let log = Rc::clone(&rejected);
    let result = RefCell::new(Some(result.map(str::to_string)));
    let client = BitbucketClient::new(&credentials()).with_base_url(url).with_renewer(Box::new(move |token: &str| {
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

    let value = client.get_current_user().unwrap();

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

    client.create_branch("ws", "repo", &serde_json::json!({"name": "b"})).unwrap();

    let requests = server.join().unwrap();
    assert!(requests[1].starts_with("POST "), "got {}", requests[1]);
    assert_eq!(requests[0].split("\r\n\r\n").nth(1), requests[1].split("\r\n\r\n").nth(1));
    assert!(requests[1].ends_with(r#"{"name":"b"}"#), "got {}", requests[1]);
}

#[test]
fn a_retried_delete_succeeds_with_the_new_token() {
    let (url, server) = mock_server(&[("401 Unauthorized", REVOKED), ("204 No Content", "")]);
    let (client, _) = client(&url, Ok("at-fresh"));

    client.delete_repository("ws", "repo").unwrap();

    let requests = server.join().unwrap();
    assert!(requests[1].starts_with("DELETE "), "got {}", requests[1]);
    assert_eq!(bearer(&requests[1]), "at-fresh");
}

#[test]
fn a_second_401_is_returned_as_a_status_error_without_renewing_again() {
    let (url, server) = mock_server(&[("401 Unauthorized", REVOKED), ("401 Unauthorized", REVOKED)]);
    let (client, rejected) = client(&url, Ok("at-fresh"));

    let err = client.get_current_user().unwrap_err();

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

    let err = client.get_current_user().unwrap_err();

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

    let err = client.get_current_user().unwrap_err();

    server.join().unwrap();
    assert!(matches!(err, ClientError::Status { status: 403, .. }), "got {err:?}");
    assert!(rejected.borrow().is_empty());
}

#[test]
fn without_a_renewer_a_401_is_returned_as_is() {
    let (url, server) = mock_server(&[("401 Unauthorized", REVOKED)]);
    let client = BitbucketClient::new(&credentials()).with_base_url(&url);

    let err = client.get_current_user().unwrap_err();

    server.join().unwrap();
    assert!(matches!(err, ClientError::Status { status: 401, .. }), "got {err:?}");
}

// --- caller values in paths and queries (#286) ---
// Regression tests: workspace/repo slugs went into paths raw (`..`, `/`, `?`
// reached other endpoints) and pr diff's path / pr list's state went into the
// query raw (`&` added parameters, `#` cut the URL).

#[test]
fn a_dot_dot_repo_slug_fails_before_any_request() {
    let (url, server) = mock_server(&[]);
    let (client, _) = client(&url, Ok("unused"));

    let result = client.delete_repository("ws", "..");

    assert!(server.join().unwrap().is_empty(), "no request may reach the server");
    match result {
        Err(ClientError::InvalidPathSegment(e)) => assert_eq!(e.value, ".."),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn slugs_with_slash_or_question_mark_stay_one_segment() {
    let (url, server) = mock_server(&[("404 Not Found", "{}")]);
    let (client, _) = client(&url, Ok("unused"));

    let _ = client.get_repository("ws/../other", "a?b");

    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("GET /repositories/ws%2F..%2Fother/a%3Fb "), "got {}", requests[0]);
}

#[test]
fn diff_path_and_pr_state_are_query_values() {
    let (url, server) = mock_server(&[("200 OK", "diff"), ("200 OK", "{}")]);
    let (client, _) = client(&url, Ok("unused"));

    client.get_pull_request_diff("ws", "repo", 7, Some(3), Some("src/a&b.rs#x")).unwrap();
    client.list_pull_requests("ws", "repo", Some("OPEN&page=9"), None).unwrap();

    let requests = server.join().unwrap();
    assert!(
        requests[0].starts_with("GET /repositories/ws/repo/pullrequests/7/diff?context=3&path=src%2Fa%26b.rs%23x "),
        "got {}",
        requests[0]
    );
    assert!(
        requests[1].starts_with("GET /repositories/ws/repo/pullrequests?state=OPEN%26page%3D9 "),
        "got {}",
        requests[1]
    );
}

#[test]
fn plain_slugs_keep_today_s_paths() {
    let (url, server) = mock_server(&[("200 OK", "{}"), ("200 OK", "{}"), ("200 OK", "{}")]);
    let (client, _) = client(&url, Ok("unused"));

    client.get_repository("ws", "my-repo").unwrap();
    client.list_pull_requests("ws", "my-repo", Some("OPEN"), Some(2)).unwrap();
    client.list_workspace_members("ws", None).unwrap();

    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("GET /repositories/ws/my-repo "), "got {}", requests[0]);
    assert!(requests[1].starts_with("GET /repositories/ws/my-repo/pullrequests?state=OPEN&page=2 "), "got {}", requests[1]);
    assert!(requests[2].starts_with("GET /workspaces/ws/members "), "got {}", requests[2]);
}

// --- repo source (#295) ---

#[test]
fn source_listing_of_the_root_ends_with_a_slash_and_asks_100_entries() {
    // Bitbucket answers 404 for `/src/<rev>` without the trailing slash, and
    // its default page holds only 10 entries.
    let (url, server) = mock_server(&[("200 OK", "{}")]);
    let (client, _) = client(&url, Ok("unused"));

    client.list_source("ws", "repo", "HEAD", "", None, None).unwrap();

    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("GET /repositories/ws/repo/src/HEAD/?pagelen=100 "), "got {}", requests[0]);
}

#[test]
fn source_listing_keeps_nested_paths_and_encodes_the_cursor() {
    let (url, server) = mock_server(&[("200 OK", "{}")]);
    let (client, _) = client(&url, Ok("unused"));

    client.list_source("ws", "repo", "a1b2c3d", "/src/my dir//sub/", Some(3), Some("8x&hd")).unwrap();

    let requests = server.join().unwrap();
    assert!(
        requests[0].starts_with("GET /repositories/ws/repo/src/a1b2c3d/src/my%20dir/sub/?pagelen=100&max_depth=3&page=8x%26hd "),
        "got {}",
        requests[0]
    );
}

#[test]
fn source_meta_and_raw_file_paths() {
    let (url, server) = mock_server(&[("200 OK", r#"{"type":"commit_file"}"#), ("200 OK", "fn main() {}\n")]);
    let (client, _) = client(&url, Ok("unused"));

    let meta = client.get_source_meta("ws", "repo", "HEAD", "src/a?b#c.rs").unwrap();
    let bytes = client.get_source_file("ws", "repo", "HEAD", "src/main.rs").unwrap();

    let requests = server.join().unwrap();
    assert_eq!(meta, serde_json::json!({"type": "commit_file"}));
    assert_eq!(bytes, b"fn main() {}\n");
    assert!(requests[0].starts_with("GET /repositories/ws/repo/src/HEAD/src/a%3Fb%23c.rs?format=meta "), "got {}", requests[0]);
    assert!(requests[1].starts_with("GET /repositories/ws/repo/src/HEAD/src/main.rs "), "got {}", requests[1]);
}

#[test]
fn source_paths_refuse_dot_dot_before_any_request() {
    // #286: `..` in a file path must not climb to another endpoint.
    let (url, server) = mock_server(&[]);
    let (client, _) = client(&url, Ok("unused"));

    let results = [
        client.get_source_file("ws", "repo", "HEAD", "src/../../../pullrequests").map(|_| ()),
        client.get_source_meta("ws", "repo", "HEAD", "./x").map(|_| ()),
        client.list_source("ws", "repo", "..", "", None, None).map(|_| ()),
    ];

    assert!(server.join().unwrap().is_empty(), "no request may reach the server");
    for result in results {
        assert!(matches!(result, Err(ClientError::InvalidPathSegment(_))), "got {result:?}");
    }
}

#[test]
fn source_file_error_status_is_returned() {
    let (url, server) = mock_server(&[("404 Not Found", r#"{"error":{"message":"No such file or directory: x"}}"#)]);
    let (client, _) = client(&url, Ok("unused"));

    let err = client.get_source_file("ws", "repo", "HEAD", "x").unwrap_err();

    server.join().unwrap();
    assert!(matches!(err, ClientError::Status { status: 404, ref body } if body.contains("No such file")), "got {err:?}");
}

#[test]
fn branch_and_tag_names_with_a_slash_stay_one_segment() {
    let (url, server) = mock_server(&[("200 OK", "{}"), ("200 OK", "{}")]);
    let (client, _) = client(&url, Ok("unused"));

    client.get_branch("ws", "repo", "feature/AGN-1").unwrap();
    client.get_tag("ws", "repo", "release/1.0").unwrap();

    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("GET /repositories/ws/repo/refs/branches/feature%2FAGN-1 "), "got {}", requests[0]);
    assert!(requests[1].starts_with("GET /repositories/ws/repo/refs/tags/release%2F1.0 "), "got {}", requests[1]);
}

// --- commit (#297) ---

#[test]
fn commit_paths_without_options() {
    let (url, server) = mock_server(&[("200 OK", r#"{"values":[]}"#), ("200 OK", r#"{"values":[]}"#), ("200 OK", "diff --git a/x b/x\n")]);
    let (client, _) = client(&url, Ok("unused"));

    let commits = client.list_commits("ws", "repo", "HEAD", None, None).unwrap();
    client.list_commit_changed_files("ws", "repo", Changes::OfCommit("a1b2c3d"), None).unwrap();
    let diff = client.get_commit_diff("ws", "repo", Changes::OfCommit("a1b2c3d"), None, None).unwrap();

    let requests = server.join().unwrap();
    assert_eq!(commits, serde_json::json!({"values": []}));
    assert_eq!(diff, "diff --git a/x b/x\n");
    assert!(requests[0].starts_with("GET /repositories/ws/repo/commits/HEAD "), "got {}", requests[0]);
    assert!(requests[1].starts_with("GET /repositories/ws/repo/diffstat/a1b2c3d "), "got {}", requests[1]);
    assert!(requests[2].starts_with("GET /repositories/ws/repo/diff/a1b2c3d "), "got {}", requests[2]);
}

#[test]
fn commit_paths_encode_the_revision_and_the_options() {
    let (url, server) = mock_server(&[("200 OK", "{}"), ("200 OK", "{}"), ("200 OK", "")]);
    let (client, _) = client(&url, Ok("unused"));

    client.list_commits("ws", "repo", "feature/x?y", Some("src/a&b.rs"), Some(2)).unwrap();
    client.list_commit_changed_files("ws", "repo", Changes::OfCommit("feature/x"), Some(3)).unwrap();
    client.get_commit_diff("ws", "repo", Changes::OfCommit("feature/x"), Some(0), Some("src/a&b.rs#x")).unwrap();

    let requests = server.join().unwrap();
    assert!(
        requests[0].starts_with("GET /repositories/ws/repo/commits/feature%2Fx%3Fy?path=src%2Fa%26b.rs&page=2 "),
        "got {}",
        requests[0]
    );
    assert!(requests[1].starts_with("GET /repositories/ws/repo/diffstat/feature%2Fx?page=3 "), "got {}", requests[1]);
    assert!(
        requests[2].starts_with("GET /repositories/ws/repo/diff/feature%2Fx?context=0&path=src%2Fa%26b.rs%23x "),
        "got {}",
        requests[2]
    );
}

#[test]
fn commit_revisions_refuse_dot_dot_before_any_request() {
    let (url, server) = mock_server(&[]);
    let (client, _) = client(&url, Ok("unused"));

    let results = [
        client.list_commits("ws", "repo", "..", None, None).map(|_| ()),
        client.list_commit_changed_files("ws", "repo", Changes::OfCommit("."), None).map(|_| ()),
        client.get_commit_diff("ws", "repo", Changes::OfCommit(""), None, None).map(|_| ()),
    ];

    assert!(server.join().unwrap().is_empty(), "no request may reach the server");
    for result in results {
        assert!(matches!(result, Err(ClientError::InvalidPathSegment(_))), "got {result:?}");
    }
}

// --- commit --from/--to (#301) ---

#[test]
fn comparing_puts_to_first_and_asks_for_the_two_states() {
    // Bitbucket's spec is the opposite of git's: `<to>..<from>` is what turns
    // `from` into `to`. Without `topic=false` it would answer as a pull
    // request does, leaving out what only `from` has.
    let (url, server) = mock_server(&[("200 OK", "{}"), ("200 OK", "")]);
    let (client, _) = client(&url, Ok("unused"));
    let changes = Changes::Between { from: "release/1.0", to: "feature/x?y", only_changes_of_to: false };

    client.list_commit_changed_files("ws", "repo", changes, Some(2)).unwrap();
    client.get_commit_diff("ws", "repo", changes, Some(0), Some("src/a&b.rs")).unwrap();

    let requests = server.join().unwrap();
    assert!(
        requests[0].starts_with("GET /repositories/ws/repo/diffstat/feature%2Fx%3Fy..release%2F1.0?topic=false&page=2 "),
        "got {}",
        requests[0]
    );
    assert!(
        requests[1].starts_with("GET /repositories/ws/repo/diff/feature%2Fx%3Fy..release%2F1.0?topic=false&context=0&path=src%2Fa%26b.rs "),
        "got {}",
        requests[1]
    );
}

#[test]
fn comparing_only_changes_of_to_asks_for_the_pull_request_view() {
    let (url, server) = mock_server(&[("200 OK", "{}"), ("200 OK", "")]);
    let (client, _) = client(&url, Ok("unused"));
    let changes = Changes::Between { from: "main", to: "dev", only_changes_of_to: true };

    client.list_commit_changed_files("ws", "repo", changes, None).unwrap();
    client.get_commit_diff("ws", "repo", changes, None, None).unwrap();

    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("GET /repositories/ws/repo/diffstat/dev..main?topic=true "), "got {}", requests[0]);
    assert!(requests[1].starts_with("GET /repositories/ws/repo/diff/dev..main?topic=true "), "got {}", requests[1]);
}

#[test]
fn compared_revisions_refuse_dot_segments_before_any_request() {
    let (url, server) = mock_server(&[]);
    let (client, _) = client(&url, Ok("unused"));

    for (from, to) in [(".", "main"), ("main", "."), ("", "main"), ("main", "..")] {
        let changes = Changes::Between { from, to, only_changes_of_to: false };
        let result = client.get_commit_diff("ws", "repo", changes, None, None);
        assert!(matches!(result, Err(ClientError::InvalidPathSegment(_))), "got {result:?}");
    }

    assert!(server.join().unwrap().is_empty(), "no request may reach the server");
}
