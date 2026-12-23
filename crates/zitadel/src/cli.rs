//! CLI surface definition — all clap structs and enums. No logic.
//!
//! Every flag uses `#[arg(long)]` only; no short aliases.

use clap::{Parser, Subcommand, ValueEnum};
use oauth_user_login::UserId;

/// ZITADEL CLI for LLM agents — manage users, organizations and projects of a ZITADEL instance.
#[derive(Debug, Parser)]
#[command(name = "zitadel", version, about)]
pub struct Cli {
    /// Comma-separated dot-notation paths to project from the JSON output (client-side).
    /// Required on list/search commands: if both this and --select-all are omitted, the
    /// command fails with an error reporting the byte size of the full response and its
    /// top-level field names, so you can retry with an informed --select. Commands whose
    /// output is small and fixed-shape (e.g. auth whoami) print in full regardless — see
    /// that command's own --help.
    /// Example: --select user.id,user.userName
    #[arg(long, global = true, value_name = "PATHS", conflicts_with = "select_all")]
    pub select: Option<String>,

    /// Explicitly print the full, unfiltered JSON response instead of specifying --select.
    /// Still refused if the response exceeds a fixed byte cap (currently 30000 bytes) — the
    /// error reports the actual size and top-level fields so you can retry with --select.
    #[arg(long, global = true, conflicts_with = "select")]
    pub select_all: bool,

