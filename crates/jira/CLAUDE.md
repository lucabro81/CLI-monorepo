# CLAUDE.md — crates/jira

Architecture and design notes for the `jira` crate. Global rules (TDD, error handling, flag conventions, commands) are in the root `CLAUDE.md`.

## Module map

```
src/
  adf.rs          — markdown_to_adf_content(text) -> Vec<Value>: pure Markdown
                    (via `pulldown-cmark`) -> Atlassian Document Format block-node
                    converter, used by both `client::create_issue`'s description
                    and `commands::issue::build_comment_content`'s body. Has no
                    concept of Jira mentions — see "ADF" below.
  commands/
    mod.rs        — pub mod declarations for all command handlers
    auth.rs       — run_login(), run_whoami(), run_logout()
    doctor.rs     — run_doctor(); also called by init as final verification
    init.rs       — run_init(), run_init_user_app(), write_app_config(AppSection),
                    user_app_check(), check_user_app_flag(), prompt_secret()
                    (hidden on a terminal, #196), non_empty() (an empty answer is
                    CliError::EmptyInput, #218); human onboarding flow
    issue.rs      — run(IssueCommand); dispatches all issue subcommands; also
                    holds comment-add's Markdown/mention-composition logic
                    (see below) and the issue-link helpers (parse_link_flag,
                    resolve_link_type, check_single_link_type,
                    build_issue_link_body, link_description)
    user.rs       — run(UserCommand); dispatches user subcommands (search)
    project.rs    — run(ProjectCommand); dispatches project subcommands (search)
  auth.rs         — thin wrapper over the shared `atlassian_auth` crate, fixing
                    this crate's config dir name and OAuth SCOPES: OAuthConfig,
                    Credentials, login(), login_client_credentials(), renew(),
                    save_credentials(), load_credentials(), path helpers,
                    get_granted_scopes(). The actual OAuth 2.0 (3LO + PKCE /
                    client_credentials) implementation and cloud_id resolution
                    live in `atlassian_auth` (PKCE and the callback listener in
                    turn come from `oauth_user_login`)
                    (workspace-local, shared with `confluence` — see root
                    CLAUDE.md's "Shared library: crates/atlassian-auth")
  client.rs       — JiraClient (blocking reqwest); get_json/post_json helpers over send(),
                    which sends through oauth_user_login::BearerToken (with_renewer: a 401 renews
                    once and repeats the request, issue #240; ClientError::Renewal);
                    all Jira API methods: get_issue, get_myself, get_my_permissions,
                    add_comment (takes pre-built ADF content nodes), delete_comment,
                    get_transitions, list_transitions_json, apply_transition,
                    create_issue, delete_issue, assign_issue, search_issues,
                    search_users, get_user, search_projects, list_issue_link_types,
                    create_issue_link (link id from the Location header,
                    link_id_from_location), delete_issue_link
  cli.rs          — clap structs: Cli (--select, --select-all, --user <USER_ID> global), Command, AuthCommand,
                    IssueCommand, CommentCommand, LinkCommand, UserCommand, ProjectCommand. No logic.
  context.rs      — config_dir(), load_app_config(), load_oauth_config(identity),
                    authenticated_client(identity) (client with rejected_token_renewer,
                    issue #240), login_command(identity),
                    login_error_to_cli(e, identity), oauth_section(),
                    app_config_error(), print_json(value, select), client_error_to_cli(e) (shared
                    ClientError -> CliError mapping used by every command handler
                    that calls JiraClient). Shared by all command handlers.
  endpoints.rs    — URL/path constants for Jira REST API v3, used by client.rs;
                    every caller value in a path through url_path_segment::encode (builders return Result, ClientError::InvalidPathSegment → CliError::InvalidPathSegment, #286). Atlassian OAuth endpoint constants live in
                    `atlassian_auth::endpoints` instead (shared with confluence).
  error.rs        — CliError (top-level, thiserror-derived). Includes IoError
                    for stdin prompts in init, and a transparent Select variant
                    wrapping cli_fields::RenderError.
  tests/          — all *_tests.rs files, mirroring the src/ layout (see "Test file
                    convention" below). tests/e2e_tests.rs holds the ignored e2e tests.
                    tests/test_support.rs = a local HTTP server for client_tests.rs (the
                    retry after a 401, issue #240) and doctor's revoked-token tests;
                    client.rs has a test-only with_base_url() seam for it.
  main.rs         — pure dispatch: resolve --select/--select-all into a
                    cli_fields::Select and --user <USER_ID> into an Identity once, match
                    Command, call commands::*.
```

