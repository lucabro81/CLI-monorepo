# CLAUDE.md — crates/zitadel

Architecture and design notes for the `zitadel` crate. Global rules (TDD, error handling, flag conventions, commands) are in the root `CLAUDE.md`.

## Status

`init [--user <id>]`, `init --user-app`, `doctor [--user <id>]`, `auth login [--user <id>]`, `auth whoami [--user <id>]`, `auth logout [--user <id>]`, `user search`, `user get`, `user authorizations` (issue #229), `user idp-links` and `user search --email-exact` (issue #230), `organization list`, `project list` implemented (issue #142). New commands are added one at a time via the `add-cli-command` skill.

## Module map (mirrors crates/google-chat)

```
src/
  commands/
    mod.rs           — pub mod declarations for all command handlers
    auth.rs          — run_login(), run_whoami(), run_logout()           [implemented]
    doctor.rs        — run_doctor(identity)/run_doctor_in(dir, identity),
                       summarize_memberships(), check_identities(); also
                       called by init as final check                    [implemented]
    init.rs          — run_init(), run_init_user_app(), write_config() (shared by
                       both), build_app_config() (merge flags over existing
                       app.json), write_app_config() (mode 0600),
                       discard_instance_credentials(), user_app_report(),
                       check_user_app_flag(); resolve_init_inputs() (what to ask
                       per InitMode, issue #228), ask_on_stdin()/prompt()/
                       read_secret_with() (key JSON hidden on a terminal)  [implemented]
    user.rs          — run(UserCommand); build_search_body(),
                       build_authorizations_body(), build_idp_links_body(),
                       idp_ids(), add_idp_names() (pure)  [search, get, authorizations, idp-links implemented]
    organization.rs  — run(OrganizationCommand); build_list_body() (pure) [list implemented]
    project.rs       — run(ProjectCommand); build_list_body() (pure)    [list implemented]
  auth.rs         — AppConfig, ServiceUserKey (+ from_key_file: validates type/PEM),
                    Credentials; JWT-profile login
                    (service user), authorization code + PKCE login (--user),
                    renew(), load_credentials() (renews under a per-file lock), renew_rejected()
                    (after a 401, same lock, issue #240)/
                    save_credentials() (0600), credentials_path(dir, identity),
                    pending_login_path(dir, id), list_users(), legacy_credentials_files(),
                    remove_identity(); PKCE, the callback listener, Identity/UserId and
                    the secret-file helpers come from crates/oauth-user-login
  client.rs       — ZitadelClient (blocking reqwest); get_json/post_json helpers over send(), which
                    sends through oauth_user_login::BearerToken (with_renewer: a 401 renews once and
                    repeats the request, issue #240); url_with_segment() percent-encodes ids as one
                    path segment; ClientError::{Request, Status, Renewal}
                    [get_current_user, list_my_memberships, search_users, get_user, list_organizations,
                    list_projects, list_authorizations, list_idp_links, get_idp implemented]
  cli.rs          — clap structs only, no logic
  context.rs      — config_dir(), load_app_config(), authenticated_client(identity) (client with
                    rejected_token_renewer(config, path, identity), issue #240),
                    login_error_to_cli(e, path, identity), login_command(identity),
                    client_error_to_cli() (401 → re-login hint, 403 → missing-role hint
                    pointing to doctor, 404 → verify-id hint), print_json(value, select),
                    search_query(limit, offset) + CONTAINS_IGNORE_CASE / EQUALS_IGNORE_CASE
                    (shared by every v2 search body; the latter for user search --email-exact)
  endpoints.rs    — path constants/builders relative to the instance URL, no logic
                    (ids are added by client.rs's url_with_segment: url_path_segment::encode
                    refuses "", "." and ".." (#286), then push encodes the segment)
  error.rs        — CliError (thiserror), incl. transparent Select(cli_fields::RenderError)
  tests/          — *_tests.rs mirroring src/; auth_user_tests.rs = the --user flow
                    (authorize URL, callback error wrapping, exchange, refresh, renew dispatch); (root CLAUDE.md "Test file convention");
                    test_support.rs = one-shot / sequential local HTTP mock servers shared by
                    auth/client tests; fixtures/ = throwaway RSA key pair (test-only)
  main.rs         — pure dispatch: resolve --select/--select-all and --user <USER_ID> (Identity)
                    once, call commands::*
```

## Auth design

Zitadel is its own identity platform (Cloud `https://<instance>.zitadel.cloud` or
self-hosted on a custom domain) — every URL is relative to the configured
`instance_url`. Not Atlassian, so `crates/atlassian-auth` does not apply. PKCE,
`state` and the loopback callback listener come from the shared
`crates/oauth-user-login` library (root CLAUDE.md).

The service user and any number of people, stored side by side (issues #164, #175,
root `CLAUDE.md`'s "Service and per-person identities"): the global `--user <USER_ID>`
flag selects, per call, the service user (default, `credentials-service.json`) or that
person (`users/<id>/credentials.json`); `context::authenticated_client(identity)` loads
and renews (under a per-file lock) only that one, `LoginMode` carries the person's id
and `LoginMode::identity()` decides which file a login writes; `auth logout` removes
one identity's login. `app.json` already held both parts (`service_user` key, Native
app `client_id` shared by every person), so its shape is unchanged.
`--remote`/`--code` without `--user` fail in `LoginMode::from_flags`
(`CliError::RemoteLoginNeedsUser`), since clap can't see a global `--user` placed
before the subcommand. `init --user <id>` logs that person in through the browser; a
changed instance URL removes every stored login (`discard_instance_credentials`).
`init` mirrors `jira init` (issue #228): `resolve_init_inputs` asks, through an injected
reader, the instance URL only when app.json has none, then the service user's whole key
JSON (hidden via `rpassword` on a terminal, a plain line when piped; validated by
`ServiceUserKey::from_key_file`, `CliError::InvalidPastedKey` otherwise) or, for
`--user`/`--user-app`, the Native app client id, on every run unless its flag is given
(like jira re-asking the secret); empty answers are `CliError::EmptyInput`. Verified on a
pty: a 1.8 KB key JSON pasted into `rpassword` arrives whole on macOS; Linux caps a
canonical line at 4095 bytes (a ZITADEL key fits), and a truncated paste would fail
validation, not pass silently.
`init --user-app` (issue #195) shares `init`'s `write_config` but logs nobody in and
prints `user_app_report` (doctor's `check_app_config`, failing without a Native app
`client_id`) as `{"app_config": ...}`; `check_user_app_flag` refuses `--user <id>`
(`CliError::UserAppWithUser`).
Exit code (issue #194): `CliError::exit_code()` returns 3 for
`NotAuthenticatedService`, `NotAuthenticatedUser` (missing, mismatched or corrupted
credentials file) and `UserLoginExpired` (a person's refresh token refused,
`LoginError::TokenRejected`), 1 for everything else; `context::login_error_to_cli` keeps
a refused service user renewal, a transient `TokenExchange`, an unreadable (not missing)
credentials file (`IoError`) and an API `401` that persists with a freshly renewed token
(`ApiUnauthorized`) out of code 3. A 401 first renews the token and repeats the request (issue #240,
root `CLAUDE.md`): a person whose renewal is refused (session ended, token revoked early) gets
`UserLoginExpired`, exit 3, through `ClientError::Renewal`; `doctor` reports that failure in its
`credentials` check.

- **`auth login` (default) — service user, private key JWT** (Zitadel's
  recommended service-account method; no human step, intended for agents).
  - Key file downloaded from the console:
    `{"type":"serviceaccount","keyId":"...","key":"-----BEGIN RSA PRIVATE KEY-----...","userId":"..."}`.
    `init --key-file <path>` copies it inline into `app.json` under `service_user`.
  - Assertion: header `alg=RS256`, `kid=keyId`; claims `iss=sub=userId`,
    `aud=instance_url`, `iat=now`, `exp=now+3600`.
  - `POST <instance_url>/oauth/v2/token` (form):
    `grant_type=urn:ietf:params:oauth:grant-type:jwt-bearer`, `assertion`,
    `scope=openid urn:zitadel:iam:org:project:id:zitadel:aud` (the audience scope is
    what lets the token call Zitadel's own APIs).
  - No refresh token: renewal re-signs a fresh assertion.
- **`auth login --user <id>` — authorization code + PKCE (S256)**, for a person.
  - Needs a **Native** application in a Zitadel project (public client, auth
    method PKCE, redirect `http://localhost:8080/callback`, development mode on
    because of `http`, refresh token enabled). Its Client ID goes in `app.json`.
  - `<instance_url>/oauth/v2/authorize` → browser → callback on `127.0.0.1:8080`
    (`state` checked; stray requests like `/favicon.ico` get 404 and the listener
    keeps waiting) → `/oauth/v2/token` with `code_verifier`.
  - Scopes: `openid profile email offline_access urn:zitadel:iam:org:project:id:zitadel:aud`.
  - Refresh via `refresh_token` grant; a response without a new refresh token keeps
    the old one (a user session never silently turns into the service user).
- **`auth login --user <id> --remote` — the same grant in two steps**, for a person not at
  this machine (issue #146). Step 1 (`start_remote_login`) saves an
  `oauth_user_login::PendingLogin` to that person's `users/<id>/pending-login.json`
  (0600, 10 minutes) and
  prints `{authorize_url, state, expires_at}`; step 2 (`complete_remote_login`, `--code
  --state`) takes it (state single-use, consumed before the exchange), exchanges the
  code with the stored verifier and redirect URI, saves `users/<id>/credentials.json` and
  prints `auth whoami --user <id>`. The remote redirect URI must be registered on the Native app next
  to the loopback one. `doctor` reports it as `pending_login` (outside `all_ok`).
- **Renewal**: `load_credentials` renews when `now + 60 >= expires_at` —
  `refresh_token` present → refresh grant, else re-sign the JWT — holding a lock on
  `<file>.lock` and re-reading the file first, so parallel commands renew once. A lock
  that can't be created is a `SaveCredentials` error (unwritable folder), not a
  missing login.
- **Authorization** is Zitadel's manager roles on the identity (IAM_OWNER,
  ORG_OWNER, ORG_USER_MANAGER, PROJECT_OWNER, …), not OAuth scopes. `doctor`
  reports them so an LLM can tell what it is allowed to do.

## Config layout

`$XDG_CONFIG_HOME/zitadel-cli/` (fallback `~/.config/zitadel-cli/`):

- `app.json` — `{"instance_url": "...", "service_user": {"keyId","key","userId"}?, "client_id": "..."?}`.
  Written by `init`; `service_user` is needed for the default login, `client_id` for `--user <id>`.
- `credentials-service.json` / `users/<id>/credentials.json` — `access_token`, `expires_at`,
  `refresh_token?` (only people's). Fully CLI-managed. Leftover `credentials.json`
  (pre-#164) and `credentials-user.json` (#164) are not read; `doctor`'s
  `identities.legacy_credentials_files` reports them.
- `users/<id>/pending-login.json` — only between the two steps of `auth login --user <id> --remote`:
  `state`, `code_verifier`, `redirect_uri`, `expires_at`. Removed by step 2.

All of them hold secrets and are written through `oauth_user_login::write_secret_file`
(a temporary file renamed over the target, mode `0600`).

## API design notes

- Zitadel v2 REST JSON under `<instance_url>/v2/...` (recommended by Zitadel for new
  integrations); v1 (`/management/v1`, `/auth/v1`) only where v2 has no equivalent.
- Searches are `POST` with a JSON body: `{"query": {"offset", "limit", "asc"}, "queries": [...]}`.
  Pagination is offset/limit; the raw response (incl. `details.totalResult`) is passed through.
  Top-level `queries` are combined with AND. With zero matches the response has no `result`
  and no `totalResult` (only `details.timestamp`).
- **Some v2 services have no REST mapping.** The v2 `ProjectService` returns 404 on any
  `/v2/projects...` REST path; it is reachable only via its Connect-protocol path
  (`POST /zitadel.project.v2.ProjectService/<Method>`) with a plain `application/json`
  body (`application/connect+json` → 415). These newer services also use a different
  shape: request `{"pagination": {...}, "filters": [...]}` with `TEXT_FILTER_METHOD_*`,
  response `{"pagination": {"totalResult", "appliedLimit"}, "projects": [...]}`. Probe a
  new service with both forms before assuming either.
- **Enum filters must be validated client-side** (clap `ValueEnum`): ZITADEL answers an unknown
  enum value (e.g. `"state": "BOGUS"`) with 200 and zero results, not an error — an LLM would
  read that as "nothing matches".

## Implemented commands

| Command | Endpoint | `--select` |
|---|---|---|
| `auth login` | `POST /oauth/v2/token` (jwt-bearer) | n/a (prints a confirmation line) |
| `auth login --user <id>` | `GET /oauth/v2/authorize` (browser) + `POST /oauth/v2/token` (authorization_code + PKCE, refresh_token) | n/a |
| `auth login --user <id> --remote` / `--code --state` | step 1 prints the authorize URL (no request); step 2 `POST /oauth/v2/token` (authorization_code + PKCE) then `GET /auth/v1/users/me` | exempt (`or_all`): step 1's synthesized object, step 2 = whoami |
| `init [--user <id>]` | prints setup steps, asks what the flags didn't give (instance URL if missing; key JSON hidden for the service user, Native app client id with `--user`; issue #228), writes app.json, logs in the selected identity (`POST /oauth/v2/token`; browser with `--user`), runs doctor for it; narrative and questions on stderr, doctor report on stdout | exempt (`or_all`), like doctor |
| `init --user-app` | writes app.json like `init`, logs nobody in (not even the service user), prints only `{"app_config": ...}` (error without a Native app `client_id`); refuses `--user` (issue #195) | exempt (`or_all`) |
| `doctor [--user <id>]` | checks the selected identity (informational `pending_login` and `identities`): `GET /auth/v1/users/me` + `POST /auth/v1/memberships/me/_search` (v1: no v2 equivalent for the caller's own roles) | exempt (`or_all`) |
| `user search` | `POST /v2/users` (v2 `ListUsers`); `--email-exact` = `emailQuery` with `TEXT_QUERY_METHOD_EQUALS_IGNORE_CASE` (issue #230), results carry `human.email.isVerified` | mandatory |
| `user get <user-id>` | `GET /v2/users/{userId}` (v2 `GetUserByID`) | exempt (`or_all`) |
| `user authorizations <user-id>` | `GET /v2/users/{userId}` (existence: ListAuthorizations answers an unknown user like one with no roles) then `POST /zitadel.authorization.v2.AuthorizationService/ListAuthorizations` (Connect path; filters `inUserIds`, `projectId`, `state`); needs `user.grant.read`, verified live that `ORG_OWNER_VIEWER` reads it and gets 403 on writes; empty result has no `authorizations`/`totalResult`, an authorization without roles has no `roles` | mandatory |
| `user idp-links <user-id>` | `GET /v2/users/{userId}` (existence: ListIDPLinks answers an unknown user like one with no links), `POST /v2/users/{userId}/links/_search` (v2 `ListIDPLinks`), then `GET /v2/idps/{id}` per distinct provider to add `idpName` (skipped if unreadable); link `userId`/`userName` are the external account's; no reverse lookup exists in ZITADEL (issue #230: Mercury joins by verified email, then checks the link). Verified live with `ORG_OWNER_VIEWER` | mandatory |
| `organization list` | `POST /v2/organizations/_search` (v2 `ListOrganizations`); visibility follows roles (`IAM_OWNER` all, `ORG_OWNER` own only) | mandatory |
| `project list` | `POST /zitadel.project.v2.ProjectService/ListProjects` (Connect path, see API notes) | mandatory |
| `auth whoami` | `GET /auth/v1/users/me` (v1: no v2 "me" endpoint; `/oidc/v1/userinfo` only returns `sub` with the `openid` scope) | exempt (`or_all`) |
| `auth logout [--user <id>]` | no request: removes the selected identity's stored login, prints `{"logged_out": ...}` | exempt (`or_all`) |

## Testing

```sh
cargo test -p zitadel                 # unit tests, no credentials
cargo test -p zitadel -- --ignored    # e2e against a real instance (see ADDENDUM)
```

`tests/e2e_tests.rs` mostly reads, with the logged-in identity as the fixture; the IdP-link test (issue #230) creates and drops its own `zitadel-cli-e2e-*` fixtures (`LinkedHuman`: a generic OIDC IdP, a human, the link) through the test-only `ZitadelClient::send_for_tests`, so it needs a role that can create users and IdPs; `e2e_cleanup` removes leftovers.
