#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{build_create_body, decode_text, list_source, read_source, resolve_revision};
use crate::auth::Credentials;
use crate::client::BitbucketClient;
use crate::error::CliError;
use crate::test_support::mock_server;

fn client(url: &str) -> BitbucketClient {
    let credentials = Credentials { access_token: "at".to_string(), expires_at: u64::MAX, scopes: vec![], refresh_token: None };
    BitbucketClient::new(&credentials).with_base_url(url)
}

fn request_line(request: &str) -> &str {
    request.lines().next().unwrap()
}

#[test]
fn build_create_body_defaults_to_git_scm_only() {
    let body = build_create_body(None, false, None);

    assert_eq!(body, serde_json::json!({"scm": "git"}));
}

#[test]
fn build_create_body_includes_description_when_set() {
    let body = build_create_body(Some("my repo".to_string()), false, None);

    assert_eq!(body, serde_json::json!({"scm": "git", "description": "my repo"}));
}

#[test]
fn build_create_body_includes_is_private_when_true() {
    let body = build_create_body(None, true, None);

    assert_eq!(body, serde_json::json!({"scm": "git", "is_private": true}));
}

#[test]
fn build_create_body_includes_project_key_when_set() {
    let body = build_create_body(None, false, Some("PROJ".to_string()));

    assert_eq!(body, serde_json::json!({"scm": "git", "project": {"key": "PROJ"}}));
}

#[test]
fn build_create_body_combines_all_fields() {
    let body = build_create_body(Some("desc".to_string()), true, Some("PROJ".to_string()));

    assert_eq!(
        body,
        serde_json::json!({
            "scm": "git",
            "description": "desc",
            "is_private": true,
            "project": {"key": "PROJ"}
        })
    );
}

// --- repo source (#295) ---

const HASH: &str = "428c503ead951fc99c4135dd6a86fa2b5342ae10";
const BRANCH: &str = r#"{"name":"feature/x","target":{"type":"commit","hash":"428c503ead951fc99c4135dd6a86fa2b5342ae10"}}"#;
const FILE_META: &str = r#"{"path":"src/main.rs","type":"commit_file","size":14,"attributes":[]}"#;
const DIR_META: &str = r#"{"path":"src","type":"commit_directory"}"#;
const LISTING: &str = r#"{"values":[{"path":"src/main.rs","type":"commit_file","size":14}],"page":1,"pagelen":100}"#;
const NOT_FOUND: &str = r#"{"type":"error","error":{"message":"feature/x"}}"#;

#[test]
fn a_revision_without_a_slash_is_used_as_is() {
    let (url, server) = mock_server(&[]);

    for revision in ["HEAD", "main", "a1b2c3d", "v1.0"] {
        assert_eq!(resolve_revision(&client(&url), "ws/repo", revision).unwrap(), revision);
    }
    assert!(server.join().unwrap().is_empty(), "no lookup is needed");
}

#[test]
fn a_branch_with_a_slash_is_resolved_to_its_commit_hash() {
    // /src refuses `feature/x` even percent-encoded ("Commit not found",
    // shas ["feature"]), so the name is resolved through refs/branches first.
    let (url, server) = mock_server(&[("200 OK", BRANCH)]);

    assert_eq!(resolve_revision(&client(&url), "ws/repo", "feature/x").unwrap(), HASH);

    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(request_line(&requests[0]), "GET /repositories/ws/repo/refs/branches/feature%2Fx HTTP/1.1");
}

#[test]
fn a_tag_with_a_slash_is_tried_when_no_branch_has_that_name() {
    let (url, server) = mock_server(&[("404 Not Found", NOT_FOUND), ("200 OK", BRANCH)]);

    assert_eq!(resolve_revision(&client(&url), "ws/repo", "release/1.0").unwrap(), HASH);

    let requests = server.join().unwrap();
    assert_eq!(request_line(&requests[1]), "GET /repositories/ws/repo/refs/tags/release%2F1.0 HTTP/1.1");
}

#[test]
fn a_slash_revision_that_is_neither_branch_nor_tag_is_reported() {
    let (url, server) = mock_server(&[("404 Not Found", NOT_FOUND), ("404 Not Found", NOT_FOUND)]);

    let err = resolve_revision(&client(&url), "ws/repo", "feature/gone").unwrap_err();

    server.join().unwrap();
    assert!(matches!(&err, CliError::RevisionNotFound { repository, revision } if repository == "ws/repo" && revision == "feature/gone"));
    assert_eq!(
        err.to_string(),
        "no branch, tag or commit 'feature/gone' in ws/repo, or this identity cannot see the repository. \
         List the branches with: bitbucket branch list ws/repo --select values.name,next \
         and the commits of one with: bitbucket commit list ws/repo --revision <branch> \
         --select values.hash,values.summary.raw,next. If the first fails too, check the repository name with: \
         bitbucket repo list ws --select values.slug,next"
    );
}