`--select` dot-notation projection itself (`filter_fields`, `describe_top_level_shape`, the `Select` enum, `render_json`) lives in the shared `crates/cli-fields` workspace crate, not in this crate — see root `CLAUDE.md`'s "Shared library: crates/cli-fields".

## Running tests

```sh
# Unit tests (no credentials needed)
cargo test -p jira

# E2e tests (requires login + a writable Jira project) — sequential, see README
JIRA_E2E_PROJECT=MER cargo test -p jira -- --ignored --test-threads=1

# Recovery: delete all [jira-cli-e2e] orphaned issues
JIRA_E2E_PROJECT=MER cargo test -p jira e2e_cleanup -- --ignored
```

`JIRA_E2E_PROJECT` can also be set once in a workspace-root `.env` (see
`.env.example`) instead of exporting it inline every run — `setup()` in
`src/tests/e2e_tests.rs` loads it via `dotenvy::dotenv()`, and an
already-exported value still takes precedence.

## Test file convention

See root `CLAUDE.md` for the general `src/tests/` convention and the
cli_tests/commands split. `adf.rs` has a dedicated `tests/adf_tests.rs`
covering every Markdown -> ADF mapping case (paragraphs, hardBreak, headings
1-6, bullet/ordered lists, inline code, fenced code blocks with/without a
language, bold, italic, combined marks, links, tables, and empty/whitespace
input) plus #278's validity rules (code mark only with link, blocks nested
in tight list items, headings/tables degraded inside list items) —
pure, no HTTP, `assert_eq!` against `serde_json::json!` literals, no mocking
library (none exists in this repo; see "ADF" below for why). `issue.rs` has a
dedicated `tests/commands/issue_tests.rs` covering `apply_stale_filter` (the
`--stale-days` JQL builder), `parse_body_segments` (the
`{{mention:ACCOUNT_ID}}` placeholder parser), `expand_mentions_in_content`
(recursive mention-placeholder expansion over an ADF block-node tree, tested
with a canned resolver closure instead of a real `client::get_user` call —
see "ADF" below), and `validate_assign_target` (the "exactly one of
--assignee/--unassign" runtime check for `issue assign` — `clap`'s
`conflicts_with` only rules out passing both, not passing neither), and the
issue-link helpers (`parse_link_flag`, `resolve_link_type`,
`check_single_link_type`, `validate_link_id`, `build_issue_link_body`,
`link_description`) — the
non-HTTP logic in the module, besides `issue transition`'s case-insensitive
status matching, which stays covered end-to-end via `cli_tests.rs` instead.
`tests/client_tests.rs` covers the link client methods against the local
HTTP server (the id read from `Location`, `update.issuelinks` in the create
body) and `link_id_from_location`. `tests/commands/doctor_tests.rs` checks
`PERMISSION_KEYS` holds `LINK_ISSUES`.
`user.rs` and `project.rs` have no dedicated unit-test file: each has one
command that's a thin passthrough, covered entirely by `cli_tests.rs`.

## OAuth / auth design

**Implementation lives in `atlassian-auth`** (workspace-local crate, `crates/atlassian-auth`), not in this crate — `auth.rs` here is a thin wrapper fixing the `jira-cli` config dir name and this crate's `SCOPES` constant. `confluence` uses the exact same underlying flows (same `auth.atlassian.com`/`api.atlassian.com` endpoints, same `cloud_id` resolution), just with its own scopes — extracted because this crate's OAuth logic was about to be duplicated a third time, byte-for-byte, when `confluence` was added. See `atlassian-auth`'s own module docs for what it deliberately does *not* cover (`bitbucket`'s native OAuth consumer, `atlassian-admin`'s static API key — both genuinely different auth models, not more instances of this duplication).

