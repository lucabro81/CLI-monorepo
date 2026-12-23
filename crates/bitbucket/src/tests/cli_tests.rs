#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{AuthCommand, BranchCommand, Cli, Command, CommitCommand, CommitSelection, PrCommand, RepoCommand, SourceCommand, WorkspaceCommand};
use clap::Parser;

fn user(cli: &Cli) -> Option<&str> {
    cli.user.as_ref().map(oauth_user_login::UserId::as_str)
}

#[test]
fn parses_auth_login() {
    let cli = Cli::try_parse_from(["bitbucket", "auth", "login"]).expect("should parse");

    assert_eq!(cli.user, None);
    assert!(matches!(
        cli.command,
        Command::Auth {
            command: AuthCommand::Login { remote: false, redirect_uri: None, code: None, state: None }
        }
    ));
}

#[test]
fn parses_auth_login_with_user() {
    let cli = Cli::try_parse_from(["bitbucket", "auth", "login", "--user", "alice"]).expect("should parse");

    assert_eq!(user(&cli), Some("alice"));
    assert!(matches!(
        cli.command,
        Command::Auth {
            command: AuthCommand::Login { remote: false, redirect_uri: None, code: None, state: None }
        }
    ));
}

#[test]
fn parses_auth_login_remote_start_without_redirect_uri() {
    let cli = Cli::try_parse_from(["bitbucket", "auth", "login", "--user", "alice", "--remote"]).expect("should parse");

    assert_eq!(user(&cli), Some("alice"));
    assert!(matches!(
        cli.command,
        Command::Auth {
            command: AuthCommand::Login { remote: true, redirect_uri: None, code: None, state: None }
        }
    ));
}

#[test]
fn parses_auth_login_remote_complete() {
    let cli = Cli::try_parse_from(["bitbucket", "auth", "login", "--user", "alice", "--code", "c1", "--state", "s1"])
        .expect("should parse");

    assert_eq!(user(&cli), Some("alice"));
    match cli.command {
        Command::Auth { command: AuthCommand::Login { remote, redirect_uri, code, state } } => {
            assert_eq!(redirect_uri, None);
            assert!(!remote);
            assert_eq!((code.as_deref(), state.as_deref()), (Some("c1"), Some("s1")));
        }
        other => panic!("unexpected command: {other:?}"),
    }
}

#[test]
fn auth_login_remote_flag_combinations_are_enforced() {
    use clap::error::ErrorKind::{ArgumentConflict, MissingRequiredArgument, UnknownArgument};
    let kind = |args: &[&str]| {
        Cli::try_parse_from(["bitbucket", "auth", "login"].iter().chain(args)).unwrap_err().kind()
    };
    // "--remote/--code need --user" is checked by LoginMode::from_flags, not clap:
    // clap cannot see a global --user written before the subcommand.
    assert_eq!(kind(&["--user", "alice", "--code", "c"]), MissingRequiredArgument);
    assert_eq!(kind(&["--user", "alice", "--state", "s"]), MissingRequiredArgument);
    assert_eq!(kind(&["--user", "alice", "--remote", "--code", "c", "--state", "s"]), ArgumentConflict);
    // --redirect-uri belongs to step 1 only (issue #250).
    assert_eq!(kind(&["--user", "alice", "--redirect-uri", "https://m/cb"]), MissingRequiredArgument);
    // Regression guard: without an explicit conflict clap accepted this and
    // step 2 silently ignored the flag.
    assert_eq!(
        kind(&["--user", "alice", "--redirect-uri", "https://m/cb", "--code", "c", "--state", "s"]),
        ArgumentConflict
    );
    assert_eq!(kind(&["--user", "alice", "--remote", "-r", "https://m/cb"]), UnknownArgument);
}

#[test]
fn parses_auth_login_remote_start_with_redirect_uri() {
    let cli = Cli::try_parse_from([
        "bitbucket", "auth", "login", "--user", "alice", "--remote", "--redirect-uri", "https://app.example.com/cb",
    ])
    .expect("should parse");

    assert_eq!(user(&cli), Some("alice"));
    match cli.command {
        Command::Auth { command: AuthCommand::Login { remote, redirect_uri, code, state } } => {
            assert!(remote);
            assert_eq!(redirect_uri.as_deref(), Some("https://app.example.com/cb"));
            assert_eq!((code, state), (None, None));
        }
        other => panic!("unexpected command: {other:?}"),
    }
}

// --- global --user <id> (issues #164, #175) ---

#[test]
fn user_flag_defaults_to_the_app_identity() {
    let cli = Cli::try_parse_from(["bitbucket", "repo", "get", "acme/my-repo"]).expect("should parse");

    assert_eq!(cli.user, None);
}

#[test]
fn user_flag_is_accepted_after_any_subcommand() {
    for args in [
        &["bitbucket", "repo", "get", "acme/my-repo", "--user", "alice"][..],
        &["bitbucket", "pr", "list", "acme/my-repo", "--user", "alice"],
        &["bitbucket", "branch", "list", "acme/my-repo", "--user", "alice"],
        &["bitbucket", "auth", "whoami", "--user", "alice"],
        &["bitbucket", "doctor", "--user", "alice"],
        &["bitbucket", "init", "--user", "alice"],
    ] {
        let cli = Cli::try_parse_from(args).unwrap_or_else(|e| panic!("{args:?}: {e}"));
        assert_eq!(user(&cli), Some("alice"), "{args:?} should select that person");
    }
}

