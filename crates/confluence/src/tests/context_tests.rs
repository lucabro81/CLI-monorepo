#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;

use super::print_json;
use crate::error::CliError;
use cli_fields::{RenderError, Select};

#[test]
fn required_select_returns_select_error() {
    let value = json!({"summary": "x", "status": "open"});

    let err = print_json(&value, Select::Required).expect_err("should require --select");
    match err {
        CliError::Select(RenderError::SelectRequired { size, available_fields }) => {
            assert!(size > 0);
            assert_eq!(available_fields, "top-level fields: status, summary");
        }
        other => panic!("expected CliError::Select(SelectRequired), got {other:?}"),
    }
}

#[test]
fn select_all_still_succeeds() {
    let value = json!({"summary": "x", "status": "open"});

    assert!(print_json(&value, Select::All).is_ok());
}

#[test]
fn non_empty_fields_still_succeeds() {
    let value = json!({"summary": "x", "status": "open"});

    assert!(print_json(&value, Select::Fields(&["summary"])).is_ok());
}

// --- identities (issue #164) ---

use std::path::Path;

use atlassian_auth::{AppConfig, Identity, LoginError, OAuthConfig, OAuthConfigError};
use oauth_user_login::UserId;

use super::{app_config_error, login_command, login_error_to_cli, oauth_section};

fn alice() -> Identity {
    Identity::User(UserId::parse("alice").unwrap())
}

fn app(service: bool, user: bool) -> AppConfig {
    let config = || OAuthConfig {
        client_id: "id".to_string(),
        client_secret: "secret".to_string(),
        redirect_uri: OAuthConfig::REDIRECT_URI.to_string(),
    };
    AppConfig {
        service: service.then(config),
        user: user.then(config),
    }
}

#[test]
fn login_command_names_the_identity() {
    assert_eq!(login_command(&Identity::Service), "confluence auth login");
    assert_eq!(login_command(&alice()), "confluence auth login --user alice");
}

#[test]
fn oauth_section_returns_the_section_of_the_requested_identity() {
    let path = Path::new("/cfg/confluence-cli/app.json");

    assert!(oauth_section(app(true, false), &Identity::Service, path).is_ok());
    assert!(oauth_section(app(false, true), &alice(), path).is_ok());
}

#[test]
fn a_missing_service_section_says_to_run_init_for_the_service_account() {
    let err = oauth_section(app(false, true), &Identity::Service, Path::new("/cfg/confluence-cli/app.json"))
        .unwrap_err()
        .to_string();

    assert_eq!(
        err,
        "app.json at /cfg/confluence-cli/app.json has no \"service\" section (the Service Account credential \
        used without --user). Run: confluence init --client-id <ID> --client-secret <SECRET>"
    );
}

#[test]
fn a_missing_user_section_says_to_run_init_for_the_3lo_app() {
    let err = oauth_section(app(true, false), &alice(), Path::new("/cfg/confluence-cli/app.json"))
        .unwrap_err()
        .to_string();

    assert_eq!(
        err,
        "app.json at /cfg/confluence-cli/app.json has no \"user\" section (the 3LO app every person logs in \
        with). Run: confluence init --user alice --client-id <ID> --client-secret <SECRET>, \
        or confluence init --user-app --client-id <ID> --client-secret <SECRET> to set it up without logging anyone in"
    );
}

#[test]
fn a_legacy_app_config_names_both_init_commands() {
    let err = app_config_error(OAuthConfigError::LegacyFormat, Path::new("/cfg/confluence-cli/app.json")).to_string();

    assert_eq!(
        err,
        "app.json at /cfg/confluence-cli/app.json uses the old single-identity format (client_id at top level). \
        Recreate it: confluence init --client-id <ID> --client-secret <SECRET> for the Service Account, \
        and confluence init --user <USER_ID> --client-id <ID> --client-secret <SECRET> for the 3LO app used with --user"
    );
}

#[test]
fn a_missing_app_config_names_both_init_commands() {
    let path = Path::new("/cfg/confluence-cli/app.json");
    let err = app_config_error(OAuthConfigError::NotFound(path.to_path_buf()), path).to_string();

    assert!(err.starts_with("app credentials file not found at /cfg/confluence-cli/app.json."), "{err}");
    assert!(err.contains("confluence init --client-id <ID> --client-secret <SECRET>"), "{err}");
    assert!(err.contains("confluence init --user <USER_ID> --client-id <ID> --client-secret <SECRET>"), "{err}");
}

#[test]
fn missing_service_credentials_suggest_login_or_the_user_flag() {
    let err = login_error_to_cli(LoginError::Io(std::io::ErrorKind::NotFound.into()), Path::new("/c/credentials.json"), &Identity::Service).to_string();

    assert_eq!(
        err,
        "not logged in as the service account. Run: confluence auth login. \
        To act as a person logged in with confluence auth login --user <USER_ID>, pass --user <USER_ID> instead"
    );
}