#[test]
fn a_server_error_on_the_branch_lookup_is_not_taken_for_a_missing_branch() {
    let (url, server) = mock_server(&[("500 Internal Server Error", "{}")]);

    let err = resolve_revision(&client(&url), "ws/repo", "feature/x").unwrap_err();

    assert_eq!(server.join().unwrap().len(), 1, "no tag lookup after a 500");
    assert!(matches!(err, CliError::ApiRequestFailed { .. }), "got {err:?}");
}

#[test]
fn listing_the_root_needs_no_metadata_call() {
    let (url, server) = mock_server(&[("200 OK", LISTING)]);

    let value = list_source(&client(&url), "ws/repo", None, "HEAD", None, None).unwrap();

    let requests = server.join().unwrap();
    assert_eq!(value, serde_json::from_str::<serde_json::Value>(LISTING).unwrap());
    assert_eq!(requests.len(), 1);
    assert_eq!(request_line(&requests[0]), "GET /repositories/ws/repo/src/HEAD/?pagelen=100 HTTP/1.1");
}

#[test]
fn listing_a_directory_at_a_slash_branch_checks_it_then_lists_at_the_hash() {
    let (url, server) = mock_server(&[("200 OK", BRANCH), ("200 OK", DIR_META), ("200 OK", LISTING)]);

    list_source(&client(&url), "ws/repo", Some("src"), "feature/x", Some(2), Some("8xhd")).unwrap();

    let requests: Vec<String> = server.join().unwrap();
    let lines: Vec<&str> = requests.iter().map(|r| request_line(r)).collect();
    assert_eq!(
        lines,
        [
            "GET /repositories/ws/repo/refs/branches/feature%2Fx HTTP/1.1".to_string(),
            format!("GET /repositories/ws/repo/src/{HASH}/src?format=meta HTTP/1.1"),
            format!("GET /repositories/ws/repo/src/{HASH}/src/?pagelen=100&max_depth=2&page=8xhd HTTP/1.1"),
        ]
    );
}

#[test]
fn listing_a_file_points_at_repo_source_read() {
    // A file path with a trailing slash still returns the file's raw bytes,
    // so the type has to come from ?format=meta before listing.
    let (url, server) = mock_server(&[("200 OK", FILE_META)]);

    let err = list_source(&client(&url), "ws/repo", Some("src/main.rs"), "main", None, None).unwrap_err();

    assert_eq!(server.join().unwrap().len(), 1, "nothing is listed");
    assert!(matches!(err, CliError::SourcePathIsFile { .. }), "got {err:?}");
    assert_eq!(
        err.to_string(),
        "'src/main.rs' at revision 'main' of ws/repo is a file, not a directory. \
         Read it with: bitbucket repo source read ws/repo src/main.rs --revision main"
    );
}

#[test]
fn reading_a_text_file_returns_its_contents() {
    let (url, server) = mock_server(&[("200 OK", FILE_META), ("200 OK", "fn main() {}\n")]);

    let text = read_source(&client(&url), "ws/repo", "src/main.rs", "HEAD").unwrap();

    let requests = server.join().unwrap();
    assert_eq!(text, "fn main() {}\n");
    assert_eq!(request_line(&requests[0]), "GET /repositories/ws/repo/src/HEAD/src/main.rs?format=meta HTTP/1.1");
    assert_eq!(request_line(&requests[1]), "GET /repositories/ws/repo/src/HEAD/src/main.rs HTTP/1.1");
}

#[test]
fn reading_a_directory_points_at_repo_source_list() {
    let (url, server) = mock_server(&[("200 OK", DIR_META)]);

    let err = read_source(&client(&url), "ws/repo", "src", "HEAD").unwrap_err();

    assert_eq!(server.join().unwrap().len(), 1, "nothing is downloaded");
    assert_eq!(
        err.to_string(),
        "'src' at revision 'HEAD' of ws/repo is a directory, not a file. \
         List it with: bitbucket repo source list ws/repo --path src --revision HEAD --select values.path,values.type"
    );
}