#[test]
fn user_flag_is_accepted_before_the_subcommand() {
    let cli = Cli::try_parse_from(["bitbucket", "--user", "alice", "auth", "login", "--remote"]).expect("should parse");

    assert_eq!(user(&cli), Some("alice"));
}

#[test]
fn rejects_auth_login_short_user_flag() {
    let result = Cli::try_parse_from(["bitbucket", "auth", "login", "-u"]);

    assert!(result.is_err());
}

#[test]
fn user_flag_needs_the_persons_id() {
    // Issue #175: --user names the person; a bare --user would silently pick
    // whoever logged in last.
    let err = Cli::try_parse_from(["bitbucket", "repo", "get", "acme/my-repo", "--user"]).unwrap_err();
    assert_eq!(err.kind(), clap::error::ErrorKind::InvalidValue);
}

#[test]
fn user_flag_accepts_an_id_with_a_colon() {
    // Issue #184: the agent's ids may be namespaced (`chat:u123`).
    let cli = Cli::try_parse_from(["bitbucket", "auth", "whoami", "--user", "chat:u123"]).unwrap();
    assert_eq!(cli.user.unwrap().as_str(), "chat:u123");
}

#[test]
fn user_flag_rejects_an_id_that_is_not_a_slug() {
    for id in ["Jane", "../etc", "a/b", ".hidden", "jane doe"] {
        let err = Cli::try_parse_from(["bitbucket", "auth", "whoami", "--user", id]).unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::ValueValidation, "{id}");
        assert!(err.to_string().contains("lowercase slug"), "{id}: {err}");
    }
}

#[test]
fn parses_auth_logout() {
    let cli = Cli::try_parse_from(["bitbucket", "auth", "logout", "--user", "alice"]).expect("should parse");

    assert_eq!(user(&cli), Some("alice"));
    assert!(matches!(cli.command, Command::Auth { command: AuthCommand::Logout }));
    let app = Cli::try_parse_from(["bitbucket", "auth", "logout"]).expect("should parse");
    assert_eq!(app.user, None);
}

#[test]
fn parses_auth_whoami_with_select() {
    let cli = Cli::try_parse_from(["bitbucket", "--select", "uuid,display_name", "auth", "whoami"])
        .expect("should parse");

    assert_eq!(cli.select.as_deref(), Some("uuid,display_name"));
    assert!(matches!(
        cli.command,
        Command::Auth {
            command: AuthCommand::Whoami
        }
    ));
}

#[test]
fn select_flag_is_none_and_select_all_false_when_absent() {
    let cli = Cli::try_parse_from(["bitbucket", "auth", "whoami"]).expect("should parse");

    assert!(cli.select.is_none());
    assert!(!cli.select_all);
}

#[test]
fn select_all_flag_parses() {
    let cli =
        Cli::try_parse_from(["bitbucket", "--select-all", "auth", "whoami"]).expect("should parse");

    assert!(cli.select_all);
    assert!(cli.select.is_none());
}

#[test]
fn select_and_select_all_together_are_rejected() {
    let result = Cli::try_parse_from([
        "bitbucket",
        "--select",
        "uuid",
        "--select-all",
        "auth",
        "whoami",
    ]);

    assert!(result.is_err(), "--select and --select-all should conflict");
}

#[test]
fn parses_init_with_flags() {
    let cli = Cli::try_parse_from(["bitbucket", "init", "--client-id", "abc", "--client-secret", "xyz"])
        .expect("should parse");

    match cli.command {
        Command::Init { client_id, client_secret, user_app: false } => {
            assert_eq!(client_id.as_deref(), Some("abc"));
            assert_eq!(client_secret.as_deref(), Some("xyz"));
        }
        other => panic!("expected Init, got {other:?}"),
    }
}

#[test]
fn parses_init_without_flags() {
    let cli = Cli::try_parse_from(["bitbucket", "init"]).expect("should parse");

    match cli.command {
        Command::Init { client_id, client_secret, user_app: false } => {
            assert_eq!(client_id, None);
            assert_eq!(client_secret, None);
        }
        other => panic!("expected Init, got {other:?}"),
    }
}

#[test]
fn parses_doctor() {
    let cli = Cli::try_parse_from(["bitbucket", "doctor"]).expect("should parse");

    assert!(matches!(cli.command, Command::Doctor));
}

#[test]
fn parses_repo_get() {
    let cli = Cli::try_parse_from(["bitbucket", "repo", "get", "lucabrognaracode/my-repo"]).expect("should parse");

    match cli.command {
        Command::Repo {
            command: RepoCommand::Get { repository },
        } => assert_eq!(repository, "lucabrognaracode/my-repo"),
        other => panic!("expected Repo Get, got {other:?}"),
    }
}

#[test]
fn parses_repo_list_without_page() {
    let cli = Cli::try_parse_from(["bitbucket", "repo", "list", "lucabrognaracode"]).expect("should parse");

    match cli.command {
        Command::Repo {
            command: RepoCommand::List { workspace, page },
        } => {
            assert_eq!(workspace, "lucabrognaracode");
            assert_eq!(page, None);
        }
        other => panic!("expected Repo List, got {other:?}"),
    }
}

#[test]
fn parses_repo_list_with_page() {
    let cli = Cli::try_parse_from(["bitbucket", "repo", "list", "lucabrognaracode", "--page", "2"]).expect("should parse");

    match cli.command {
        Command::Repo {
            command: RepoCommand::List { workspace, page },
        } => {
            assert_eq!(workspace, "lucabrognaracode");
            assert_eq!(page, Some(2));
        }
        other => panic!("expected Repo List, got {other:?}"),
    }
}