#[test]
fn missing_user_credentials_name_the_person_and_their_login() {
    let err = login_error_to_cli(LoginError::Io(std::io::ErrorKind::NotFound.into()), Path::new("/c/credentials.json"), &alice()).to_string();

    assert_eq!(
        err,
        "user alice is not logged in. Run: confluence auth login --user alice \
        (the person must approve the login in a browser)"
    );
}

#[test]
fn a_failed_renewal_names_the_login_of_the_same_identity() {
    let user = login_error_to_cli(LoginError::TokenExchange("invalid_grant".to_string()), Path::new("/c/credentials.json"), &alice());
    let service = login_error_to_cli(LoginError::TokenExchange("invalid_grant".to_string()), Path::new("/c/credentials.json"), &Identity::Service);

    assert!(user.to_string().ends_with("Run: confluence auth login --user alice"), "{user}");
    assert!(service.to_string().ends_with("Run: confluence auth login"), "{service}");
}

#[test]
fn credentials_of_the_wrong_identity_mean_that_identity_is_not_logged_in() {
    // Regression guard (issue #164 review): a human slot without a refresh
    // token must not be renewed as the app.
    let err = login_error_to_cli(LoginError::WrongIdentity("x"), Path::new("/c/credentials.json"), &alice()).to_string();

    assert!(err.starts_with("user alice is not logged in. Run: confluence auth login --user alice"), "{err}");
}

#[test]
fn an_unwritable_credentials_file_names_the_file_not_a_relogin() {
    // Regression guard (#175 review): a failed save or lock after a renewal
    // used to read "not logged in", and logging in again would not fix it.
    let err = login_error_to_cli(
        LoginError::SaveCredentials("permission denied".to_string()),
        Path::new("/c/credentials.json"),
        &alice(),
    );

    assert!(
        matches!(&err, CliError::SaveCredentialsFailed { path, reason }
            if path == "/c/credentials.json" && reason == "could not write credentials file: permission denied"),
        "got {err:?}"
    );
}

// ── issue #194: exit code 3 only when the identity needs a new login ──────

#[test]
fn a_refused_refresh_of_a_person_asks_for_their_login_and_exits_3() {
    let err = login_error_to_cli(
        LoginError::TokenRejected("403 Forbidden: {\"error\":\"invalid_grant\"}".to_string()),
        Path::new("/c/credentials.json"),
        &alice(),
    );

    assert_eq!(
        err.to_string(),
        "the login of user alice is no longer valid (403 Forbidden: {\"error\":\"invalid_grant\"}): \
        the refresh token expired or was revoked. Run: confluence auth login --user alice \
        (the person must approve the login in a browser)"
    );
    assert_eq!(err.exit_code(), 3);
}

#[test]
fn a_refused_service_renewal_is_not_a_missing_login() {
    // The Service Account's grant is the app's own credentials: a refusal means
    // app.json is wrong, and logging in again with it would not help.
    let err = login_error_to_cli(
        LoginError::TokenRejected("401 Unauthorized: invalid_client".to_string()),
        Path::new("/c/credentials.json"),
        &Identity::Service,
    );

    assert!(matches!(err, CliError::TokenRefreshFailed { .. }), "{err:?}");
    assert_eq!(err.exit_code(), 1);
}

#[test]
fn a_transient_renewal_failure_exits_1() {
    // Network errors, 429, 5xx: retrying may work, a new login is not needed.
    let err = login_error_to_cli(LoginError::TokenExchange("503 Service Unavailable".to_string()), Path::new("/c/credentials.json"), &alice());

    assert!(matches!(err, CliError::TokenRefreshFailed { .. }), "{err:?}");
    assert_eq!(err.exit_code(), 1);
}

#[test]
fn a_missing_or_mismatched_login_exits_3() {
    let missing = || LoginError::Io(std::io::ErrorKind::NotFound.into());
    for (error, identity) in [
        (missing(), Identity::Service),
        (missing(), alice()),
        (LoginError::WrongIdentity("x"), Identity::Service),
        (LoginError::WrongIdentity("x"), alice()),
    ] {
        let err = login_error_to_cli(error, Path::new("/c/credentials.json"), &identity);
        assert_eq!(err.exit_code(), 3, "{err}");
    }
}

#[test]
fn an_unreadable_credentials_file_is_an_io_error_not_a_missing_login() {
    // It exists but can't be read (permissions): a new login would hit the same wall.
    let err = login_error_to_cli(
        LoginError::Io(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "permission denied")),
        Path::new("/c/credentials.json"),
        &alice(),
    );

    assert_eq!(err.to_string(), "I/O error: could not read /c/credentials.json: permission denied");
    assert_eq!(err.exit_code(), 1);
}

#[test]
fn every_other_error_exits_1() {
    for err in [
        CliError::ApiError { status: 401, body: "unauthorized".to_string() },
        CliError::SaveCredentialsFailed { path: "/c".to_string(), reason: "x".to_string() },
        CliError::NothingToLogOut { label: "user:alice".to_string(), login: "confluence auth login --user alice".to_string() },
        CliError::UserAppMissing { path: "/c".to_string(), id: "alice".to_string() },
        CliError::DoctorCheckFailed,
    ] {
        assert_eq!(err.exit_code(), 1, "{err}");
    }
}