    /// Act as the person with this id instead of the service user: the human who
    /// logged in with `zitadel auth login --user <USER_ID>`. The id is your own name
    /// for that person, a lowercase slug (a-z, 0-9, '.', '_', '-', ':', e.g. jane.doe or chat:u123).
    /// Without it every command acts as the service user (`zitadel auth login`). The
    /// service user and every person are stored side by side and renewed
    /// automatically, so switching between them needs no new login. On `init`,
    /// `auth login`, `auth whoami`, `auth logout` and `doctor` it selects which
    /// identity to log in, check or remove.
    /// A command that fails because this identity needs a new login (nothing
    /// stored, or the person's refresh token refused) exits with code 3; any
    /// other error exits with 1, or 2 for invalid arguments.
    #[arg(long, global = true, value_name = "USER_ID", value_parser = UserId::parse)]
    pub user: Option<UserId>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Configure the CLI for a ZITADEL instance, log in, and verify with doctor
    ///
    /// Prints numbered console setup steps, then asks for whatever the flags didn't
    /// give, like jira and bitbucket init: the instance URL (only when app.json has
    /// none), then the service user's whole key JSON (input hidden on a terminal)
    /// or, with `--user <USER_ID>` / --user-app, the Native app client id. A flag
    /// skips its question; an empty answer writes nothing; piped stdin is read one
    /// line per answer. Like jira init, the key (or client id) is asked on every run
    /// unless its flag is given; other stored values are kept. Steps and questions go
    /// to stderr, stdout carries only JSON. Writes app.json (mode 0600, merged with the existing one),
    /// logs in as the service user (with `--user <USER_ID>`: as that person, through
    /// the browser), then prints the doctor JSON report for that identity and exits
    /// non-zero if any check fails. Changing the instance URL (--instance-url)
    /// removes every stored login. With --user-app: logs nobody in (not even the
    /// service user) and prints only the `app_config` check.
    #[command(after_help = "Examples:\n  zitadel init                                                       # asks the instance URL and the key JSON\n  zitadel init --instance-url https://acme.zitadel.cloud --key-file ~/Downloads/123456789.json\n  zitadel init --user jane.doe --client-id 123456789@zitadel-cli   # add the Native app and log jane.doe in\n  zitadel init --user-app --instance-url https://acme.zitadel.cloud --client-id 123456789@zitadel-cli   # Native app only, nobody logged in")]
    Init {
        /// Instance base URL, e.g. `https://acme.zitadel.cloud` or your self-hosted domain.
        /// Asked for when app.json has none; passing it is the way to change it, and
        /// discards every stored login.
        #[arg(long)]
        instance_url: Option<String>,
        /// Path to the service user's JSON key file downloaded from the console
        /// (Users > Service Users > <user> > Keys > New, type JSON). Its content is
        /// copied into app.json; the file itself is no longer needed afterwards.
        /// Without it, `init` asks for the key JSON to be pasted (hidden on a terminal).
        /// With `--user <USER_ID>` / --user-app it is not asked, but a given file is still
        /// validated and stored (only the service user needs it).
        #[arg(long, value_name = "PATH")]
        key_file: Option<std::path::PathBuf>,
        /// Client id of a Native application (PKCE), needed only by people (`--user <USER_ID>`), shared by all of them.
        /// Asked for by `init --user <USER_ID>` / `init --user-app` when omitted.
        #[arg(long)]
        client_id: Option<String>,
        /// Set up only what people log in with (instance URL and the Native app's
        /// --client-id) and log nobody in, e.g. on a server nobody sits at: people then
        /// log in with `zitadel auth login --user <USER_ID> --remote`. Prints the
        /// `app_config` check instead of the full doctor report. Takes no --user.
        #[arg(long)]
        user_app: bool,
    },
    /// Check configuration, credentials, API reachability and the identity's roles
    ///
    /// Runs four checks in order and prints a JSON report with a status field
    /// ("ok", "error" or "skipped") per check: `app_config` (app.json), `credentials`
    /// (stored token, renewed if expiring; identity is `service_user` or `user`),
    /// api (GET /auth/v1/users/me) and memberships (the administrator roles of the
    /// identity per instance/organization/project — these decide which commands
    /// will succeed). Later checks are skipped when an earlier one fails. Exits
    /// non-zero unless every check is ok. Checks the service user, or the person
    /// with `--user <USER_ID>`. Also reports `pending_login` (that person's two-step
    /// `auth login --user <USER_ID> --remote` waiting for its code) and `identities`
    /// (whether the service user is logged in, the ids of the people logged in, and
    /// credentials files of earlier layouts, credentials.json and
    /// credentials-user.json, no longer read): informational, never counted in the
    /// exit code. A 401 from the live call renews the token once and repeats it; if
    /// that renewal fails, `credentials` reports it and the later checks are
    /// skipped. Always prints the full report regardless
    /// of --select (an explicit --select is still honored).
    #[command(after_help = "Examples:\n  zitadel doctor\n  zitadel doctor --user jane.doe\n  zitadel doctor --select memberships")]
    Doctor,
    /// Work with users (human and service users) of the instance
    User {
        #[command(subcommand)]
        command: UserCommand,
    },
    /// Work with organizations of the instance
    Organization {
        #[command(subcommand)]
        command: OrganizationCommand,
    },
    /// Work with projects (containers for applications and roles)
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    /// Manage authentication with the ZITADEL instance
    Auth {
        #[command(subcommand)]
        command: AuthCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum AuthCommand {
    /// Log in and save credentials to credentials-service.json (or `users/<USER_ID>/credentials.json` with `--user <USER_ID>`)
    ///
    /// Default: logs in as the service user configured in app.json (private key
    /// JWT) — no browser, no human interaction; this is the mode for agents.
    /// With `--user <USER_ID>`: logs in as that person through the browser
    /// (authorization code + PKCE on the Native app configured with `init
    /// --client-id`, shared by every person; listens on localhost:8080 for the
    /// redirect). Each login replaces only its own identity's credentials
    /// (credentials-service.json / `users/<USER_ID>/credentials.json`) and its token
    /// is renewed automatically (one renewal at a time per identity, so parallel
    /// calls are safe), so this is normally needed once per identity; afterwards
    /// every command acts as the service user, or as that person when it is given
    /// `--user <USER_ID>`. What each may do is decided by the
    /// ZITADEL administrator roles of that identity (e.g. `IAM_OWNER`, `ORG_OWNER`).
    ///
    /// With `--user <USER_ID> --remote`: a two-step login for a person who is not at this
    /// machine. Step 1 (--remote --redirect-uri) opens no browser and listens on no
    /// port: it prints JSON `{authorize_url, state, expires_at}` for the caller to hand
    /// to the person. The provider then redirects the person to --redirect-uri (it
    /// must be registered on the Native app) with `code` and `state`. Step 2
    /// (--code --state) exchanges the code and saves the credentials, then prints
    /// what `auth whoami --user <USER_ID>` prints. The pending login expires after 10
    /// minutes, its state is single-use, and it lives in that person's folder of this
    /// config folder (`XDG_CONFIG_HOME`), so several people can be mid-login at once.
    #[command(after_help = "Examples:\n  zitadel auth login          # service user (agents)\n  zitadel auth login --user jane.doe   # jane.doe, via the browser\n  zitadel auth login --user jane.doe --remote --redirect-uri https://app.example.com/oauth/callback   # step 1\n  zitadel auth login --user jane.doe --code <CODE> --state <STATE>                                   # step 2")]
    Login {
        /// Step 1 of a two-step login for someone not at this machine: print the authorize URL instead of opening a browser
        // "needs --user <USER_ID>" is checked in LoginMode::from_flags: clap's
        // `requires` cannot see a global --user written before the subcommand.
        #[arg(long, requires = "redirect_uri", conflicts_with_all = ["code", "state"])]
        remote: bool,
        /// With --remote: where the provider sends the person back; must be registered on the Native app
        #[arg(long, requires = "remote")]
        redirect_uri: Option<String>,
        /// Step 2: the `code` query parameter the provider appended to the redirect URI
        #[arg(long, requires = "state")]
        code: Option<String>,
        /// Step 2: the `state` query parameter the provider appended to the redirect URI
        #[arg(long, requires = "code")]
        state: Option<String>,
    },
    /// Show the identity the CLI acts as: the service user, or the person with `--user <USER_ID>`
    ///
    /// Prints the ZITADEL user behind the selected identity's stored credentials (GET /auth/v1/users/me):
    /// id, userName, loginNames, its organization (details.resourceOwner) and whether
    /// it is a service user ("machine") or a human ("human"). Always prints the full
    /// response regardless of --select — it is a single small object. An explicit
    /// --select is still honored.
    #[command(after_help = "Examples:\n  zitadel auth whoami\n  zitadel auth whoami --user jane.doe\n  zitadel auth whoami --select user.id,user.userName,user.details.resourceOwner")]
    Whoami,
    /// Remove the stored login of the service user, or of the person with `--user <USER_ID>`
    ///
    /// Deletes that identity's credentials (for a person, their whole folder,
    /// including a pending remote login) from this machine, so commands can no
    /// longer act as it until it logs in again. Other identities are untouched.
    /// app.json is kept. Local only: the tokens are not revoked at ZITADEL.
    /// Prints JSON `{"logged_out": "service"}` or `{"logged_out": "user:<USER_ID>"}`;
    /// fails if that identity had no stored login. Always prints its full result
    /// regardless of --select.
    #[command(after_help = "Examples:\n  zitadel auth logout --user jane.doe\n  zitadel auth logout")]
    Logout,
}

#[derive(Debug, Subcommand)]
pub enum UserCommand {
    /// Search users across the organizations the identity may read
    ///
    /// Calls ZITADEL's v2 `ListUsers` (POST /v2/users). All filters are optional and
    /// combined with AND; --email and --username match "contains", case-insensitive;
    /// --email-exact matches the whole address, case-insensitive.
    /// Without filters, lists every user the identity is allowed to read (requires
    /// the user.read permission, e.g. `ORG_OWNER` or `ORG_USER_MANAGER` on the user's
    /// organization). Pagination: --limit/--offset; the response's
    /// details.totalResult is the total number of matches (absent when there are
    /// none). Each result has userId, username, state, details.resourceOwner (its
    /// organization) and either a "human" (profile, email with isVerified, phone) or a
    /// "machine" object. --select (or --select-all) is required.
    #[command(after_help = "Examples:\n  zitadel user search --email @acme.com --select result.userId,result.username,result.human.email.email\n  zitadel user search --email-exact jane@acme.com --select result.userId,result.human.email.isVerified\n  zitadel user search --username john --state active --select result.userId,result.state\n  zitadel user search --organization-id 123456789 --limit 50 --offset 50 --select details.totalResult,result.userId")]
    Search {
        /// Email contains this text (case-insensitive), e.g. "@acme.com" or a full address
        #[arg(long)]
        email: Option<String>,
        /// Email is exactly this address (case-insensitive); a fragment matches nothing.
        /// Use it to find the user behind a known address, then check
        /// result.human.email.isVerified
        #[arg(long, value_name = "ADDRESS", conflicts_with = "email")]
        email_exact: Option<String>,
        /// Username contains this text (case-insensitive)
        #[arg(long)]
        username: Option<String>,
        /// Only users in this state
        #[arg(long, value_enum)]
        state: Option<UserState>,
        /// Only users belonging to this organization id
        #[arg(long)]
        organization_id: Option<String>,
        /// Maximum number of results to return
        #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(1..))]
        limit: u32,
        /// Number of results to skip (for paging through results)
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
    /// Get one user by id
    ///
    /// Calls ZITADEL's v2 `GetUserByID` (GET /v2/users/<user-id>). Returns
    /// details plus user: userId, username, state, loginNames, details.resourceOwner
    /// (its organization) and a "human" (profile, email, phone) or "machine" object.
    /// Always prints the full response regardless of --select — it is a single
    /// object (an explicit --select is still honored). Use user search to find ids.
    #[command(after_help = "Examples:\n  zitadel user get 123456789012345678\n  zitadel user get 123456789012345678 --select user.username,user.state,user.human.email.email")]
    Get {
        /// The user's id (`userId` in user search results)
        user_id: String,
    },
    /// List a user's authorizations: the project roles assigned to them
    ///
    /// Calls ZITADEL's v2 `ListAuthorizations` (POST
    /// /zitadel.authorization.v2.AuthorizationService/ListAuthorizations) filtered by
    /// the user, after checking the user exists: an unknown user id is an error (404),
    /// while a user with no authorizations gives an empty result (no
    /// `authorizations` key, no `pagination.totalResult`). Each authorization has id,
    /// state (`STATE_ACTIVE` / `STATE_INACTIVE`), project (id, name, organizationId),
    /// organization (id, name), user and roles (key, displayName, group; absent when
    /// none are assigned). Needs the `user.grant.read` permission, e.g. the read-only
    /// `ORG_OWNER_VIEWER` on the organization. Pagination: --limit/--offset;
    /// pagination.totalResult is the total number of matches. --select (or
    /// --select-all) is required.
    #[command(after_help = "Examples:\n  zitadel user authorizations 123456789012345678 --select authorizations.project.id,authorizations.roles.key,authorizations.state\n  zitadel user authorizations 123456789012345678 --project-id 987654321098765432 --state active --select authorizations.roles.key")]
    Authorizations {
        /// The user's id (`userId` in user search results)
        user_id: String,
        /// Only authorizations on this project id
        #[arg(long)]
        project_id: Option<String>,
        /// Only authorizations in this state
        #[arg(long, value_enum)]
        state: Option<AuthorizationState>,
        /// Maximum number of results to return
        #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(1..))]
        limit: u32,
        /// Number of results to skip (for paging through results)
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
    /// List the external accounts linked to a user (identity provider links)
    ///
    /// Calls ZITADEL's v2 `ListIDPLinks` (POST /v2/users/<user-id>/links/_search) after
    /// checking the user exists: an unknown user id is an error (404), while a user
    /// with no links gives an empty result (only `details`, no `result`). Each link has
    /// idpId, idpName (added by the CLI from GET /v2/idps/<id>; absent if the identity
    /// provider can't be read), and userId / userName — the account's id and name AT
    /// THE IDENTITY PROVIDER (e.g. the Google account id), not the ZITADEL user id.
    /// There is no reverse lookup (from an external account to its ZITADEL user):
    /// ZITADEL has no API for it. Needs read access to users, e.g. the read-only
    /// `ORG_OWNER_VIEWER`. Pagination: --limit/--offset. --select (or --select-all) is
    /// required.
    #[command(after_help = "Examples:\n  zitadel user idp-links 123456789012345678 --select result.idpId,result.idpName,result.userId\n  zitadel user idp-links 123456789012345678 --select details.totalResult,result.userName")]
    IdpLinks {
        /// The user's id (`userId` in user search results)
        user_id: String,
        /// Maximum number of results to return
        #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(1..))]
        limit: u32,
        /// Number of results to skip (for paging through results)
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
}

#[derive(Debug, Subcommand)]
pub enum OrganizationCommand {
    /// List the organizations the identity may read
    ///
    /// Calls ZITADEL's v2 `ListOrganizations` (POST /v2/organizations/_search).
    /// Visibility depends on the identity's roles: an instance administrator
    /// (`IAM_OWNER`) sees every organization, an `ORG_OWNER` only its own. Each result
    /// has id, name, state, primaryDomain. Pagination: --limit/--offset; the
    /// response's details.totalResult is the total number of matches (absent when
    /// there are none). --select (or --select-all) is required.
    #[command(after_help = "Examples:\n  zitadel organization list --select result.id,result.name,result.state\n  zitadel organization list --name acme --select result.id,result.name")]
    List {
        /// Name contains this text (case-insensitive)
        #[arg(long)]
        name: Option<String>,
        /// Maximum number of results to return
        #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(1..))]
        limit: u32,
        /// Number of results to skip (for paging through results)
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    /// List the projects the identity may read
    ///
    /// Calls ZITADEL's v2 `ListProjects` (`ProjectService`). Filters are optional and
    /// combined with AND. Requires the project.read permission (e.g. `ORG_OWNER` or
    /// `PROJECT_OWNER`); only projects the identity may read are returned. Each
    /// project has projectId, name, state, organizationId, creationDate,
    /// changeDate. Pagination: --limit/--offset; the response's
    /// pagination.totalResult is the total number of matches (absent when there are
    /// none). --select (or --select-all) is required.
    #[command(after_help = "Examples:\n  zitadel project list --select projects.projectId,projects.name\n  zitadel project list --organization-id 123456789 --name app --select pagination.totalResult,projects.projectId,projects.name")]
    List {
        /// Name contains this text (case-insensitive)
        #[arg(long)]
        name: Option<String>,
        /// Only projects owned by this organization id
        #[arg(long)]
        organization_id: Option<String>,
        /// Maximum number of results to return
        #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(1..))]
        limit: u32,
        /// Number of results to skip (for paging through results)
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
}

/// User states accepted by `user search --state` (ZITADEL v2 `UserState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum UserState {
    Active,
    Inactive,
    Deleted,
    Locked,
    Initial,
}

/// Authorization states accepted by `user authorizations --state` (ZITADEL v2
/// authorization `State`; it rejects anything else with a 400).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum AuthorizationState {
    Active,
    Inactive,
}

#[cfg(test)]
#[path = "tests/cli_tests.rs"]
mod tests;