#[test]
fn parses_repo_create_with_no_optional_flags() {
    let cli = Cli::try_parse_from(["bitbucket", "repo", "create", "lucabrognaracode/my-repo"]).expect("should parse");

    match cli.command {
        Command::Repo {
            command: RepoCommand::Create { repository, description, private, project },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(description, None);
            assert!(!private);
            assert_eq!(project, None);
        }
        other => panic!("expected Repo Create, got {other:?}"),
    }
}

#[test]
fn parses_repo_create_with_all_flags() {
    let cli = Cli::try_parse_from([
        "bitbucket", "repo", "create", "lucabrognaracode/my-repo",
        "--description", "my repo",
        "--private",
        "--project", "PROJ",
    ]).expect("should parse");

    match cli.command {
        Command::Repo {
            command: RepoCommand::Create { repository, description, private, project },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(description, Some("my repo".to_string()));
            assert!(private);
            assert_eq!(project, Some("PROJ".to_string()));
        }
        other => panic!("expected Repo Create, got {other:?}"),
    }
}

#[test]
fn parses_pr_list_with_no_optional_flags() {
    let cli = Cli::try_parse_from(["bitbucket", "pr", "list", "lucabrognaracode/my-repo"]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::List { repository, state, page },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(state, None);
            assert_eq!(page, None);
        }
        other => panic!("expected Pr List, got {other:?}"),
    }
}

#[test]
fn parses_pr_list_with_all_flags() {
    let cli = Cli::try_parse_from([
        "bitbucket", "pr", "list", "lucabrognaracode/my-repo",
        "--state", "MERGED",
        "--page", "2",
    ]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::List { repository, state, page },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(state, Some("MERGED".to_string()));
            assert_eq!(page, Some(2));
        }
        other => panic!("expected Pr List, got {other:?}"),
    }
}

#[test]
fn parses_pr_create_with_no_optional_flags() {
    let cli = Cli::try_parse_from([
        "bitbucket", "pr", "create", "lucabrognaracode/my-repo",
        "--title", "My PR",
        "--source", "feature-branch",
    ]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Create { repository, title, source, destination, description, close_source_branch, reviewers, draft },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(title, "My PR");
            assert_eq!(source, "feature-branch");
            assert_eq!(destination, None);
            assert_eq!(description, None);
            assert!(!close_source_branch);
            assert_eq!(reviewers, None);
            assert!(!draft);
        }
        other => panic!("expected Pr Create, got {other:?}"),
    }
}

#[test]
fn parses_pr_create_with_all_flags() {
    let cli = Cli::try_parse_from([
        "bitbucket", "pr", "create", "lucabrognaracode/my-repo",
        "--title", "My PR",
        "--source", "feature-branch",
        "--destination", "main",
        "--description", "does things",
        "--close-source-branch",
        "--reviewers", "{uuid-1},{uuid-2}",
        "--draft",
    ]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Create { repository, title, source, destination, description, close_source_branch, reviewers, draft },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(title, "My PR");
            assert_eq!(source, "feature-branch");
            assert_eq!(destination, Some("main".to_string()));
            assert_eq!(description, Some("does things".to_string()));
            assert!(close_source_branch);
            assert_eq!(reviewers, Some("{uuid-1},{uuid-2}".to_string()));
            assert!(draft);
        }
        other => panic!("expected Pr Create, got {other:?}"),
    }
}

#[test]
fn parses_pr_update_with_no_optional_flags() {
    let cli = Cli::try_parse_from([
        "bitbucket", "pr", "update", "lucabrognaracode/my-repo", "42",
    ]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Update { repository, id, title, description, destination, reviewers, draft, ready_for_review },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert_eq!(title, None);
            assert_eq!(description, None);
            assert_eq!(destination, None);
            assert_eq!(reviewers, None);
            assert!(!draft);
            assert!(!ready_for_review);
        }
        other => panic!("expected Pr Update, got {other:?}"),
    }
}

#[test]
fn parses_pr_update_with_all_flags() {
    let cli = Cli::try_parse_from([
        "bitbucket", "pr", "update", "lucabrognaracode/my-repo", "42",
        "--title", "New title",
        "--description", "New description",
        "--destination", "develop",
        "--reviewers", "{uuid-1},{uuid-2}",
        "--draft",
    ]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Update { repository, id, title, description, destination, reviewers, draft, ready_for_review },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert_eq!(title, Some("New title".to_string()));
            assert_eq!(description, Some("New description".to_string()));
            assert_eq!(destination, Some("develop".to_string()));
            assert_eq!(reviewers, Some("{uuid-1},{uuid-2}".to_string()));
            assert!(draft);
            assert!(!ready_for_review);
        }
        other => panic!("expected Pr Update, got {other:?}"),
    }
}

#[test]
fn parses_pr_update_with_ready_for_review_only() {
    let cli = Cli::try_parse_from([
        "bitbucket", "pr", "update", "lucabrognaracode/my-repo", "42",
        "--ready-for-review",
    ]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Update { draft, ready_for_review, .. },
        } => {
            assert!(!draft);
            assert!(ready_for_review);
        }
        other => panic!("expected Pr Update, got {other:?}"),
    }
}