// ── issue #240: renewing after a 401 ──────────────────────────────────────

mod rejected_token {
    use super::super::{client_error_to_cli, rejected_token_renewer};
    use crate::auth::{Credentials, Identity, OAuthConfig, UserId, credentials_path, save_credentials};
    use crate::client::ClientError;
    use crate::error::CliError;

    fn alice() -> Identity {
        Identity::User(UserId::parse("alice").unwrap())
    }

    fn app() -> OAuthConfig {
        OAuthConfig {
            client_id: "id".to_string(),
            client_secret: "secret".to_string(),
            redirect_uri: "http://localhost:8080/callback".to_string(),
        }
    }

    #[test]
    fn a_person_logged_out_meanwhile_needs_a_new_login_and_exits_3() {
        let dir = tempfile::tempdir().unwrap();
        let path = credentials_path(dir.path(), &alice());

        let err = rejected_token_renewer(app(), path, alice())("at").unwrap_err();

        assert!(matches!(&err, CliError::NotAuthenticatedUser { id } if id == "alice"), "got {err:?}");
        assert_eq!(err.exit_code(), 3);
    }

    #[test]
    fn a_token_another_call_already_renewed_is_returned_without_a_request() {
        let dir = tempfile::tempdir().unwrap();
        let path = credentials_path(dir.path(), &alice());
        let stored = Credentials {
            access_token: "at-renewed-meanwhile".to_string(),
            refresh_token: Some("rt".to_string()),
            expires_at: u64::MAX,
            cloud_id: "cid".to_string(),
            site_url: None,
        };
        save_credentials(&path, &stored).unwrap();

        let token = rejected_token_renewer(app(), path, alice())("at-revoked").unwrap();

        assert_eq!(token, "at-renewed-meanwhile");
    }

    #[test]
    fn a_renewal_error_reaches_the_user_unchanged() {
        let renewal = ClientError::Renewal(Box::new(CliError::UserLoginExpired {
            reason: "r".to_string(),
            id: "alice".to_string(),
        }));

        let err = client_error_to_cli(renewal);

        assert!(matches!(&err, CliError::UserLoginExpired { id, .. } if id == "alice"), "got {err:?}");
        assert_eq!(err.exit_code(), 3);
    }
}

// --- nextCursor (issue #271) ---

mod next_cursor {
    use serde_json::json;

    use super::super::add_next_cursor;

    #[test]
    fn takes_the_cursor_out_of_links_next_among_other_parameters() {
        let mut value = json!({
            "results": [],
            "_links": {"next": "/wiki/api/v2/pages/547/direct-children?limit=3&cursor=eyJpZCI6IjEifQ&sort=id"}
        });

        add_next_cursor(&mut value);

        assert_eq!(
            value,
            json!({
                "results": [],
                "_links": {"next": "/wiki/api/v2/pages/547/direct-children?limit=3&cursor=eyJpZCI6IjEifQ&sort=id"},
                "nextCursor": "eyJpZCI6IjEifQ"
            })
        );
    }

    #[test]
    fn decodes_a_url_encoded_cursor_once() {
        // `--cursor` encodes its value again, so nextCursor must be the decoded form:
        // %3D becomes `=`, while `%2525` decodes to `%25`, not to `%`.
        let mut value = json!({"_links": {"next": "/wiki/api/v2/spaces?cursor=ab%2Bc%3D%3D%2525&limit=25"}});

        add_next_cursor(&mut value);

        assert_eq!(value["nextCursor"], json!("ab+c==%25"));
    }

    #[test]
    fn adds_nothing_on_the_last_page() {
        for last_page in [json!({"results": []}), json!({"results": [], "_links": {}}), json!({"_links": {"base": "x"}})] {
            let mut value = last_page.clone();

            add_next_cursor(&mut value);

            assert_eq!(value, last_page);
        }
    }

    #[test]
    fn adds_nothing_when_links_next_has_no_cursor_parameter() {
        for next in ["/wiki/api/v2/spaces?limit=25", "/wiki/api/v2/spaces", "/wiki/api/v2/spaces?cursor=", "/wiki/api/v2/spaces?xcursor=a"] {
            let original = json!({"_links": {"next": next}});
            let mut value = original.clone();

            add_next_cursor(&mut value);

            assert_eq!(value, original, "{next}");
        }
    }
}

#[test]
fn an_invalid_path_segment_names_the_value() {
    // #286: a value that can't be one URL path segment is refused before any request.
    let error = super::client_error_to_cli(crate::client::ClientError::InvalidPathSegment(
        url_path_segment::InvalidSegment { value: "..".to_string() },
    ));
    match &error {
        crate::error::CliError::InvalidPathSegment { value } => assert_eq!(value, ".."),
        other => panic!("unexpected {other:?}"),
    }
    let message = error.to_string();
    assert!(message.contains("'..'") && message.contains("page id"), "{message}");
}