#[test]
fn reading_a_file_bitbucket_flags_binary_downloads_nothing() {
    let meta = r#"{"path":"logo.png","type":"commit_file","size":2048,"attributes":["binary"]}"#;
    let (url, server) = mock_server(&[("200 OK", meta)]);

    let err = read_source(&client(&url), "ws/repo", "logo.png", "HEAD").unwrap_err();

    assert_eq!(server.join().unwrap().len(), 1, "nothing is downloaded");
    assert!(matches!(&err, CliError::SourceFileIsBinary { path, size: 2048, .. } if path == "logo.png"), "got {err:?}");
    assert_eq!(
        err.to_string(),
        "'logo.png' in ws/repo is a binary file (2048 bytes): repo source read prints text files only. \
         Clone the repository with git to work with binary files"
    );
}

#[test]
fn executable_files_and_links_are_text() {
    let meta = r#"{"path":"run.sh","type":"commit_file","size":3,"attributes":["executable","link"]}"#;
    let (url, server) = mock_server(&[("200 OK", meta), ("200 OK", "a/b")]);

    assert_eq!(read_source(&client(&url), "ws/repo", "run.sh", "HEAD").unwrap(), "a/b");
    server.join().unwrap();
}

#[test]
fn bytes_that_are_not_utf8_are_a_binary_file() {
    // Bitbucket's "binary" attribute is its own guess; invalid UTF-8 is the
    // check that never prints garbage to the caller.
    let err = decode_text(vec![0x89, b'P', b'N', b'G', 0xff], "ws/repo", "logo").unwrap_err();
    assert!(matches!(&err, CliError::SourceFileIsBinary { size: 5, .. }), "got {err:?}");

    assert_eq!(decode_text("città\n".as_bytes().to_vec(), "ws/repo", "a.txt").unwrap(), "città\n");
    assert_eq!(decode_text(vec![], "ws/repo", "empty").unwrap(), "");
}

#[test]
fn source_commands_refuse_a_malformed_repository_before_any_request() {
    let (url, server) = mock_server(&[]);

    assert!(matches!(read_source(&client(&url), "no-slash", "a.rs", "HEAD"), Err(CliError::InvalidRepository { .. })));
    assert!(matches!(list_source(&client(&url), "ws/", None, "HEAD", None, None), Err(CliError::InvalidRepository { .. })));
    assert!(server.join().unwrap().is_empty());
}

#[test]
fn errors_name_the_revision_the_caller_passed_not_the_resolved_hash() {
    let (url, server) = mock_server(&[("200 OK", BRANCH), ("200 OK", DIR_META)]);

    let err = read_source(&client(&url), "ws/repo", "src", "feature/x").unwrap_err();

    server.join().unwrap();
    let message = err.to_string();
    assert!(message.contains("--revision feature/x"), "got {message}");
    assert!(!message.contains(HASH), "got {message}");
}