#[test]
fn rejects_pr_update_with_both_draft_and_ready_for_review() {
    let err = Cli::try_parse_from([
        "bitbucket", "pr", "update", "lucabrognaracode/my-repo", "42",
        "--draft", "--ready-for-review",
    ]).expect_err("--draft and --ready-for-review are mutually exclusive");

    assert_eq!(err.kind(), clap::error::ErrorKind::ArgumentConflict);
}

#[test]
fn parses_pr_comment_with_no_optional_flags() {
    let cli = Cli::try_parse_from([
        "bitbucket", "pr", "comment", "lucabrognaracode/my-repo", "42",
        "--content", "Looks good to me",
    ]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Comment { repository, id, content, path, line, parent },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert_eq!(content, "Looks good to me");
            assert_eq!(path, None);
            assert_eq!(line, None);
            assert_eq!(parent, None);
        }
        other => panic!("expected Pr Comment, got {other:?}"),
    }
}

#[test]
fn parses_pr_comment_with_inline_flags() {
    let cli = Cli::try_parse_from([
        "bitbucket", "pr", "comment", "lucabrognaracode/my-repo", "42",
        "--content", "Fix this",
        "--path", "src/main.rs",
        "--line", "10",
    ]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Comment { repository, id, content, path, line, parent },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert_eq!(content, "Fix this");
            assert_eq!(path, Some("src/main.rs".to_string()));
            assert_eq!(line, Some(10));
            assert_eq!(parent, None);
        }
        other => panic!("expected Pr Comment, got {other:?}"),
    }
}

#[test]
fn parses_pr_comment_with_parent() {
    let cli = Cli::try_parse_from([
        "bitbucket", "pr", "comment", "lucabrognaracode/my-repo", "42",
        "--content", "Done, fixed",
        "--parent", "123456",
    ]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Comment { repository, id, content, path, line, parent },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert_eq!(content, "Done, fixed");
            assert_eq!(path, None);
            assert_eq!(line, None);
            assert_eq!(parent, Some(123_456));
        }
        other => panic!("expected Pr Comment, got {other:?}"),
    }
}

#[test]
fn rejects_pr_comment_parent_with_path() {
    let err = Cli::try_parse_from([
        "bitbucket", "pr", "comment", "lucabrognaracode/my-repo", "42",
        "--content", "Done", "--parent", "123456", "--path", "src/main.rs",
    ]).expect_err("--parent conflicts with --path");

    assert_eq!(err.kind(), clap::error::ErrorKind::ArgumentConflict);
}

#[test]
fn rejects_pr_comment_parent_with_line() {
    let err = Cli::try_parse_from([
        "bitbucket", "pr", "comment", "lucabrognaracode/my-repo", "42",
        "--content", "Done", "--parent", "123456", "--line", "10",
    ]).expect_err("--parent conflicts with --line");

    assert_eq!(err.kind(), clap::error::ErrorKind::ArgumentConflict);
}

#[test]
fn rejects_pr_comment_with_non_numeric_parent() {
    let err = Cli::try_parse_from([
        "bitbucket", "pr", "comment", "lucabrognaracode/my-repo", "42",
        "--content", "Done", "--parent", "abc",
    ]).expect_err("--parent must be a numeric comment id");

    assert_eq!(err.kind(), clap::error::ErrorKind::ValueValidation);
}

#[test]
fn parses_pr_list_comments_without_page() {
    let cli = Cli::try_parse_from(["bitbucket", "pr", "list-comments", "lucabrognaracode/my-repo", "42"]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::ListComments { repository, id, page },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert_eq!(page, None);
        }
        other => panic!("expected Pr ListComments, got {other:?}"),
    }
}

#[test]
fn parses_pr_list_comments_with_page() {
    let cli = Cli::try_parse_from(["bitbucket", "pr", "list-comments", "lucabrognaracode/my-repo", "42", "--page", "3"])
        .expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::ListComments { repository, id, page },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert_eq!(page, Some(3));
        }
        other => panic!("expected Pr ListComments, got {other:?}"),
    }
}

#[test]
fn rejects_pr_list_comments_without_id() {
    let err = Cli::try_parse_from(["bitbucket", "pr", "list-comments", "lucabrognaracode/my-repo"]).expect_err("should fail");

    assert_eq!(err.kind(), clap::error::ErrorKind::MissingRequiredArgument);
}

#[test]
fn parses_pr_update_comment() {
    let cli = Cli::try_parse_from([
        "bitbucket", "pr", "update-comment", "lucabrognaracode/my-repo", "42", "7",
        "--content", "Edited text",
    ]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::UpdateComment { repository, id, comment_id, content },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert_eq!(comment_id, 7);
            assert_eq!(content, "Edited text");
        }
        other => panic!("expected Pr UpdateComment, got {other:?}"),
    }
}

#[test]
fn rejects_pr_update_comment_without_content() {
    let err = Cli::try_parse_from(["bitbucket", "pr", "update-comment", "lucabrognaracode/my-repo", "42", "7"])
        .expect_err("should fail");

    assert_eq!(err.kind(), clap::error::ErrorKind::MissingRequiredArgument);
}

#[test]
fn rejects_pr_update_comment_with_non_numeric_comment_id() {
    let err = Cli::try_parse_from(["bitbucket", "pr", "update-comment", "lucabrognaracode/my-repo", "42", "abc", "--content", "x"])
        .expect_err("should fail");

    assert_eq!(err.kind(), clap::error::ErrorKind::ValueValidation);
}

