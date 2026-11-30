//! Top-level error type for the `confluence` CLI.
//!
//! `CliError` is the single error type that surfaces to the user. Every
//! variant carries a self-contained message — what went wrong and what the
//! caller (human or LLM) should do to fix it. Messages are plain text with
//! no colors, symbols, or formatting.
//!
//! Internal module errors (`LoginError`, `ClientError`, `OAuthConfigError`)
//! are mapped to `CliError` at the `run()` boundary in `main.rs` or in the
//! relevant command handler. They are never exposed directly to the user.

use thiserror::Error;

/// Top-level CLI error. Every variant carries a self-contained message:
/// what went wrong and what the caller should do to fix it.
/// No colors, symbols, or formatting — output is designed to be read by an LLM.
#[derive(Debug, Error)]
pub enum CliError {
    #[error(
        "app credentials file not found at {path}. Create it with: \
        confluence init --client-id <ID> --client-secret <SECRET> (Service Account, the default identity) \
        and/or confluence init --user <USER_ID> --client-id <ID> --client-secret <SECRET> (3LO app, used with --user <USER_ID>)"
    )]
    AppConfigNotFound { path: String },

    #[error(
        "app credentials file at {path} is not valid: {reason}. Expected format: \
        {{\"service\": {{\"client_id\": \"...\", \"client_secret\": \"...\"}}, \
        \"user\": {{\"client_id\": \"...\", \"client_secret\": \"...\"}}}} (either section may be omitted). \
        Fix or delete the file, then run confluence init"
    )]
    AppConfigInvalid { path: String, reason: String },

    #[error(
        "app.json at {path} uses the old single-identity format (client_id at top level). \
        Recreate it: confluence init --client-id <ID> --client-secret <SECRET> for the Service Account, \
        and confluence init --user <USER_ID> --client-id <ID> --client-secret <SECRET> for the 3LO app used with --user"
    )]
    AppConfigLegacy { path: String },

    #[error(
        "app.json at {path} has no \"service\" section (the Service Account credential used without --user). \
        Run: confluence init --client-id <ID> --client-secret <SECRET>"
    )]
    ServiceAppMissing { path: String },

    #[error(
        "app.json at {path} has no \"user\" section (the 3LO app every person logs in with). \
        Run: confluence init --user {id} --client-id <ID> --client-secret <SECRET>, \
        or confluence init --user-app --client-id <ID> --client-secret <SECRET> to set it up without logging anyone in"
    )]
    UserAppMissing { path: String, id: String },

    #[error(
        "init --user-app sets up the 3LO app every person logs in with and logs nobody in, so it takes no --user. \
        Run: confluence init --user-app --client-id <ID> --client-secret <SECRET>, then confluence auth login --user {id}; \
        or confluence init --user {id} --client-id <ID> --client-secret <SECRET> to do both at once"
    )]
    UserAppWithUser { id: String },

    #[error(
        "no home directory found — cannot resolve config path. \
        Set the XDG_CONFIG_HOME environment variable explicitly."
    )]
    NoHomeDirectory,

    #[error(
        "not logged in as the service account. Run: confluence auth login. \
        To act as a person logged in with confluence auth login --user <USER_ID>, pass --user <USER_ID> instead"
    )]
    NotAuthenticatedService,

    #[error(
        "user {id} is not logged in. Run: confluence auth login --user {id} \
        (the person must approve the login in a browser)"
    )]
    NotAuthenticatedUser { id: String },

    #[error(
        "failed to refresh authentication token: {reason}. \
        The session may have been revoked. Run: {login}"
    )]
    TokenRefreshFailed { reason: String, login: String },

    #[error(
        "the login of user {id} is no longer valid ({reason}): the refresh token expired or was revoked. \
        Run: confluence auth login --user {id} (the person must approve the login in a browser)"
    )]
    UserLoginExpired { reason: String, id: String },

    #[error("OAuth login failed: {reason}")]
    LoginFailed { reason: String },

    #[error(
        "remote login failed: {reason}. Start a new remote login with: confluence auth login --user {id} \
        --remote --redirect-uri <redirect-uri>"
    )]
    RemoteLoginFailed { reason: String, id: String },

    #[error(
        "a remote login (--remote, --code, --state) logs in a person and needs --user <USER_ID>. \
        Retry with: confluence auth login --user <USER_ID> --remote --redirect-uri <redirect-uri>, \
        then confluence auth login --user <USER_ID> --code <CODE> --state <STATE>"
    )]
    RemoteLoginNeedsUser,

    #[error(
        "failed to save credentials to {path}: {reason}. \
        Check that the directory exists and is writable."
    )]
    SaveCredentialsFailed { path: String, reason: String },

    #[error("Confluence API request failed: {reason}")]
    ApiRequestFailed { reason: String },

    #[error("Confluence API returned status {status}: {body}")]
    ApiError { status: u16, body: String },

    #[error(
        "'{value}' can't be used as a page id or template id: it would not stay one part of the \
        API path (empty, '.' and '..' are refused). Nothing was sent. Check the value you passed, \
        e.g. a page id like 123456 (find ids with `confluence page search`)"
    )]
    InvalidPathSegment { value: String },

    #[error(
        "Confluence rejected the CQL query \"{cql}\" (400): {body}. Fix the query and retry, e.g. \
        confluence page search --cql \"type=page AND space=ENG AND text~\\\"deploy\\\"\""
    )]
    InvalidCql { cql: String, body: String },

    #[error(
        "no page with id \"{id}\" that this identity can see (Confluence answered 404). Check the id, \
        e.g. with: confluence page search --cql \"type=page AND title~\\\"<words>\\\"\" \
        --select results.content.id,results.content.title"
    )]
    PageNotFound { id: String },

    #[error(
        "Confluence refused to list the comments (403): {body}. The login may lack the read:comment:confluence \
        scope (logins made before it was added lack it), or this identity can't see the page. For the Service Account: add \
        the scope to its OAuth 2.0 credential in admin.atlassian.com, then run confluence auth login. For a \
        person: add it to the 3LO app in the developer console, then run confluence auth login --user <USER_ID>."
    )]
    CommentsForbidden { body: String },

    #[error("no space with key \"{key}\". Find space keys with: confluence space list --select results.key,results.name")]
    SpaceNotFound { key: String },

    #[error("failed to serialize response to JSON: {reason}")]
    JsonSerialize { reason: String },

    #[error(transparent)]
    Select(#[from] cli_fields::RenderError),

    #[error("one or more doctor checks failed. See JSON output above for details.")]
    DoctorCheckFailed,

    #[error("I/O error: {reason}")]
    IoError { reason: String },

    #[error("{field} is empty: nothing was written. Run the same confluence init command again and type it, or pass it with {flag}")]
    EmptyInput { field: &'static str, flag: &'static str },

    #[error("nothing to log out: identity \"{label}\" has no stored login on this machine. To log in: {login}")]
    NothingToLogOut { label: String, login: String },

    #[error(
        "page create requires exactly one of --body, --body-file, or --template-id \
        to supply the page content. Retry with one of them set."
    )]
    PageCreateMissingBodySource,

    #[error(
        "page update requires at least one of --title or --body — otherwise there is \
        nothing to update. Retry with one of them set."
    )]
    PageUpdateMissingTarget,

    #[error(
        "Confluence returned a template response with no body.storage.value field: {reason}. \
        The template may be empty, or this is an unexpected response shape."
    )]
    TemplateBodyMissing { reason: String },

    #[error(
        "template create requires exactly one of --body or --body-file to supply the \
        template content. Retry with one of them set."
    )]
    TemplateCreateMissingBodySource,

    #[error(
        "template update requires at least one of --name, --description, --body, or \
        --body-file — otherwise there is nothing to update. Retry with one of them set."
    )]
    TemplateUpdateMissingTarget,

    #[error(
        "deleting page {id} moves it to the trash (recoverable) unless --purge is also \
        passed, which permanently removes it — but only works on a page that is already \
        trashed. Pass --confirm to execute: confluence page delete {id} --confirm"
    )]
    PageDeleteNotConfirmed { id: String },

    #[error(
        "deleting template {id} is permanent and cannot be undone. \
        Pass --confirm to execute: confluence template delete {id} --confirm"
    )]
    TemplateDeleteNotConfirmed { id: String },

    /// A condition that should be unreachable given valid inputs (e.g. clap's
    /// `conflicts_with` should have already ruled it out). If this surfaces it
    /// indicates a bug in the CLI itself.
    #[error("internal error: {0}")]
    Internal(String),
}

impl CliError {
    /// The process exit code: `oauth_user_login::NOT_LOGGED_IN_EXIT_CODE` (3)
    /// when the selected identity needs a new login (issue #194), 1 otherwise.
    pub fn exit_code(&self) -> u8 {
        match self {
            CliError::NotAuthenticatedService | CliError::NotAuthenticatedUser { .. } | CliError::UserLoginExpired { .. } => {
                oauth_user_login::NOT_LOGGED_IN_EXIT_CODE
            }
            _ => 1,
        }
    }
}