#[test]
fn reading_the_root_asks_for_its_metadata_with_a_trailing_slash() {
    // `/src/<rev>` without a trailing slash is a 404 "no API hosted at this URL".
    let (url, server) = mock_server(&[("200 OK", r#"{"path":"","type":"commit_directory"}"#)]);

    let err = read_source(&client(&url), "ws/repo", "/", "HEAD").unwrap_err();

    let requests = server.join().unwrap();
    assert_eq!(request_line(&requests[0]), "GET /repositories/ws/repo/src/HEAD/?format=meta HTTP/1.1");
    assert!(matches!(err, CliError::SourcePathIsDirectory { .. }), "got {err:?}");
}

#[test]
fn a_dot_dot_in_the_file_path_is_reported_as_a_path_problem() {
    let (url, server) = mock_server(&[]);

    let err = read_source(&client(&url), "ws/repo", "src/../x", "HEAD").unwrap_err();

    assert!(server.join().unwrap().is_empty());
    assert!(matches!(&err, CliError::InvalidPathSegment { value } if value == ".."), "got {err:?}");
    assert!(err.to_string().contains("file paths relative to the repository root"), "got {err}");
}

#[test]
fn a_reference_without_a_commit_hash_is_an_error() {
    let (url, server) = mock_server(&[("200 OK", r#"{"name":"feature/x","target":null}"#)]);

    let err = resolve_revision(&client(&url), "ws/repo", "feature/x").unwrap_err();

    server.join().unwrap();
    assert!(matches!(&err, CliError::ApiRequestFailed { reason } if reason.contains("target.hash")), "got {err:?}");
}

#[test]
fn a_missing_path_is_explained_because_bitbucket_s_404_is_empty() {
    // Regression: `?format=meta` answers 404 with an empty body, whether the
    // path, the revision or the repository is wrong, so the user only saw
    // "Bitbucket returned status 404: ".
    let expected = "nothing found at 'nope.rs' at revision 'main' of ws/repo: the path, the revision or the \
         repository does not exist, or this identity cannot see it. Paths are case-sensitive and relative to \
         the repository root. Check the revision with: bitbucket branch list ws/repo --select values.name,next \
         then the path with: bitbucket repo source list ws/repo --revision main --select values.path,values.type. \
         If both fail, check the repository name with: bitbucket repo list ws --select values.slug,next";

    let (url, server) = mock_server(&[("404 Not Found", ""), ("404 Not Found", "")]);
    let read = read_source(&client(&url), "ws/repo", "nope.rs", "main").unwrap_err();
    let list = list_source(&client(&url), "ws/repo", Some("nope.rs"), "main", None, None).unwrap_err();

    server.join().unwrap();
    assert_eq!(read.to_string(), expected);
    assert_eq!(list.to_string(), expected);
}

#[test]
fn other_metadata_errors_stay_api_errors() {
    let (url, server) = mock_server(&[("403 Forbidden", "no scope")]);

    let err = read_source(&client(&url), "ws/repo", "a.rs", "main").unwrap_err();

    server.join().unwrap();
    assert!(matches!(&err, CliError::ApiRequestFailed { reason } if reason.contains("403")), "got {err:?}");
}

#[test]
fn listing_the_root_at_an_unknown_revision_points_at_branch_list() {
    // The root is listed without a metadata call, so its 404 needs its own mapping.
    let (url, server) = mock_server(&[("404 Not Found", r#"{"error":{"message":"Commit not found"}}"#)]);

    let err = list_source(&client(&url), "ws/repo", None, "mian", None, None).unwrap_err();

    server.join().unwrap();
    assert_eq!(
        err.to_string(),
        "no branch, tag or commit 'mian' in ws/repo, or this identity cannot see the repository. \
         List the branches with: bitbucket branch list ws/repo --select values.name,next \
         and the commits of one with: bitbucket commit list ws/repo --revision <branch> \
         --select values.hash,values.summary.raw,next. If the first fails too, check the repository name with: \
         bitbucket repo list ws --select values.slug,next"
    );
}

#[test]
fn other_listing_errors_stay_api_errors() {
    // 555: --max-depth too high, Bitbucket timed out.
    let (url, server) = mock_server(&[("555 Timeout", "too deep")]);

    let err = list_source(&client(&url), "ws/repo", None, "HEAD", Some(99), None).unwrap_err();

    server.join().unwrap();
    assert!(matches!(&err, CliError::ApiRequestFailed { reason } if reason.contains("555")), "got {err:?}");
}

#[test]
fn reading_a_file_at_a_slash_branch_uses_the_hash_in_every_source_url() {
    let (url, server) = mock_server(&[("200 OK", BRANCH), ("200 OK", FILE_META), ("200 OK", "text")]);

    assert_eq!(read_source(&client(&url), "ws/repo", "src/main.rs", "feature/x").unwrap(), "text");

    let requests = server.join().unwrap();
    let lines: Vec<&str> = requests.iter().map(|r| request_line(r)).collect();
    assert_eq!(
        lines,
        [
            "GET /repositories/ws/repo/refs/branches/feature%2Fx HTTP/1.1".to_string(),
            format!("GET /repositories/ws/repo/src/{HASH}/src/main.rs?format=meta HTTP/1.1"),
            format!("GET /repositories/ws/repo/src/{HASH}/src/main.rs HTTP/1.1"),
        ]
    );
}

#[test]
fn a_bad_path_is_refused_before_the_revision_lookup() {
    // The error says "Nothing was sent", so the branch lookup must not run first.
    let (url, server) = mock_server(&[]);

    let read = read_source(&client(&url), "ws/repo", "../x", "feature/x").unwrap_err();
    let list = list_source(&client(&url), "ws/repo", Some(".."), "feature/x", None, None).unwrap_err();

    assert!(server.join().unwrap().is_empty());
    assert!(matches!(read, CliError::InvalidPathSegment { .. }), "got {read:?}");
    assert!(matches!(list, CliError::InvalidPathSegment { .. }), "got {list:?}");
}

#[test]
fn suggested_commands_quote_values_the_shell_would_split_or_run() {
    // File and branch names come from the repository: they may hold spaces or `$(...)`.
    let file = CliError::SourcePathIsFile {
        repository: "ws/repo".to_string(),
        path: "my dir/it's.md".to_string(),
        revision: "x;$(id)".to_string(),
    };
    assert!(
        file.to_string().ends_with(r"bitbucket repo source read ws/repo 'my dir/it'\''s.md' --revision 'x;$(id)'"),
        "got {file}"
    );

    let empty = CliError::SourcePathIsDirectory { repository: "ws/repo".to_string(), path: String::new(), revision: "HEAD".to_string() };
    assert!(empty.to_string().contains("--path '' --revision HEAD"), "got {empty}");
}