#[test]
fn rejects_pr_update_comment_without_comment_id() {
    let err = Cli::try_parse_from(["bitbucket", "pr", "update-comment", "lucabrognaracode/my-repo", "42", "--content", "x"])
        .expect_err("should fail");

    assert_eq!(err.kind(), clap::error::ErrorKind::MissingRequiredArgument);
}

#[test]
fn parses_branch_list_without_page() {
    let cli = Cli::try_parse_from(["bitbucket", "branch", "list", "lucabrognaracode/my-repo"]).expect("should parse");

    match cli.command {
        Command::Branch {
            command: BranchCommand::List { repository, page },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(page, None);
        }
        other => panic!("expected Branch List, got {other:?}"),
    }
}

#[test]
fn parses_branch_list_with_page() {
    let cli = Cli::try_parse_from(["bitbucket", "branch", "list", "lucabrognaracode/my-repo", "--page", "2"]).expect("should parse");

    match cli.command {
        Command::Branch {
            command: BranchCommand::List { repository, page },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(page, Some(2));
        }
        other => panic!("expected Branch List, got {other:?}"),
    }
}

#[test]
fn parses_branch_create() {
    let cli = Cli::try_parse_from([
        "bitbucket", "branch", "create", "lucabrognaracode/my-repo", "feature/my-branch",
        "--target", "main",
    ]).expect("should parse");

    match cli.command {
        Command::Branch {
            command: BranchCommand::Create { repository, name, target },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(name, "feature/my-branch");
            assert_eq!(target, "main");
        }
        other => panic!("expected Branch Create, got {other:?}"),
    }
}

#[test]
fn parses_branch_suggest_name_with_required_flags_only() {
    let cli = Cli::try_parse_from([
        "bitbucket", "branch", "suggest-name",
        "--issue-key", "SBF-19",
        "--issue-type", "Task",
        "--issue-summary", "Costruire griglia Smartlocker v2",
    ]).expect("should parse");

    match cli.command {
        Command::Branch {
            command: BranchCommand::SuggestName { issue_key, issue_type, issue_summary, repository, prefix },
        } => {
            assert_eq!(issue_key, "SBF-19");
            assert_eq!(issue_type, "Task");
            assert_eq!(issue_summary, "Costruire griglia Smartlocker v2");
            assert_eq!(repository, None);
            assert_eq!(prefix, None);
        }
        other => panic!("expected Branch SuggestName, got {other:?}"),
    }
}

#[test]
fn parses_branch_suggest_name_with_repository() {
    let cli = Cli::try_parse_from([
        "bitbucket", "branch", "suggest-name",
        "--issue-key", "SBF-19",
        "--issue-type", "Task",
        "--issue-summary", "Costruire griglia Smartlocker v2",
        "--repository", "lucabrognaracode/my-repo",
    ]).expect("should parse");

    match cli.command {
        Command::Branch {
            command: BranchCommand::SuggestName { repository, prefix, .. },
        } => {
            assert_eq!(repository, Some("lucabrognaracode/my-repo".to_string()));
            assert_eq!(prefix, None);
        }
        other => panic!("expected Branch SuggestName, got {other:?}"),
    }
}

#[test]
fn parses_branch_suggest_name_with_prefix() {
    let cli = Cli::try_parse_from([
        "bitbucket", "branch", "suggest-name",
        "--issue-key", "SBF-19",
        "--issue-type", "Task",
        "--issue-summary", "Costruire griglia Smartlocker v2",
        "--prefix", "hotfix",
    ]).expect("should parse");

    match cli.command {
        Command::Branch {
            command: BranchCommand::SuggestName { repository, prefix, .. },
        } => {
            assert_eq!(repository, None);
            assert_eq!(prefix, Some("hotfix".to_string()));
        }
        other => panic!("expected Branch SuggestName, got {other:?}"),
    }
}

#[test]
fn parses_pr_approve() {
    let cli = Cli::try_parse_from(["bitbucket", "pr", "approve", "lucabrognaracode/my-repo", "42"]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Approve { repository, id },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
        }
        other => panic!("expected Pr Approve, got {other:?}"),
    }
}

#[test]
fn parses_pr_unapprove() {
    let cli = Cli::try_parse_from(["bitbucket", "pr", "unapprove", "lucabrognaracode/my-repo", "42"]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Unapprove { repository, id },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
        }
        other => panic!("expected Pr Unapprove, got {other:?}"),
    }
}

#[test]
fn parses_pr_decline_without_confirm() {
    let cli = Cli::try_parse_from(["bitbucket", "pr", "decline", "lucabrognaracode/my-repo", "42"]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Decline { repository, id, confirm },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert!(!confirm);
        }
        other => panic!("expected Pr Decline, got {other:?}"),
    }
}

#[test]
fn parses_pr_decline_with_confirm() {
    let cli = Cli::try_parse_from(["bitbucket", "pr", "decline", "lucabrognaracode/my-repo", "42", "--confirm"]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Decline { repository, id, confirm },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert!(confirm);
        }
        other => panic!("expected Pr Decline, got {other:?}"),
    }
}

#[test]
fn parses_pr_merge_with_no_optional_flags() {
    let cli = Cli::try_parse_from(["bitbucket", "pr", "merge", "lucabrognaracode/my-repo", "42"]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Merge { repository, id, message, merge_strategy, close_source_branch, confirm },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert_eq!(message, None);
            assert_eq!(merge_strategy, None);
            assert!(!close_source_branch);
            assert!(!confirm);
        }
        other => panic!("expected Pr Merge, got {other:?}"),
    }
}