**The Service Account and any number of people, stored side by side (issues #164, #175)** — see root `CLAUDE.md`'s "Service and per-person identities". The global `--user <USER_ID>` flag (resolved once in `main.rs` into an `Identity`) selects, per call, whether a command acts as the Service Account (default) or as that person. The Service Account uses `app.json`'s `service` section, every person the `user` section (one 3LO app for everybody); each identity has its own credentials file (`credentials-service.json` / `users/<id>/credentials.json`), and `context::authenticated_client(identity)` loads, renews (under a per-file lock) and uses only that one. `LoginMode` carries the person's id and `LoginMode::identity()` decides which file a login writes, so a login never touches another identity; `auth logout` removes one. `--remote`/`--code` without `--user` are rejected by `LoginMode::from_flags` (`CliError::RemoteLoginNeedsUser`), not by clap, because clap's `requires` cannot see a global `--user` written before the subcommand. Exit code (issue #194): `CliError::exit_code()` returns 3 for `NotAuthenticatedService`, `NotAuthenticatedUser` and `UserLoginExpired` (a person's refresh token refused, `LoginError::TokenRejected`), 1 for everything else; `context::login_error_to_cli` keeps a refused service renewal, a transient `TokenExchange` and an unreadable (not missing) credentials file (`IoError`) out of code 3 — see root `CLAUDE.md`. `init --user-app` (issue #195) writes only the `user` section through `write_app_config(dir, AppSection::User, ..)`, logs nobody in and prints `commands::init::user_app_check` as `{"app_config": ...}`; `check_user_app_flag` refuses `--user <id>` (`CliError::UserAppWithUser`).

Two grant types, one per identity:

- **`client_credentials`** (default, `auth login`, `app.json`'s `service` section) — `login_client_credentials()` POSTs `grant_type=client_credentials` + `audience=api.atlassian.com`, no browser. Returns `Credentials` with `refresh_token: None`. Expected mode for agent-driven usage; resulting account has `accountType: "app"`.
- **3LO + PKCE** (`auth login --user <id>`, also used by `init --user <id>`; `app.json`'s `user` section) — `login()` builds the authorization URL, binds `127.0.0.1:8080`, opens the browser, waits for the callback (stray requests get a 404; listener from `crates/oauth-user-login`), exchanges the code for tokens, resolves `cloud_id` via the accessible-resources endpoint. Returns `Credentials` with `refresh_token: Some(...)`.
- **3LO + PKCE in two steps** (`auth login --user <id> --remote`, issue #146) — for a person not at this machine. Step 1 (`atlassian_auth::start_remote_login`) saves an `oauth_user_login::PendingLogin` to that person's `users/<id>/pending-login.json` (0600, 10 minutes) and prints `{authorize_url, state, expires_at}`; step 2 (`--code --state`, `complete_remote_login`) takes it (state single-use, consumed before the exchange), exchanges the code with the stored verifier and redirect URI, resolves `cloud_id`, saves `users/<id>/credentials.json` and prints `auth whoami --user <id>`. The redirect URI must be one of the 3LO app's callback URLs. `doctor` reports it as `pending_login` (outside `all_ok`). Verified live end to end (including a reused and a wrong state).

### App identity sourcing: 3LO app vs. Service Account

The two `app.json` sections come from two different Atlassian consoles: `service` from a Service Account (recommended), `user` from a 3LO app. Which console a `client_credentials` credential comes from is what determines whether it needs a prior human step — not anything in this crate's code, which sends the identical request either way. Verified empirically against a real org: a Service Account's OAuth 2.0 credential works immediately with the existing `login_client_credentials()`/`fetch_primary_resource()` code, unmodified — `jira auth login` + `jira doctor` (all six checks) succeeded on the first try, no code change needed.

| Source | Console | Site access provisioning | Can also do 3LO (`auth login --user <id>`)? |
|---|---|---|---|
| 3LO app | developer.atlassian.com/console/myapps | Each person completes the 3LO consent screen once (`jira init --user <id>` / `auth login --user <id>`); until then `client_credentials` fails with "no accessible resources" | Yes — that's what issues the credential in the first place |
| Service Account | admin.atlassian.com → Directory → Service accounts → Create credentials → OAuth 2.0 | Assigned directly by an org admin at credential-creation time in the console; no consent screen exists or is needed | No — a Service Account's OAuth2 client only supports `client_credentials` |

`jira init` writes the `service` section and runs `client_credentials` (no browser); `jira init --user <id>` writes the `user` section and runs the 3LO browser flow for that person. `jira init --user-app` writes the `user` section and logs nobody in (issue #195). `write_app_config(config_dir, section: AppSection, ...)` rewrites only that section, replaces a missing or legacy flat `app.json`, and refuses to overwrite a file that isn't valid JSON (`AppConfigInvalid`).

Both grants resolve `cloud_id` via the accessible-resources endpoint after obtaining the access token. `fetch_primary_resource` takes the first entry returned — this crate only supports a single Jira site per identity. For the 3LO app path this requires the Atlassian app to be registered as **Resource-level** access type (not Account-level) in the developer console, so the 3LO consent screen limits the grant to one site (see README Setup, "People: 3LO app (`--user <USER_ID>`)"). Supporting multiple sites (Account-level access, site selection) is a separate feature, not a config tweak.

The same accessible-resources entry also carries a `url` field (the site's browsable base URL, e.g. `https://mysite.atlassian.net`), captured as `Credentials::site_url` alongside `cloud_id`. `JiraClient::site_url()` exposes it; `commands::issue::build_browse_url` uses it to add a `browse_url` field to `issue get`/`issue create`'s JSON output. `None` for credentials stored before this field existed — re-run `auth login` to populate it, no lazy fallback.

- **Refresh tokens rotate**: Atlassian invalidates the previous refresh token on every use. The new token pair must be written to the person's `users/<id>/credentials.json` immediately after each refresh, and the refresh runs under a lock on that file (re-read once the lock is held) so two parallel commands never spend the same refresh token.
- **A 401 renews once and repeats the request** (issue #240, root `CLAUDE.md`): `atlassian_auth::renew_rejected` under the same lock; a person whose renewal is refused gets exit 3. `doctor`'s `api` check uses the same client, so a failed renewal fails `credentials` and the later checks use the renewed token.
- **Transparent renewal**: `renew(config, credentials)` dispatches to `refresh()` (if `refresh_token` is `Some`) or re-runs `login_client_credentials()` (if `None`, service account). `refresh()` itself returns `LoginError::Internal` if called with `refresh_token: None`. Both `load_credentials()` and `doctor`'s `check_credentials` go through `renew()` (with a 60s expiry buffer) — never call `refresh()` directly on possibly-expired credentials.
- **Scopes**: `read:jira-work read:jira-user write:jira-work offline_access` are what the 3LO authorization URL requests. `client_credentials` has no `scope` parameter in its own request body — it inherits whatever scopes were granted at credential-creation time: from the 3LO consent screen for a 3LO app, or from the scopes selected in admin.atlassian.com when the OAuth 2.0 credential was created for a Service Account.
- The `client_credentials` grant only requires a prior human consent **when the `service` section holds a 3LO app's credentials**. With Service Account credentials it works immediately — site access was already assigned by an org admin in the console, not via a consent step this crate could observe or trigger.

## Config layout (XDG-style)

All files live under `$XDG_CONFIG_HOME/jira-cli/` (falling back to `~/.config/jira-cli/`):

- `app.json` — `{"service": {"client_id": "...", "client_secret": "..."}, "user": {"client_id": "...", "client_secret": "..."}}`, either section optional (`atlassian_auth::AppConfig`). Static; written by `jira init` (`service`) / `jira init --user <id>` or `jira init --user-app` (`user`) or by hand, mode 0600. Never modified at runtime. `service` holds a Service Account credential (admin.atlassian.com), `user` a 3LO app (developer.atlassian.com) — see "OAuth / auth design" above. The pre-#164 flat shape (`client_id` at top level) is rejected with `CliError::AppConfigLegacy`, which names both `init` commands; there is no automatic migration.
- `credentials-service.json` / `users/<id>/credentials.json` — each identity's OAuth tokens (mode 0600, `<file>.lock` next to them during renewals). Fully managed by the CLI; never edit by hand. Leftover `credentials.json` (pre-#164) and `credentials-user.json` (#164) are not read; `doctor`'s `identities.legacy_credentials_files` reports them.
- `users/<id>/pending-login.json` — only between the two steps of `auth login --user <id> --remote` (state, PKCE verifier, redirect URI, expiry). Removed by step 2.

Kept separate so automatic token writes never clobber the app identity, and so one identity's login never touches another's tokens.

## API design notes

- **Search endpoint**: `GET /rest/api/3/search/jql` (the old `POST /rest/api/3/search` is 410 Gone). Cursor-based pagination via `nextPageToken`.
- **`--select`/`--select-all`** (global flags, see root `CLAUDE.md`): `--select` is mandatory by default; omitting both flags fails with the response's byte size and top-level fields instead of printing. `--select-all` is the explicit stateless opt-out. Exempt commands (always print in full via `select.or_all()` at their `print_json` call site) and why:
  | Command | Exempt? | Why |
  |---|---|---|
  | `doctor` | yes | internally-generated report, fixed/small |
  | `auth whoami` | yes | identity check, fixed/small |
  | `auth logout` | yes | synthesized by us: `{"logged_out": "service"}` / `{"logged_out": "user:<id>"}` |
  | `issue get` | **no** | issues carry arbitrary per-project custom fields — can be large even for one record |
  | `issue search` | **no** | paginated list, same custom-field risk multiplied |
  | `issue create` | yes | `POST /issue` returns only `{id, key, self}`, plus a synthesized `browse_url` when available — still small, fixed shape |
  | `issue delete` | yes | synthesized by us: `{"deleted": true, "key": ...}` |
  | `issue transitions` | yes | bounded workflow-state list, no `expand` requested |
  | `issue transition` | yes | synthesized by us: `{"transitioned": true, ...}` |
  | `issue assign` | yes | synthesized by us: `{"assigned": true, "key": ..., "assignee": ...}` — the underlying `PUT /issue/{key}/assignee` returns 204 No Content |
  | `issue comment add` | yes | single comment object, fixed shape |
  | `issue comment remove` | yes | synthesized by us: `{"deleted": true, "id": ...}` |
  | `issue link add` | yes | synthesized by us: `{"linked": true, "id", "type", "from", "to", "description"}` — `POST /issueLink` returns 201 with no body |
  | `issue link types` | yes | short, site-configured list of link types, like `issue transitions` |
  | `issue link remove` | yes | synthesized by us: `{"deleted": true, "id": ...}` |
  | `user search` | **no** | list endpoint, same unbounded-response risk as `issue search` |
  | `project search` | **no** | list endpoint, same unbounded-response risk as `issue search`/`user search` — unbounded in principle even though this account currently sees only one project |
- **`--fields`** (issue search only): server-side Jira field selection. Defaults to `*navigable`. Reduces payload at the source; orthogonal to `--select`.
- **`--stale-days`** (issue search only): client-side JQL rewriting, not a separate API call — Jira's JQL grammar supports relative-date literals (`-Nd`) directly in a comparison (`updated <= -Nd`), evaluated server-side by Jira's own query engine. `apply_stale_filter` (`commands/issue.rs`) appends `AND updated <= -Nd` to `--jql`, inserting it immediately before an existing `ORDER BY` clause (found case-insensitively) since JQL requires `ORDER BY` to be the final clause — appending unconditionally would produce invalid JQL for any `--jql` that already sorts results.
- **ADF**: `issue create --description` and `issue comment add --body` both accept Markdown, converted to Atlassian Document Format by `adf::markdown_to_adf_content(text) -> Vec<Value>` — a pure, infallible function that walks a `pulldown-cmark` `Event` stream with a small stack-based tree builder (see the module doc comment in `adf.rs` for the full mapping table: paragraphs/hardBreak, headings 1-6, bullet/ordered lists, inline/fenced code, bold, italic, links, GFM tables). The parser runs with `Options::ENABLE_TABLES`. The output must be valid ADF or Jira rejects the whole document with 400 (#278), so the builder enforces ADF's schema: a `code` mark is combined only with `link` (inline code in bold/italic text loses `strong`/`em`); a block starting inside a tight list item first closes the item's implicit paragraph, so nested lists and code blocks stay in their `listItem`; and `fit_list_item_child` degrades what `listItem` doesn't accept — a heading becomes a bold paragraph, a table one paragraph per row (cells separated by ` | `). `pulldown-cmark` is the only Markdown-parsing dependency in the whole workspace, added specifically for this — chosen over a hand-rolled parser to avoid reinventing CommonMark edge cases (nesting, escaping). Empty/whitespace-only input returns an empty `Vec`, not a placeholder block: Jira rejects an empty comment/description body regardless of the exact empty-ish ADF shape sent (`content: []`, a single empty paragraph, and a paragraph with one empty-string text node were all verified live to get the same "Comment body can not be empty!" 400), so no shape here would make it acceptable.

  `client::add_comment(key, content)` takes pre-built **block-level** ADF nodes (`Vec<Value>` — `paragraph`/`heading`/`bulletList`/etc.) and uses them as-is as the comment doc's `content` array; it does not wrap them in an outer paragraph itself (unlike before this Markdown support existed) — that's what lets one comment contain multiple paragraphs, a heading, and a list. `client::create_issue` assigns `adf::markdown_to_adf_content(text)` directly to the description's `content`, no intermediate wrapping either.

  `adf.rs` itself has no concept of Jira mentions — a `{{mention:ACCOUNT_ID}}` placeholder passed through `markdown_to_adf_content` comes out as literal text. `commands::issue::build_comment_content` composes the two concerns: it runs `--body` through `markdown_to_adf_content`, then `expand_mentions_in_content` (a separate recursive pass over the resulting block-node tree) rewrites any `{{mention:ACCOUNT_ID}}` found inside a leaf `text` node into a real ADF `mention` node, splitting that text node into a `text`/`mention`/`text` sequence and preserving its original `marks` on the surviving text pieces. Display-name resolution is injected via a closure (`&mut impl FnMut(&str) -> Result<String, ClientError>`) so the recursive walk itself stays pure and unit-testable without HTTP — tests pass a canned closure, production passes `mention_display_name` (below).
- **Mentions in comments** (`issue comment add --mention <ACCOUNT_ID>` and/or `{{mention:ACCOUNT_ID}}` inside `--body`): both forms build an ADF `mention` node (`{"type": "mention", "attrs": {"id": ..., "text": "@..."}}`) — `--mention` as a leading paragraph prepended to the parsed Markdown content, `{{mention:...}}` in place via `expand_mentions_in_content` above. The `text` attrs value is resolved to the user's real current display name via `client::get_user` (`GET /rest/api/3/user?accountId=...`) before the comment is posted — one extra API call per mention — rather than a generic placeholder, since Jira's fallback `text` is what's shown in contexts where the ADF isn't fully re-rendered (some notification digests). A lookup failure (e.g. unknown account ID) surfaces as the same `ApiError`/`ApiRequestFailed` as any other Jira API call — no special-cased error handling. `jira user search` is the way to discover an account ID for a name/email.
- **Destructive commands**: no interactive prompts (an LLM cannot respond). `issue delete` requires explicit `--confirm`; error message includes the exact command to retry. `commands/issue.rs::run` calls `authenticated_client(identity)` **per match arm** rather than once up front, so the `--confirm` check (free, local) runs before the network round-trip a token refresh may require — otherwise a caller who forgot `--confirm` with expired credentials would see a confusing auth error instead of the actionable `DeleteNotConfirmed` one (spotted and fixed alongside `google-chat`'s `messages delete`, which had the same hoisted-auth structure).
- **Assignee endpoint**: `PUT /rest/api/3/issue/{key}/assignee` takes `{"accountId": "..."}` to assign, or `{"accountId": null}` to unassign — verified live against a real Jira Cloud site rather than trusted from docs, since Atlassian's own docs/community answers are ambiguous between this and the older Jira Server `{"name": null}` form. `issue assign`'s `--assignee`/`--unassign` flags are mutually exclusive (`clap`'s `conflicts_with`); `validate_assign_target` (`commands/issue.rs`) is the runtime check that at least one was passed, since `conflicts_with` alone doesn't enforce that.
- **`issue create --parent`**: sets `fields.parent = {"key": "..."}` in the create request body — the same field Jira uses both for a subtask's parent (any project) and for "child of an Epic" on **team-managed** projects. On **company-managed** projects, Epic linkage instead uses a separate site-specific custom field ("Epic Link"), not `fields.parent` — not supported by this flag; tracked as a `design-note` issue. No dedicated `ClientError`/`CliError` variant for an invalid/inaccessible parent key — it surfaces via the existing generic `ApiError { status, body }` path, same as invalid `--project`/`--type`/`--assignee`/`--priority` already do. Subtask issue type names are project/site-specific (e.g. localized — verified live against `MER`, whose subtask type is named "Sottotask", not "Subtask"/"Sub-task"); discover the correct name per project via `GET /issue/createmeta` rather than assuming a fixed name.
- **Issue links** (`issue link add/types/remove`, `issue create --link`, #279), all verified live: `POST /rest/api/3/issueLink` with `inwardIssue=A, outwardIssue=B` reads **"A <outward> B"** ("A blocks B"; B shows "is blocked by A"), so `build_issue_link_body` puts FROM in `inwardIssue`. It answers 201 with no body; the link id is the last segment of the `Location` header (`link_id_from_location`; `None` → `"id": null`). Jira's type lookup is **case-sensitive** (`relates` → 404), so both commands first `GET /issueLinkType` and match `name` ignoring case (`resolve_link_type`), sending the exact name; an unknown name is `CliError::LinkTypeNotFound`, listing `Name (outward / inward)`. `issue create --link TYPE:KEY` (`parse_link_flag`, split on the last `:`) goes into the create request's `update.issuelinks` (`{add: {type, outwardIssue: KEY}}` → "NEW <outward> KEY"), atomic with the creation; `create` makes the extra type lookup only when `--link` is passed. Jira's create accepts several links **only of one type** (mixed types → 400 "Specify only one link type"), so `check_single_link_type` refuses mixed types before anything is created (`CliError::MixedLinkTypes`, pointing to `issue link add`). `DELETE /issueLink/{id}` → 204, again → 404. `issue link remove` has no `--confirm`, like `issue comment remove`: a link can be added again; `validate_link_id` refuses a non-numeric id before it reaches the DELETE URL (`../issue/KAN-1` would be normalized into `DELETE /issue/KAN-1`). Needs the "Link Issues" project permission (`LINK_ISSUES`).
- **`project search`**: `GET /rest/api/3/project/search?query=` is a literal substring/prefix filter (case-insensitive) against project key and name — not a query language, and distinct from JQL's `project = <value>` clause, which resolves a project's *exact, full* name or key but does not fragment-match (verified live: `project = Mercury` resolves to that project's issues, `project = mercur` returns zero). `client::search_projects` is a separate method from `client::list_projects` (used only internally by `doctor`'s `projects` check) even though both hit the same endpoint — `list_projects` paginates and discards everything but `key`, which is wrong for this command's purpose (surfacing `name` is the whole point); same reasoning as `list_transitions_json`/`get_transitions` being two separate views over one endpoint.

## `doctor` permission checks

Three independent layers, each surfaced as its own report key (see
[oauth-scopes-vs-permissions.md](docs/oauth-scopes-vs-permissions.md) for the
conceptual background):

- **`oauth_scopes`** — OAuth scopes granted to the token, from the
  accessible-resources endpoint (`auth::get_granted_scopes`, delegating to
  `atlassian_auth::get_granted_scopes`). `error` if empty. Correctly reports
  the full grant even when the credential's scopes span multiple Atlassian
  products (e.g. a Service Account shared with `confluence`) — Atlassian's
  accessible-resources endpoint returns one entry per product for the same
  site in that case, and this check unions all of them rather than only the
  first — a bug discovered live against exactly this crate's `doctor` output,
  fixed in the shared crate.
These checks run for the identity selected by `--user <id>` — despite their names, `service_user` and `projects` report that person's permissions under `--user <id>`.

- **`service_user`** — `GET /mypermissions` with no `projectKey`: lists which
  of `PERMISSION_KEYS` are granted *globally*. For project-scoped permission
  keys, Jira evaluates this as "true if true in at least one project" — it can
  be `true` here while `false` for a specific project. `error` if none granted.
- **`projects`** — for every project visible to the account
  (`JiraClient::list_projects`, paginated `/project/search`), reports
  `service_user_permissions` (per-project `GET /mypermissions?projectKey=...`,
  can differ from `service_user`'s global list) and `service_user_roles` (which
  project roles the account belongs to, via `/project/<key>/role` +
  per-role actor lists, matched against the account's `accountId`).
  `status` is based only on `service_user_permissions` (`error` if empty);
  `service_user_roles` is `null` with `service_user_roles_note` explaining why
  if listing roles 401s — that endpoint requires "Administer Projects", which
  the account may not have everywhere. Zero visible projects is itself an
  `error` — an account that can't see any project can't do anything useful.

`PERMISSION_KEYS` includes `USER_PICKER` ("Browse users and groups"), needed by
`jira user search` and comment mentions. Unlike the other keys it's a
global-only permission (not part of any project's permission scheme), so it
reads identically in every project's `projects` entry — included anyway
because `user search` fails silently (empty match list, not an error) without
it, which is otherwise invisible to the caller. `ASSIGN_ISSUES` ("Assign
Issues") is needed by `jira issue assign`, `LINK_ISSUES` ("Link Issues") by
`jira issue link add` and `jira issue create --link`.

## Implemented commands

| Command | Notes |
|---------|-------|
| `init [--user <id>] [--client-id --client-secret]` | Onboarding of one identity (`service` section + `client_credentials`, or `user` section + browser login for that person); only command with narrative output |
| `init --user-app [--client-id --client-secret]` | Writes only the `user` section, logs nobody in, prints `{"app_config": ...}` for it plus the next login commands; refuses `--user` (issue #195) |
| `doctor [--user <id>]` | Cascading JSON health check for the selected identity (app_config, credentials, api, oauth_scopes, service_user, projects); exit non-zero on any failure. Informational `pending_login` and `identities` |
| `auth login [--user <id>]` | Default: `client_credentials` (Service Account, no browser) into `credentials-service.json`. `--user <id>`: interactive 3LO + PKCE into `users/<id>/credentials.json` |
| `auth login --user <id> --remote` / `--code --state` | Two-step 3LO + PKCE for someone elsewhere: step 1 prints the authorize URL (exempt from `--select`), step 2 exchanges the code and prints `auth whoami` |
| `auth whoami [--user <id>]` | GET /myself as the selected identity |
| `auth logout [--user <id>]` | Removes the selected identity's stored login (local only); prints `{"logged_out": ...}` |
| `issue get <KEY>` | Fetch single issue |
| `issue create [--parent <KEY>] [--link <TYPE>:<KEY>]...` | POST with ADF description/body; `--parent` sets `fields.parent` (subtask parent, or epic parent on team-managed projects — not company-managed Epic Link); `--link` adds `update.issuelinks` (one link type per create) |
| `issue delete <KEY> --confirm` | Requires explicit confirmation flag |
| `issue transitions <KEY>` | List available workflow transitions |
| `issue transition <KEY> --to <STATUS>` | Case-insensitive match; lists valid options on mismatch |
| `issue assign <KEY> --assignee <ACCOUNT_ID> \| --unassign` | PUT with `{accountId}` (or `null` to unassign); exactly one of the two flags required |
| `issue search --jql [--stale-days N]` | Paginated JQL search. `--stale-days N` adds `AND updated <= -Nd` to `--jql` (inserted before `ORDER BY` if present) — JQL's own relative-date syntax, no separate staleness API needed |
| `issue comment add <KEY> --body [--mention ACCOUNT_ID]` | POST with ADF body; `--mention` and/or `{{mention:ACCOUNT_ID}}` inside `--body` add ADF mention nodes |
| `issue comment remove <KEY> <ID>` | DELETE |
| `issue link add <FROM> <TO> --type <NAME>` | POST /issueLink: FROM <outward> TO; type matched ignoring case, unknown type lists the site's types; prints the link id |
| `issue link types` | GET /issueLinkType |
| `issue link remove <ID>` | DELETE /issueLink/{id} |
| `user search --query <TEXT>` | GET /user/search; requires "Browse users and groups" (`USER_PICKER`), fails silently (empty list) without it |
| `project search --query <TEXT>` | GET /project/search; literal substring/prefix filter on key+name, no dedicated permission beyond what `doctor`'s `projects` check already exercises |

## Known edge cases

Tracked as GitHub issues labeled `jira` (plus `cli-fields` for the
--fields/--select edge cases, since that logic now lives in the shared
crate): #66-#69 (cli-fields edge cases), #70 (OAuth callback error param),
#71 (empty --summary), #72 (issue types command), #73 (delete-subtasks
400), #74 (assign to non-assignable account, unverified), #75 (OAuthConfig
validation), #76 (doctor permissions map), #77 (comment get command), #78
(JQL shorthand flags), #79 (trim --help descriptions), #80 (429 rate
limiting), #81 (cloud_id resolution), #107 (`--parent` does not support
Epic Link on company-managed projects). See root CLAUDE.md's "Tracking known
issues and design notes" for the label convention; `gh issue list --label
jira` lists current entries.
