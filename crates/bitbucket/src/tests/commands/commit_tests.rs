#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;

use super::{changed_files, changes, commit_diff, list_commits};
use crate::auth::Credentials;
use crate::client::BitbucketClient;
use crate::cli::CommitSelection;
use crate::endpoints::Changes;
use crate::error::CliError;
use crate::test_support::mock_server;

fn client(url: &str) -> BitbucketClient {
    let credentials = Credentials { access_token: "at".to_string(), expires_at: u64::MAX, scopes: vec![], refresh_token: None };
    BitbucketClient::new(&credentials).with_base_url(url)
}

#[test]
fn every_command_passes_its_arguments_and_returns_the_answer() {
    let (url, server) = mock_server(&[
        ("200 OK", r#"{"values":[{"hash":"abc"}]}"#),
        ("200 OK", r#"{"values":[{"status":"added"}]}"#),
        ("200 OK", "diff --git a/x b/x\n"),
    ]);
    let client = client(&url);

    let commits = list_commits(&client, "ws/repo", "feature/x", Some("src"), Some(2)).unwrap();
    let files = changed_files(&client, "ws/repo", Changes::OfCommit("abc"), Some(4)).unwrap();
    let diff = commit_diff(&client, "ws/repo", Changes::OfCommit("abc"), Some(1), Some("x")).unwrap();

    let requests = server.join().unwrap();
    assert_eq!(commits, json!({"values": [{"hash": "abc"}]}));
    assert_eq!(files, json!({"values": [{"status": "added"}]}));
    assert_eq!(diff, "diff --git a/x b/x\n");
    assert!(requests[0].starts_with("GET /repositories/ws/repo/commits/feature%2Fx?path=src&page=2 "), "got {}", requests[0]);
    assert!(requests[1].starts_with("GET /repositories/ws/repo/diffstat/abc?page=4 "), "got {}", requests[1]);
    assert!(requests[2].starts_with("GET /repositories/ws/repo/diff/abc?context=1&path=x "), "got {}", requests[2]);
}

#[test]
fn a_404_names_the_revision_and_hides_bitbuckets_body() {
    // For an unknown repository Bitbucket answers with a whole HTML page.
    let page = "<!DOCTYPE html><html></html>";
    let (url, server) = mock_server(&[("404 Not Found", page), ("404 Not Found", page), ("404 Not Found", page)]);
    let client = client(&url);

    let errors = [
        list_commits(&client, "ws/repo", "gone", None, None).unwrap_err(),
        changed_files(&client, "ws/repo", Changes::OfCommit("gone"), None).unwrap_err(),
        commit_diff(&client, "ws/repo", Changes::OfCommit("gone"), None, None).unwrap_err(),
    ];

    server.join().unwrap();
    for err in errors {
        assert!(
            matches!(&err, CliError::RevisionNotFound { repository, revision } if repository == "ws/repo" && revision == "gone"),
            "got {err:?}"
        );
        assert!(!err.to_string().contains("DOCTYPE"), "got {err}");
    }
}

#[test]
fn other_statuses_are_reported_as_they_are() {
    let (url, server) = mock_server(&[("403 Forbidden", "no scope"), ("500 Internal Server Error", "boom"), ("403 Forbidden", "no scope")]);
    let client = client(&url);

    let errors = [
        list_commits(&client, "ws/repo", "HEAD", None, None).unwrap_err(),
        changed_files(&client, "ws/repo", Changes::OfCommit("HEAD"), None).unwrap_err(),
        commit_diff(&client, "ws/repo", Changes::OfCommit("HEAD"), None, None).unwrap_err(),
    ];

    server.join().unwrap();
    for (err, status) in errors.iter().zip(["403", "500", "403"]) {
        assert!(matches!(err, CliError::ApiRequestFailed { reason } if reason.contains(status)), "got {err:?}");
    }
}

#[test]
fn a_range_is_refused_before_any_request() {
    // Bitbucket reads A..B in the opposite order to git: `old..new` answers
    // with an empty diff instead of an error.
    let (url, server) = mock_server(&[]);
    let client = client(&url);

    for range in ["main..dev", "main...dev", "main..", "..dev"] {
        for err in [
            changed_files(&client, "ws/repo", Changes::OfCommit(range), None).unwrap_err(),
            commit_diff(&client, "ws/repo", Changes::OfCommit(range), None, None).unwrap_err(),
        ] {
            assert!(matches!(&err, CliError::CommitRangeNotSupported { value, .. } if value == range), "got {err:?}");
        }
    }

    assert!(server.join().unwrap().is_empty(), "no request may reach the server");
}

#[test]
fn the_range_error_says_what_to_run_instead() {
    let err = CliError::CommitRangeNotSupported { repository: "ws/repo".to_string(), value: "main..dev".to_string() };

    assert_eq!(
        err.to_string(),
        "'main..dev' is a range of commits, which Bitbucket reads in the opposite order to git. Nothing was \
         sent. For A..B pass --from A --to B; for A...B add --only-changes-of-to. To see what one commit \
         changed pass its hash, found with: bitbucket commit list ws/repo --revision <branch> \
         --select values.hash,values.summary.raw,next. \
         For what a pull request changes use: bitbucket pr diff ws/repo <pull request id>"
    );
}

#[test]
fn a_malformed_repository_is_refused_before_any_request() {
    let (url, server) = mock_server(&[]);
    let client = client(&url);

    for err in [
        list_commits(&client, "repo", "HEAD", None, None).unwrap_err(),
        changed_files(&client, "repo", Changes::OfCommit("HEAD"), None).unwrap_err(),
        commit_diff(&client, "repo", Changes::OfCommit("HEAD"), None, None).unwrap_err(),
    ] {
        assert!(matches!(err, CliError::InvalidRepository { .. }), "got {err:?}");
    }

    assert!(server.join().unwrap().is_empty(), "no request may reach the server");
}

#[test]
fn empty_results_are_not_errors() {
    // What Bitbucket answers for a --path nothing touched.
    let (url, server) = mock_server(&[("200 OK", r#"{"values":[],"size":0}"#), ("200 OK", "")]);
    let client = client(&url);

    let commits = list_commits(&client, "ws/repo", "HEAD", Some("nope"), None).unwrap();
    let diff = commit_diff(&client, "ws/repo", Changes::OfCommit("HEAD"), None, Some("nope")).unwrap();

    server.join().unwrap();
    assert_eq!(commits, json!({"values": [], "size": 0}));
    assert_eq!(diff, "");
}

#[test]
fn an_empty_or_dot_commit_error_names_the_commit_and_where_to_find_one() {
    // An empty shell variable is the likely cause; nothing is sent.
    let (url, server) = mock_server(&[]);
    let client = client(&url);

    for err in [
        changed_files(&client, "ws/repo", Changes::OfCommit(""), None).unwrap_err(),
        commit_diff(&client, "ws/repo", Changes::OfCommit(""), None, None).unwrap_err(),
    ] {
        assert_eq!(
            err.to_string(),
            "'' can't be used in a workspace slug, a repository slug, a branch, tag or commit, or a file path: \
             it would not stay one part of the API path (empty, '.' and '..' are refused). Nothing was \
             sent. Pass the repository as <workspace>/<repo_slug>, e.g. acme/website (list them with \
             `bitbucket repo list <workspace>`), a commit hash from \
             `bitbucket commit list <workspace>/<repo_slug> --select values.hash,values.summary.raw,next`, \
             and file paths relative to the repository root, e.g. src/main.rs"
        );
    }

    assert!(server.join().unwrap().is_empty(), "no request may reach the server");
}

// --- --from/--to (#301) ---

fn selection(commit: Option<&str>, from: Option<&str>, to: Option<&str>, only_changes_of_to: bool) -> CommitSelection {
    CommitSelection {
        commit: commit.map(str::to_string),
        from: from.map(str::to_string),
        to: to.map(str::to_string),
        only_changes_of_to,
    }
}

#[test]
fn the_flags_choose_between_one_commit_and_a_comparison() {
    assert_eq!(changes(&selection(Some("abc"), None, None, false)).unwrap(), Changes::OfCommit("abc"));
    assert_eq!(
        changes(&selection(None, Some("main"), Some("dev"), true)).unwrap(),
        Changes::Between { from: "main", to: "dev", only_changes_of_to: true }
    );
    assert_eq!(
        changes(&selection(None, Some("main"), Some("dev"), false)).unwrap(),
        Changes::Between { from: "main", to: "dev", only_changes_of_to: false }
    );
    // clap refuses these; the handler must not guess either.
    for incomplete in [selection(None, None, None, false), selection(None, Some("main"), None, false), selection(None, None, Some("dev"), false)] {
        assert!(matches!(changes(&incomplete), Err(CliError::Internal(_))));
    }
}

#[test]
fn a_comparison_goes_from_from_to_to() {
    // Regression guard: Bitbucket's order is <to>..<from>. The other way round
    // it answers 200 with every change reversed.
    let (url, server) = mock_server(&[("200 OK", r#"{"values":[]}"#), ("200 OK", "diff")]);
    let client = client(&url);
    let between = Changes::Between { from: "old", to: "new", only_changes_of_to: false };

    changed_files(&client, "ws/repo", between, None).unwrap();
    commit_diff(&client, "ws/repo", between, None, None).unwrap();

    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("GET /repositories/ws/repo/diffstat/new..old?topic=false "), "got {}", requests[0]);
    assert!(requests[1].starts_with("GET /repositories/ws/repo/diff/new..old?topic=false "), "got {}", requests[1]);
}

#[test]
fn a_404_on_a_comparison_names_both_revisions() {
    let (url, server) = mock_server(&[("404 Not Found", "<!DOCTYPE html>"), ("404 Not Found", "<!DOCTYPE html>")]);
    let client = client(&url);
    let between = Changes::Between { from: "v1.0", to: "my $(x)", only_changes_of_to: false };

    let errors = [
        changed_files(&client, "ws/repo", between, None).unwrap_err(),
        commit_diff(&client, "ws/repo", between, None, None).unwrap_err(),
    ];

    server.join().unwrap();
    for err in errors {
        assert_eq!(
            err.to_string(),
            "can't compare 'v1.0' with 'my $(x)' in ws/repo: at least one of them is not a branch, tag or commit \
             there, or this identity cannot see the repository. Check each one with: \
             bitbucket commit list ws/repo --revision v1.0 --select values.hash and \
             bitbucket commit list ws/repo --revision 'my $(x)' --select values.hash. \
             List the branches with: bitbucket branch list ws/repo --select values.name,next. \
             If that fails too, check the repository name with: bitbucket repo list ws --select values.slug,next"
        );
    }
}

#[test]
fn ranges_inside_from_or_to_are_refused_before_any_request() {
    let (url, server) = mock_server(&[]);
    let client = client(&url);

    for (from, to) in [("a..b", "main"), ("main", "a...b")] {
        let between = Changes::Between { from, to, only_changes_of_to: false };
        let range = if from == "main" { to } else { from };
        for err in [
            changed_files(&client, "ws/repo", between, None).unwrap_err(),
            commit_diff(&client, "ws/repo", between, None, None).unwrap_err(),
        ] {
            assert!(matches!(&err, CliError::CommitRangeNotSupported { value, .. } if value == range), "got {err:?}");
        }
    }

    assert!(server.join().unwrap().is_empty(), "no request may reach the server");
}

#[test]
fn other_statuses_on_a_comparison_are_reported_as_they_are() {
    let (url, server) = mock_server(&[("403 Forbidden", "no scope"), ("500 Internal Server Error", "boom")]);
    let client = client(&url);
    let between = Changes::Between { from: "main", to: "dev", only_changes_of_to: false };

    let errors = [
        changed_files(&client, "ws/repo", between, None).unwrap_err(),
        commit_diff(&client, "ws/repo", between, None, None).unwrap_err(),
    ];

    server.join().unwrap();
    for (err, status) in errors.iter().zip(["403", "500"]) {
        assert!(matches!(err, CliError::ApiRequestFailed { reason } if reason.contains(status)), "got {err:?}");
    }
}