#[test]
fn parses_pr_merge_with_all_flags() {
    let cli = Cli::try_parse_from([
        "bitbucket", "pr", "merge", "lucabrognaracode/my-repo", "42",
        "--message", "Merging feature",
        "--merge-strategy", "squash",
        "--close-source-branch",
        "--confirm",
    ]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Merge { repository, id, message, merge_strategy, close_source_branch, confirm },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert_eq!(message, Some("Merging feature".to_string()));
            assert_eq!(merge_strategy, Some("squash".to_string()));
            assert!(close_source_branch);
            assert!(confirm);
        }
        other => panic!("expected Pr Merge, got {other:?}"),
    }
}

#[test]
fn parses_pr_get() {
    let cli = Cli::try_parse_from(["bitbucket", "pr", "get", "lucabrognaracode/my-repo", "42"]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Get { repository, id },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
        }
        other => panic!("expected Pr Get, got {other:?}"),
    }
}

#[test]
fn parses_repo_delete_without_confirm() {
    let cli = Cli::try_parse_from(["bitbucket", "repo", "delete", "lucabrognaracode/my-repo"]).expect("should parse");

    match cli.command {
        Command::Repo {
            command: RepoCommand::Delete { repository, confirm },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert!(!confirm);
        }
        other => panic!("expected Repo Delete, got {other:?}"),
    }
}

#[test]
fn parses_repo_delete_with_confirm() {
    let cli = Cli::try_parse_from(["bitbucket", "repo", "delete", "lucabrognaracode/my-repo", "--confirm"]).expect("should parse");

    match cli.command {
        Command::Repo {
            command: RepoCommand::Delete { repository, confirm },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert!(confirm);
        }
        other => panic!("expected Repo Delete, got {other:?}"),
    }
}

#[test]
fn parses_pr_diff_with_no_optional_flags() {
    let cli = Cli::try_parse_from(["bitbucket", "pr", "diff", "lucabrognaracode/my-repo", "42"]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Diff { repository, id, context, path },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert_eq!(context, None);
            assert_eq!(path, None);
        }
        other => panic!("expected Pr Diff, got {other:?}"),
    }
}

#[test]
fn parses_workspace_members_with_no_optional_flags() {
    let cli = Cli::try_parse_from(["bitbucket", "workspace", "members", "lucabrognaracode"]).expect("should parse");

    match cli.command {
        Command::Workspace {
            command: WorkspaceCommand::Members { workspace, page },
        } => {
            assert_eq!(workspace, "lucabrognaracode");
            assert_eq!(page, None);
        }
        other => panic!("expected Workspace Members, got {other:?}"),
    }
}

#[test]
fn parses_workspace_members_with_page() {
    let cli = Cli::try_parse_from(["bitbucket", "workspace", "members", "lucabrognaracode", "--page", "2"]).expect("should parse");

    match cli.command {
        Command::Workspace {
            command: WorkspaceCommand::Members { workspace, page },
        } => {
            assert_eq!(workspace, "lucabrognaracode");
            assert_eq!(page, Some(2));
        }
        other => panic!("expected Workspace Members, got {other:?}"),
    }
}

#[test]
fn parses_pr_diff_with_all_flags() {
    let cli = Cli::try_parse_from([
        "bitbucket", "pr", "diff", "lucabrognaracode/my-repo", "42",
        "--context", "3",
        "--path", "src/main.rs",
    ]).expect("should parse");

    match cli.command {
        Command::Pr {
            command: PrCommand::Diff { repository, id, context, path },
        } => {
            assert_eq!(repository, "lucabrognaracode/my-repo");
            assert_eq!(id, 42);
            assert_eq!(context, Some(3));
            assert_eq!(path, Some("src/main.rs".to_string()));
        }
        other => panic!("expected Pr Diff, got {other:?}"),
    }
}

#[test]
fn parses_init_user_app() {
    // Issue #195: set up the people's app without logging anyone in.
    let cli = Cli::try_parse_from(["bitbucket", "init", "--user-app"]).expect("should parse");
    assert!(matches!(cli.command, Command::Init { client_id: None, client_secret: None, user_app: true }));

    let cli = Cli::try_parse_from(["bitbucket", "init", "--user-app", "--client-id", "abc", "--client-secret", "s3"])
        .expect("should parse");
    match cli.command {
        Command::Init { client_id, client_secret, user_app: true } => {
            assert_eq!(client_id.as_deref(), Some("abc"));
            assert_eq!(client_secret.as_deref(), Some("s3"));
        }
        other => panic!("unexpected: {other:?}"),
    }
}

// --- repo source (#295) ---

fn parse_source(args: &[&str]) -> SourceCommand {
    let cli = Cli::try_parse_from(["bitbucket", "repo", "source"].iter().chain(args)).expect("should parse");
    match cli.command {
        Command::Repo { command: RepoCommand::Source { command } } => command,
        other => panic!("expected Repo Source, got {other:?}"),
    }
}

#[test]
fn parses_repo_source_list_with_no_optional_flags() {
    match parse_source(&["list", "ws/my-repo"]) {
        SourceCommand::List { repository, path, revision, max_depth, page } => {
            assert_eq!(repository, "ws/my-repo");
            assert_eq!(path, None);
            assert_eq!(revision, "HEAD");
            assert_eq!(max_depth, None);
            assert_eq!(page, None);
        }
        other @ SourceCommand::Read { .. } => panic!("expected List, got {other:?}"),
    }
}

#[test]
fn parses_repo_source_list_with_all_flags() {
    // --page is Bitbucket's opaque cursor (e.g. `8xhd`), not a number.
    let args = ["list", "ws/my-repo", "--path", "src/commands", "--revision", "feature/x", "--max-depth", "3", "--page", "8xhd"];
    match parse_source(&args) {
        SourceCommand::List { repository, path, revision, max_depth, page } => {
            assert_eq!(repository, "ws/my-repo");
            assert_eq!(path.as_deref(), Some("src/commands"));
            assert_eq!(revision, "feature/x");
            assert_eq!(max_depth, Some(3));
            assert_eq!(page.as_deref(), Some("8xhd"));
        }
        other @ SourceCommand::Read { .. } => panic!("expected List, got {other:?}"),
    }
}

#[test]
fn repo_source_list_rejects_max_depth_zero() {
    let result = Cli::try_parse_from(["bitbucket", "repo", "source", "list", "ws/r", "--max-depth", "0"]);
    assert!(result.is_err(), "max_depth 0 lists nothing and must be refused");
}

#[test]
fn parses_repo_source_read_with_default_revision() {
    match parse_source(&["read", "ws/my-repo", "src/main.rs"]) {
        SourceCommand::Read { repository, path, revision } => {
            assert_eq!(repository, "ws/my-repo");
            assert_eq!(path, "src/main.rs");
            assert_eq!(revision, "HEAD");
        }
        other @ SourceCommand::List { .. } => panic!("expected Read, got {other:?}"),
    }
}

#[test]
fn parses_repo_source_read_with_revision() {
    match parse_source(&["read", "ws/my-repo", "README.md", "--revision", "a1b2c3d"]) {
        SourceCommand::Read { path, revision, .. } => {
            assert_eq!(path, "README.md");
            assert_eq!(revision, "a1b2c3d");
        }
        other @ SourceCommand::List { .. } => panic!("expected Read, got {other:?}"),
    }
}

#[test]
fn repo_source_read_requires_a_path() {
    let result = Cli::try_parse_from(["bitbucket", "repo", "source", "read", "ws/my-repo"]);
    assert!(result.is_err(), "read without a file path must be refused");
}

#[test]
fn repo_source_rejects_short_flags_and_unknown_subcommands() {
    assert!(Cli::try_parse_from(["bitbucket", "repo", "source", "list", "ws/r", "-p", "src"]).is_err());
    assert!(Cli::try_parse_from(["bitbucket", "repo", "source", "get", "ws/r", "a.rs"]).is_err());
}

// --- commit (#297) ---

fn one_commit(commit: &str) -> CommitSelection {
    CommitSelection { commit: Some(commit.to_string()), from: None, to: None, only_changes_of_to: false }
}

#[test]
fn parses_commit_list_with_no_optional_flags() {
    let cli = Cli::try_parse_from(["bitbucket", "commit", "list", "ws/my-repo"]).expect("should parse");

    match cli.command {
        Command::Commit { command: CommitCommand::List { repository, revision, path, page } } => {
            assert_eq!(repository, "ws/my-repo");
            assert_eq!(revision, "HEAD");
            assert_eq!(path, None);
            assert_eq!(page, None);
        }
        other => panic!("expected Commit List, got {other:?}"),
    }
}

#[test]
fn parses_commit_list_with_all_flags() {
    let cli = Cli::try_parse_from([
        "bitbucket", "commit", "list", "ws/my-repo", "--revision", "feature/x", "--path", "src/main.rs", "--page", "2",
    ])
    .expect("should parse");

    match cli.command {
        Command::Commit { command: CommitCommand::List { repository, revision, path, page } } => {
            assert_eq!(repository, "ws/my-repo");
            assert_eq!(revision, "feature/x");
            assert_eq!(path, Some("src/main.rs".to_string()));
            assert_eq!(page, Some(2));
        }
        other => panic!("expected Commit List, got {other:?}"),
    }
}

#[test]
fn parses_commit_changed_files() {
    let cli = Cli::try_parse_from(["bitbucket", "commit", "changed-files", "ws/my-repo", "a1b2c3d", "--page", "3"])
        .expect("should parse");

    match cli.command {
        Command::Commit { command: CommitCommand::ChangedFiles { repository, selection, page } } => {
            assert_eq!(repository, "ws/my-repo");
            assert_eq!(selection, one_commit("a1b2c3d"));
            assert_eq!(page, Some(3));
        }
        other => panic!("expected Commit ChangedFiles, got {other:?}"),
    }
}

#[test]
fn parses_commit_diff_with_no_optional_flags() {
    let cli = Cli::try_parse_from(["bitbucket", "commit", "diff", "ws/my-repo", "a1b2c3d"]).expect("should parse");

    match cli.command {
        Command::Commit { command: CommitCommand::Diff { repository, selection, context, path } } => {
            assert_eq!(repository, "ws/my-repo");
            assert_eq!(selection, one_commit("a1b2c3d"));
            assert_eq!(context, None);
            assert_eq!(path, None);
        }
        other => panic!("expected Commit Diff, got {other:?}"),
    }
}

#[test]
fn parses_commit_diff_with_all_flags() {
    let cli = Cli::try_parse_from([
        "bitbucket", "commit", "diff", "ws/my-repo", "a1b2c3d", "--context", "0", "--path", "src/main.rs",
    ])
    .expect("should parse");

    match cli.command {
        Command::Commit { command: CommitCommand::Diff { context, path, .. } } => {
            assert_eq!(context, Some(0));
            assert_eq!(path, Some("src/main.rs".to_string()));
        }
        other => panic!("expected Commit Diff, got {other:?}"),
    }
}

#[test]
fn commit_commands_refuse_missing_or_malformed_arguments() {
    for args in [
        vec!["bitbucket", "commit", "list"],
        vec!["bitbucket", "commit", "changed-files", "ws/my-repo"],
        vec!["bitbucket", "commit", "diff", "ws/my-repo"],
        // Unlike `repo source list`, the page is a number here, starting at 1.
        vec!["bitbucket", "commit", "list", "ws/my-repo", "--page", "8xhd"],
        vec!["bitbucket", "commit", "list", "ws/my-repo", "--page", "0"],
        vec!["bitbucket", "commit", "changed-files", "ws/my-repo", "a1b2c3d", "--page", "0"],
        vec!["bitbucket", "commit", "list", "ws/my-repo", "-p", "2"],
        // Bitbucket ignores an empty path on /commits: the whole history would
        // pass for the history of one file.
        vec!["bitbucket", "commit", "list", "ws/my-repo", "--path", ""],
        vec!["bitbucket", "commit", "diff", "ws/my-repo", "a1b2c3d", "--path", ""],
    ] {
        assert!(Cli::try_parse_from(&args).is_err(), "should be refused: {args:?}");
    }
}

#[test]
fn parses_a_comparison_on_both_commands() {
    let between = |only_changes_of_to| CommitSelection {
        commit: None,
        from: Some("main".to_string()),
        to: Some("feature/x".to_string()),
        only_changes_of_to,
    };

    let diff = Cli::try_parse_from(["bitbucket", "commit", "diff", "ws/my-repo", "--from", "main", "--to", "feature/x"])
        .expect("should parse");
    let files = Cli::try_parse_from([
        "bitbucket", "commit", "changed-files", "ws/my-repo", "--from", "main", "--to", "feature/x", "--only-changes-of-to",
    ])
    .expect("should parse");

    match diff.command {
        Command::Commit { command: CommitCommand::Diff { selection, .. } } => assert_eq!(selection, between(false)),
        other => panic!("expected Commit Diff, got {other:?}"),
    }
    match files.command {
        Command::Commit { command: CommitCommand::ChangedFiles { selection, .. } } => assert_eq!(selection, between(true)),
        other => panic!("expected Commit ChangedFiles, got {other:?}"),
    }
}

#[test]
fn an_incomplete_or_ambiguous_comparison_is_refused() {
    use clap::error::ErrorKind::{ArgumentConflict, InvalidValue, MissingRequiredArgument};

    for command in ["diff", "changed-files"] {
        for (args, kind) in [
            (vec!["--from", "main"], MissingRequiredArgument),
            (vec!["--to", "dev"], MissingRequiredArgument),
            (vec!["--from", "main", "--only-changes-of-to"], MissingRequiredArgument),
            (vec!["--to", "dev", "--only-changes-of-to"], MissingRequiredArgument),
            (vec!["a1b2c3d", "--from", "main", "--to", "dev"], ArgumentConflict),
            (vec!["a1b2c3d", "--from", "main"], ArgumentConflict),
            (vec!["a1b2c3d", "--to", "dev"], ArgumentConflict),
            (vec!["a1b2c3d", "--only-changes-of-to"], ArgumentConflict),
            (vec!["--from", "", "--to", "dev"], InvalidValue),
            (vec!["--from", "main", "--to", ""], InvalidValue),
        ] {
            let all = [vec!["bitbucket", "commit", command, "ws/my-repo"], args].concat();
            assert_eq!(Cli::try_parse_from(&all).unwrap_err().kind(), kind, "for {all:?}");
        }
    }
}

#[test]
fn missing_commit_arguments_name_only_forms_that_work() {
    // Regression guard: without arguments the error named only <COMMIT>, and
    // --only-changes-of-to alone asked for <COMMIT> too, which it conflicts with.
    for command in ["diff", "changed-files"] {
        let neither = Cli::try_parse_from(["bitbucket", "commit", command, "ws/my-repo"]).unwrap_err().to_string();
        let flag_alone = Cli::try_parse_from(["bitbucket", "commit", command, "ws/my-repo", "--only-changes-of-to"])
            .unwrap_err()
            .to_string();

        // Both forms, with the repository first: clap's own usage line put it last.
        let usage = format!(
            "Usage: bitbucket commit {command} [OPTIONS] <REPOSITORY> <COMMIT>\n       \
             bitbucket commit {command} [OPTIONS] <REPOSITORY> --from <REVISION> --to <REVISION> [--only-changes-of-to]\n"
        );
        assert!(neither.contains(&usage), "got {neither}");
        // --to or --only-changes-of-to alone would be refused, so neither is offered.
        let (missing, _) = neither.split_once("Usage:").unwrap();
        assert!(missing.contains("<COMMIT>") && !missing.contains("--"), "got {missing}");
        assert!(flag_alone.contains(&usage), "got {flag_alone}");
        let (missing, _) = flag_alone.split_once("Usage:").unwrap();
        assert!(missing.contains("--from <REVISION>") && missing.contains("--to <REVISION>"), "got {missing}");
        assert!(!missing.contains("COMMIT"), "got {missing}");
    }
}
