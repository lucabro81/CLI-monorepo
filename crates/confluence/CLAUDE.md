# CLAUDE.md — crates/confluence

Architecture and design notes for the `confluence` crate. Global rules (TDD, error handling, flag conventions, commands) are in the root `CLAUDE.md`.

## Module map

```
src/
  commands/
    mod.rs        — pub mod declarations for all command handlers
    auth.rs       — run_login(), run_whoami(), run_logout()
    doctor.rs     — run_doctor(); also called by init as final verification
    init.rs       — run_init(), run_init_user_app(), write_app_config(AppSection),
                    user_app_check(), check_user_app_flag(), prompt_secret()
                    (hidden on a terminal, #196), non_empty() (an empty answer is
                    CliError::EmptyInput, #218); human onboarding flow
    page.rs       — run(PageCommand); dispatches page get/create/update/search/children/ancestors/delete;
                    page_children() + page_ancestors() (issue #256: a 404 on the named page →
                    CliError::PageNotFound; ancestors of type page get their title);
                    page_comments() (issue #258: footer comments read as storage,
                    bodies → body.markdown via storage_to_markdown unless --body-format
                    storage; 403 → CliError::CommentsForbidden, 404 → PageNotFound);
                    search_pages(client, cql, limit, start) + strip_highlight() (page
                    search, issue #255: 400 → CliError::InvalidCql, highlight markers removed
                    from excerpt, title, resultGlobalContainer.title);
                    get_page(client, id, BodyFormat) + markdown_body() (page get's
                    Markdown default, issue #254; link from _links.webui, #275),
                    add_wiki_link() (search's and page get's link), update_page(client, ...) (always
                    reads storage);
                    also holds the --template-id/--body-file body-source
                    resolution logic (see "API design notes" below)
    space.rs      — run(SpaceCommand); dispatches space get/list; get_space(client, key)
                    (issue #257: first result of the key filter, or CliError::SpaceNotFound)
    template.rs   — run(TemplateCommand); dispatches template create/list/update/delete;
                    also holds the --body/--body-file resolution logic for
                    template create/update (resolve_body/resolve_optional_body
                    — narrower than page.rs's parse_body_source, no
                    --template-id equivalent)
  auth.rs         — thin wrapper over the shared `atlassian_auth` crate, fixing
                    this crate's config dir name and OAuth SCOPES: OAuthConfig,
                    Credentials, login(), login_client_credentials(), renew(),
                    save_credentials(), load_credentials(), path helpers,
                    get_granted_scopes(). The actual OAuth 2.0 (3LO + PKCE /
                    client_credentials) implementation and cloud_id resolution
                    live in `atlassian_auth` (PKCE and the callback listener in
                    turn come from `oauth_user_login`)
                    (workspace-local, shared with `jira` — see root CLAUDE.md's
                    "Shared library: crates/atlassian-auth")
  client.rs       — ConfluenceClient (blocking reqwest; site_url() from the credentials,
                    for absolute links only, #261); get_json/post_json/put_json/delete
                    helpers over send(), which sends through oauth_user_login::BearerToken
                    (with_renewer: a 401 renews once and repeats the request, issue #240;
                    ClientError::Renewal); Confluence REST API methods spanning both API
                    generations [get_current_user, get_page, get_page_without_body, create_page,
                    update_page, delete_page, get_template, create_template,
                    update_template, delete_template, list_templates,
                    search, list_page_children, list_page_ancestors, list_footer_comments, get_space_by_key, list_spaces] (get_page takes v2's body-format
                    value: storage or export_view)
  cli.rs          — clap structs: Cli (--select, --select-all, --user <USER_ID> global), Command, AuthCommand,
                    PageCommand, SpaceCommand, TemplateCommand, BodyFormat (page get / page comments --body-format). No logic.
  markdown.rs     — html_to_markdown(&str, site_url) (issue #254): htmd, plus a <pre> handler (walks the
                    markup5ever_rcdom tree for the raw text) for
                    Confluence's code/noformat macros (fenced block, brush language) and
                    <script>/<style> dropped; #261: panel_handler (div with a panel
                    data-macro-name → `> **Type:**` blockquote), image_handler
                    (`[image: alt]`), cell_handler (`|` → `\|` via a two-character
                    placeholder, so htmd's column widths stay right), link_handler
                    (`/wiki/` hrefs prefixed with site_url); storage_to_markdown(&str, site_url) (#258,
                    comment bodies): CDATA unwrapped (escaped) first, ac:parameter
                    skipped, ac:plain-text-body (code/noformat body) → fenced block.
                    Pure, unit-tested in tests/markdown_tests.rs.
  context.rs      — config_dir(), load_app_config(), load_oauth_config(identity),
                    authenticated_client(identity) (client with rejected_token_renewer,
                    issue #240), login_command(identity),
                    login_error_to_cli(e, identity), oauth_section(),
                    app_config_error(), print_json(value, select),
                    add_next_cursor(value) (issue #271),
                    client_error_to_cli(e). Shared by all command handlers.
  endpoints.rs    — URL/path constants for the Confluence Cloud REST API
                    (both v1 and v2), used by client.rs; every caller value in a path through url_path_segment::encode (builders return Result, ClientError::InvalidPathSegment → CliError::InvalidPathSegment, #286). Atlassian
                    OAuth endpoints (used by auth.rs) live in
                    `atlassian_auth::endpoints` instead (shared with jira).
  error.rs        — CliError (top-level, thiserror-derived), including a
                    transparent Select variant wrapping cli_fields::RenderError.
  tests/          — all *_tests.rs files, mirroring the src/ layout (see "Test
                    file convention" below). No e2e_tests.rs yet — see
                    "Known gaps" below.
                    tests/test_support.rs = a local HTTP server for client_tests.rs (the
                    retry after a 401, issue #240) and doctor's revoked-token tests;
                    client.rs has a test-only with_base_url() seam for it.
  main.rs         — pure dispatch: resolve --select/--select-all into a
                    cli_fields::Select and --user <USER_ID> into an Identity once, match
                    Command, call commands::*.
```

`--select` dot-notation projection itself (`filter_fields`, `describe_top_level_shape`, the `Select` enum, `render_json`) lives in the shared `crates/cli-fields` workspace crate, not in this crate — see root `CLAUDE.md`'s "Shared library: crates/cli-fields".

## Test file convention

See root `CLAUDE.md` for the general `src/tests/` convention and the
cli_tests/commands split. `page.rs` has a dedicated
`tests/commands/page_tests.rs` covering `parse_body_source` (resolves
`--body`/`--body-file`/`--template-id` into exactly one content source)
and `validate_update_target` (the "at least one of --title/--body" runtime
check for `page update` — clap's `conflicts_with_all` only rules out passing
more than one body source on `create`, and there's no way to declare "at
least one of two optional flags" for `update` at all), plus the request and
output of `get_page`/`markdown_body` (#254; `link`, #275), `search_pages` (#255) and
`page_children`/`page_ancestors` (#256), `page_comments` (#258) and their `nextCursor`/`link` (#271; `space_tests.rs` for `space list`, `context_tests.rs` for `add_next_cursor`) against the local test server. `template.rs` has its
own `tests/commands/template_tests.rs` covering `resolve_body` (same
`--body`/`--body-file` resolution shape as `page.rs`'s, minus the
`--template-id` branch) and `resolve_optional_body` (the `template update`
variant — `None`/`None` is valid here, unlike `resolve_body`, since it means
"keep the current body" rather than "no content supplied"). `space.rs` has
`tests/commands/space_tests.rs` for `get_space` (the key filter's request,
encoding, an empty result as `SpaceNotFound`); `space list` is a thin
passthrough, covered by `cli_tests.rs`. `auth.rs`
is a thin wrapper over `atlassian_auth`
(see "OAuth / auth design" below) — its own test file only guards this
crate's config-dir name and SCOPES constant, not OAuth logic (covered by
`atlassian_auth`'s own tests). `doctor.rs`'s tests cover its pure helpers and, against a local server,
`api_or_credentials_error` (a revoked token whose renewal fails is reported in
`credentials`, issue #240).

## OAuth / auth design

**Implementation lives in `atlassian-auth`** (workspace-local crate, `crates/atlassian-auth`), not in this crate — `auth.rs` here is a thin wrapper fixing the `confluence-cli` config dir name and this crate's `SCOPES` constant. `jira` uses the exact same underlying flows (same `auth.atlassian.com`/`api.atlassian.com` endpoints, same `cloud_id` resolution), just with its own scopes — see `jira`'s own CLAUDE.md for the two grant types (`client_credentials` default, 3LO+PKCE via `--user <id>`) and the Service Account vs 3LO-app tradeoffs, which apply identically here.

**The Service Account and any number of people, stored side by side (issues #164, #175)** — identical to `jira` (see its CLAUDE.md and root `CLAUDE.md`'s "Service and per-person identities"): the global `--user <USER_ID>` flag selects, per call, the Service Account (default, `app.json`'s `service` section, `credentials-service.json`) or that person (`user` section, one 3LO app for everybody, `users/<id>/credentials.json`). `context::authenticated_client(identity)` loads and renews (under a per-file lock) only that identity; `LoginMode` carries the person's id and `LoginMode::identity()` decides which file a login writes; `auth logout` removes one identity's login; `--remote`/`--code` without `--user` fail in `LoginMode::from_flags` (`CliError::RemoteLoginNeedsUser`), since clap can't see a global `--user` placed before the subcommand. Exit code (issue #194): `CliError::exit_code()` returns 3 for `NotAuthenticatedService`, `NotAuthenticatedUser` and `UserLoginExpired` (a person's refresh token refused, `LoginError::TokenRejected`), 1 for everything else; `context::login_error_to_cli` keeps a refused service renewal, a transient `TokenExchange` and an unreadable (not missing) credentials file (`IoError`) out of code 3 — see root `CLAUDE.md`. `init --user-app` (issue #195) writes only the `user` section through `write_app_config(dir, AppSection::User, ..)`, logs nobody in and prints `commands::init::user_app_check` as `{"app_config": ...}`; `check_user_app_flag` refuses `--user <id>` (`CliError::UserAppWithUser`). A 401 renews the token once and repeats the request (issue #240, as in `jira`): a person whose renewal is refused gets exit 3, and `doctor` reports it in `credentials`.

**`confluence init` sets up one identity** (`commands/init.rs`), same as `jira init`: without `--user` it writes the `service` section and runs `client_credentials` (no browser — a Service Account has no consent step, access is assigned in admin.atlassian.com); with `--user <id>` it writes the `user` section and runs the 3LO browser consent for that person, which is what grants a 3LO app access to a site at all. Both print the scopes to add (`SCOPES`). `confluence init --user-app` writes the `user` section and logs nobody in, printing only `{"app_config": ...}` (issue #195). `write_app_config(config_dir, section: AppSection, ...)` keeps the other section, replaces a missing or legacy flat file, and refuses to overwrite invalid JSON.

**Scopes added in #256**: `read:hierarchical-content:confluence` and `read:content.metadata:confluence` (granular, `page children`/`page ancestors`), plus `read:confluence-content.summary` and `write:confluence-content` (classic), which the `template` commands needed but `SCOPES` didn't list. All four are granted to the Service Account credential (the user's admin console); the endpoints themselves are not verified live. A login made before #256 lacks them and gets a 403 on those commands: the Service Account needs the scopes on its credential in admin.atlassian.com and then `confluence auth login` (no consent); people need them on the 3LO app in the developer console and then a new `confluence auth login --user <id>` (or `--remote`) to consent. `doctor`'s `oauth_scopes` check only lists the granted scopes and does not compare them with `SCOPES`.

**Scope added in #258**: `read:comment:confluence` (granular, `page comments`), granted to the Service Account credential, endpoint not verified live. A login without it gets a 403 on `page comments`, reported as `CliError::CommentsForbidden` with the per-identity steps (same as for #256's scopes above).

**Scopes: five of `SCOPES`' Confluence entries (`read:confluence-user`, `search:confluence`, `read:page:confluence`, `write:page:confluence`, `read:space:confluence`) are confirmed grantable and sufficient for `doctor`'s `api` check** — verified 2026-08-03 against a real Service Account credential (`admin.atlassian.com` → Directory → Service accounts → the credential's OAuth 2.0 scopes → Confluence product): `read:confluence-user`, `search:confluence`, `read:page:confluence`, `write:page:confluence`, `read:space:confluence` all showed up in `doctor`'s `oauth_scopes.granted` and `GET /wiki/rest/api/user/current` (the `api` check) succeeded. **Not yet exercised**: the actual `page get`/`create`/`update`/`search` and `space list` endpoints themselves — only the identity/scopes checks have been run live so far, not the core commands. Confluence Cloud's OAuth scope model mixes two incompatible sets that must not be combined *within a single API call's authorization check* (a classic-scoped token and a granular-scoped token are checked differently), but a single 3LO app/Service Account *can* request scopes from both sets at once — this crate does exactly that, because its commands span both Confluence API generations:

| Command | Endpoint | API version | Scope used |
|---|---|---|---|
| `auth whoami` | `GET /wiki/rest/api/user/current` | v1 | `read:confluence-user` (classic) — **live-verified** |
| `page search` | `GET /wiki/rest/api/search` | v1 | `search:confluence` (classic) — not yet exercised |
| `page get`/`create`/`update` | `/wiki/api/v2/pages...` (`page get`: `?body-format=export_view` by default, `storage` with `--body-format storage`) | v2 | `read:page:confluence`/`write:page:confluence` (granular) — not yet exercised |
| `page children` | `GET /wiki/api/v2/pages/{id}/direct-children` | v2 | `read:hierarchical-content:confluence` (granular) — not yet exercised |
| `page comments` | `GET /wiki/api/v2/pages/{id}/footer-comments?body-format=storage` | v2 | `read:comment:confluence` (granular, in `SCOPES` since #258) — not yet exercised |
| `page ancestors` | `GET /wiki/api/v2/pages/{id}/ancestors`, then `GET /wiki/api/v2/pages/{id}` per page ancestor | v2 | `read:content.metadata:confluence` + `read:page:confluence` (granular) — not yet exercised |
| `template list`, `page create --template-id` (template read) | `GET /wiki/rest/api/template/page`, `GET /wiki/rest/api/template/{id}` | v1 | `read:confluence-content.summary` (classic, in `SCOPES` since #256) — not yet exercised |
| `template create`/`update`/`delete` | `POST`/`PUT /wiki/rest/api/template`, `DELETE /wiki/rest/api/template/{id}` | v1 | `write:confluence-content` (classic, in `SCOPES` since #256) — not yet exercised |
| `space get` | `GET /wiki/api/v2/spaces?keys=<KEY>` | v2 | `read:space:confluence` (granular) — not yet exercised |
| `space list` | `GET /wiki/api/v2/spaces` | v2 | `read:space:confluence` (granular) — not yet exercised |

The v2 endpoints have **no classic-scope equivalent at all** per Atlassian's own docs — a classic-only scope grant cannot authorize them, regardless of how broad. If `doctor`'s `oauth_scopes` check passes but a specific command still 403s, the first thing to check is whether that command's scope (table above) was actually granted — not just "some scopes were granted."

**A Service Account credential shared with `jira`** (same `client_id`/`client_secret` in the `service` section of both `jira-cli/app.json` and `confluence-cli/app.json`, scoped to both products) works correctly — confirmed live. This exposed a real bug in the shared `atlassian-auth` crate, not specific to this setup: Atlassian's accessible-resources endpoint returns **multiple entries with the same site `id`** when a token's scopes span multiple products (one entry per product's scope subset, not their union), and `get_granted_scopes` originally only read the first matching entry. Fixed at the `atlassian-auth` level, so it's not something to work around per-crate.

## Config layout (XDG-style)

All files live under `$XDG_CONFIG_HOME/confluence-cli/` (falling back to `~/.config/confluence-cli/`):

- `app.json` — `{"service": {"client_id": "...", "client_secret": "..."}, "user": {"client_id": "...", "client_secret": "..."}}`, either section optional (`atlassian_auth::AppConfig`). Static; written by `confluence init` (`service`) / `confluence init --user <id>` or `confluence init --user-app` (`user`) or by hand, mode 0600. Never modified at runtime. The pre-#164 flat shape is rejected with `CliError::AppConfigLegacy` naming both `init` commands; no automatic migration.
- `credentials-service.json` / `users/<id>/credentials.json` — each identity's OAuth tokens (mode 0600, `<file>.lock` next to them during renewals). Fully managed by the CLI; never edit by hand. Leftover `credentials.json` (pre-#164) and `credentials-user.json` (#164) are not read; `doctor`'s `identities.legacy_credentials_files` reports them.
- `users/<id>/pending-login.json` — only between the two steps of `auth login --user <id> --remote` (issue #146; state, PKCE verifier, redirect URI, expiry). Removed by step 2. The flow itself lives in `atlassian_auth` (`start_remote_login`/`complete_remote_login`) and is identical to jira's, where it was verified live end to end; not verified live here (no Confluence 3LO app yet). `doctor` reports it as `pending_login` (outside `all_ok`).

Kept separate so automatic token writes never clobber the app identity, and one identity's login never touches the other's tokens — same reasoning as `jira`.

## API design notes

- **Two API generations, one client**: Confluence Cloud exposes v2 (`/wiki/api/v2/...`, the current actively-developed surface, cursor-based pagination) alongside v1 (`/wiki/rest/api/...`, offset-based pagination) under the same site. This crate uses v2 wherever a command has a v2 endpoint (`page get`/`create`/`update`/`children`/`ancestors`/`comments`, `space get`/`list`) and falls back to v1 only where v2 has no equivalent yet (`auth whoami`'s current-user check, `page search`'s CQL search, all of `template`). `endpoints.rs` documents which constant belongs to which version.
- **`page get --body-format <markdown|storage>`** (issue #254), `markdown` by default: v2's page GET omits the body unless a `body-format` is requested. `markdown` requests `export_view` (rendered HTML, macros expanded, no editor chrome), converts it with `markdown::html_to_markdown` and replaces `body.export_view` with `body.markdown = {"representation": "markdown", "value": ...}` (`markdown_body`; a response without `body` is printed unchanged, a `body` without a string `export_view.value` gets an empty `markdown.value`), so `--select body.markdown.value` mirrors `body.storage.value`. `storage` prints the API response unchanged. `export_view` was chosen from the spec over `view` and is **not verified live** (no test site): if it turns out to carry editor chrome, `view` is the alternative. `page update` reads the current page through `update_page`, which always requests `storage` (pinned by a test), otherwise it would write Markdown back. `page create --template-id` reads the template from v1 and is unaffected. Conversion choices: GFM tables (a header row in `tbody` included), code/noformat macros become fenced blocks of raw text (no Markdown escaping, `brush:` as the language, a longer fence when the code contains backticks), status lozenges keep only their text. Issue #261: a panel whose `data-macro-name` is info/note/warning/tip/success/error becomes a blockquote naming the type (`> **Warning:** ...`, every line quoted; the label goes on its own line when the panel starts with a list, fence, heading, quote or table, so that block stays intact; a panel `div` without `data-macro-name` is recognised by its `confluence-information-macro-<information|note|warning|tip>` class; other macro `div`s, including the generic `panel` macro, keep htmd's handling, i.e. text only); an image becomes `[image: <alt>]` (`[image]` without alt), since the attachment URL needs authentication; a `|` in a table cell is `\|`; a link starting `/wiki/` becomes `<site_url>/wiki/...` when the credentials hold `site_url` (`ConfluenceClient::site_url()`), relative otherwise; this is done by a handler on `<a>` (destination in `<...>` when it has spaces or parentheses), not on the output text, so code blocks are never rewritten. **Not verified live**: the panel markup in `export_view` (`data-macro-name` on the panel `div`, the `confluence-information-macro-body` wrapper) and whether its links are relative.
- **`link` on `page get`** (issue #275): both body formats get a top-level `link` = `<site_url>/wiki<_links.webui>` (`add_wiki_link`, shared with `page search`'s `link`), since `_links.webui` is relative to the site's `/wiki`; absent without `site_url` in the credentials or without a string `_links.webui`, no error. `_links` is printed unchanged.
- **`page create --template-id`/`--body`/`--body-file`**: Confluence has no API to create a page "from" a template in one call — that specific gap is confirmed (Atlassian Community threads; an undocumented `contentBlueprintSpec` workaround exists but is deliberately not used here, since undocumented APIs can change without notice). This is narrower than "no template API at all": `POST /wiki/rest/api/template` genuinely exists and creates a content template object (confirmed against developer.atlassian.com — requires space Admin permission or Confluence Administrator for a global template; implemented as `template create`, see below). What's missing is specifically the shortcut from "template" to "populated page" — so `--template-id` fetches an *existing* template's stored body via `GET /wiki/rest/api/template/{id}` (`body.storage.value`) and submits it as the new page's initial content, functionally identical to duplicating the template by hand. `--body`/`--body-file` are the non-template path: raw content, either inline or read from a local file — `--body-file` is deliberately *not* named `--template-file`, since it has no relation to Confluence's Template feature at all, just a convenience for longer content. `--body`/`--body-file`/`--template-id` are mutually exclusive (clap `conflicts_with_all`) and exactly one is required (`parse_body_source`, `commands/page.rs`, runtime-checked and unit-tested since clap can't express "exactly one of three" declaratively for enum-variant fields). `run` calls it before `run_create` authenticates, so a missing or ambiguous body source is reported before any token renewal or network call — same ordering as `jira issue delete`'s `--confirm` check.
- **`template create`**: deliberately a separate command from `page create`, not a side effect of `page create --body-file` — giving one flag two distinct, non-obvious effects (create a page *and* silently register a template) was considered and rejected during design discussion 2026-08-03. `POST /wiki/rest/api/template` requires `name`, `templateType` (always `"page"` here — Confluence also has non-page template types this crate doesn't create), and `body` (same `{representation, value}` shape as page bodies); `space` is optional — omit it for a global template (Confluence Administrator permission), include `--space-key` for a space template (Admin permission on that space). Content resolution (`--body`/`--body-file`, exactly one required) is `resolve_body` in `commands/template.rs` — a narrower version of `page.rs`'s `parse_body_source` with no `--template-id`-equivalent third source, since a template referencing another template isn't a supported concept. The created template's `templateId` composes directly with `page create --template-id`.
- **`template list`**: `GET /wiki/rest/api/template/page` (page-type templates specifically; Confluence also has a separate `/template/blueprint` listing not implemented here), offset pagination (`--start`/`--limit`, default 25), optional `--space-key` to scope to one space instead of listing global templates.
- **`page update`**: Confluence v2 has no partial-patch endpoint — every `PUT /wiki/api/v2/pages/{id}` must submit the full page (title, body, version). This command fetches the current page first (`update_page`, always in storage format) to learn its current title/body/version, then submits a full update with `--title`/`--body` overriding just those fields and `version.number` incremented by exactly one. At least one of `--title`/`--body` is required (`validate_update_target`) — otherwise the "update" would just resubmit unchanged content and bump the version number for no reason.
- **`page search`** (issue #255): `GET /wiki/rest/api/search` with a raw CQL string via `--cql`, offset pagination (`--start`/`--limit`, default 25). No CQL validation/building on the client side — same "pass the query language straight through" approach as `jira issue search --jql`; a 400 is reported as `CliError::InvalidCql`, quoting the query and Confluence's message. Unlike the old `/wiki/rest/api/content/search` (ids and titles only), a page result carries `content`, `excerpt`, `url`, `resultGlobalContainer` and `lastModified`, so an agent can pick a page without opening each one (a CQL not limited to `type=page` can also return spaces, users or attachments, without `content`; passed through as is). The CLI asks for `excerpt=highlight_unescaped` (#261: `highlight` returns HTML-escaped text, `&quot;` and the like) and `search_pages` strips the `@@@hl@@@`/`@@@endhl@@@` markers from each result's string `excerpt`, `title` and `resultGlobalContainer.title` (other values untouched; `content.title` carries none); each result with a string `url` also gets `link` = `<site_url>/wiki<url>` (#261) when the credentials hold `site_url`, so the link doesn't depend on `_links.base`; the response is otherwise printed as Confluence returns it. **Not verified live** (no test site): the exact markers and `highlight_unescaped`'s output, and whether `_links.base` is the site's host (`https://<site>.atlassian.net/wiki`) through OAuth rather than `api.atlassian.com`.
- **`page children <ID>`** (issue #256): v2 `GET /pages/{id}/direct-children` (`/children` is deprecated in v2), cursor pagination like `space list` (`--limit` default 25, `--cursor` from `nextCursor`). Each child has `id`, `title`, `type` (page, folder, whiteboard, database, embed), `status`, `spaceId`, `childPosition`; printed as Confluence returns it, plus `nextCursor` and, on each `page` child with a string `id`, `link` = `<site_url>/wiki/pages/viewpage.action?pageId=<id>` when the credentials hold `site_url` (#271, `add_page_links`; children carry no space key, so the link can't be the `/spaces/<KEY>/pages/<id>` form; other types get none, no error). A space's root page is `space get`'s `homepageId`.
- **`page ancestors <ID>`** (issue #256): v2 `GET /pages/{id}/ancestors?limit=250` (v2's maximum, so the whole path comes in one response; top-down, root first, as the v2 spec documents — printed in the order Confluence returns it, not verified live). The spec returns only `id` and `type` per ancestor, so `page_ancestors` adds the `title` of each `page` ancestor with one `GET /pages/{id}` (no body) per ancestor — as many requests as the page's depth. Other types (folders) keep `id` and `type` only, and so does a page ancestor whose lookup answers 404 (restricted or deleted: the path stays usable); any other failed lookup fails the command. Each `page` ancestor also gets `link`, as in `page children` (#271), title or not. A 404 on the named page (for both commands) is `CliError::PageNotFound`, which also covers "this identity can't see it".
- **`page comments <ID>`** (issue #258): v2 `GET /pages/{id}/footer-comments`, footer comments only (inline comments stay out until needed), cursor pagination like `page children`. v2 offers only `storage` and `atlas_doc_format` as `body-format` here (no `export_view`), so the CLI always asks for `storage` and, with `--body-format markdown` (the default, `cli::BodyFormat` shared with `page get`), replaces each comment's `body.storage` with `body.markdown = {"representation": "markdown", "value": ...}` converted by `markdown::storage_to_markdown` (a comment without a string `storage.value` gets an empty value). Storage keeps macro text in CDATA, which an HTML parser drops, so CDATA is unwrapped first; `ac:parameter` values are skipped, a code/noformat body becomes a fenced block (its language, an `ac:parameter`, is lost), other `ac:`/`ri:` tags keep their text only — a user mention (`ri:user`, no text) disappears. The #261 choices (panels, images, `\|`, absolute links with `site_url`) apply to the HTML part. A 403 is `CliError::CommentsForbidden` (most likely a login without `read:comment:confluence`; the message gives both identities' fix), a 404 `PageNotFound`. A comment without `body` is printed unchanged; a non-string `storage.value` gives an empty Markdown value. **Not verified live**: the storage markup of real comments, and whether Confluence answers a missing scope with 403 (as the issue assumes) or with 401 ("scope does not match"; the client would renew once, then report the generic 401 instead of `CommentsForbidden`).
- **`page delete --purge`**: `DELETE /wiki/api/v2/pages/{id}` defaults to moving the page to Confluence's trash (recoverable) — not a permanent delete, unlike every other `--confirm`-gated delete in this workspace so far (`jira issue delete`, `bitbucket repo delete`). `?purge=true` requests permanent removal, but per Atlassian's own docs this only works on a page that's *already* trashed — a caller wanting a true one-shot permanent delete must call this command twice (plain, then `--purge`). Not yet live-verified what `purge=true` does against a non-trashed page (error vs. silently trashing it) — see "Known gaps". `client.rs`'s `delete_page` and the new `delete` helper expect Confluence's 204 No Content and return `Ok(())`, unlike every other client method here which returns the parsed response body — there is none to parse.
- **Page position/ordering is read-only** — `page get`'s response includes a `position` field (a page's order among siblings, visible today via `--select position` with no extra code needed), but there is no documented Confluence Cloud endpoint to *change* it. Confirmed via the still-open Atlassian feature request [CONFCLOUD-40101](https://jira.atlassian.com/browse/CONFCLOUD-40101) ("Gathering Interest", not implemented) — the UI's drag-and-drop reorder uses something internal/undocumented. No `page move`/reorder command exists in this crate because there's nothing in the public API for it to call; revisit only if Atlassian ships this.
- **`space list`**: `GET /wiki/api/v2/spaces`, cursor pagination — v2's pagination style, distinct from `page search`'s v1 offset style.
- **`nextCursor`** (issue #271): `space list`, `page children` and `page comments` (both body formats) get a top-level `nextCursor` from `context::add_next_cursor`: the `cursor` query parameter of `_links.next`, decoded once (`--cursor` encodes it again), so the agent never parses a URL. Absent on the last page (no `_links.next`) and when `_links.next` has no non-empty `cursor`; `_links` is printed unchanged.
- **`space get <KEY>`** (issue #257): CQL and people name spaces by key, v2 endpoints take the numeric id. v2 reads a single space only by id (`GET /spaces/{id}`); by key it is a filter on the list, `GET /wiki/api/v2/spaces?keys=<KEY>` (the key form-encoded, so it cannot add query parameters). `get_space` prints the first result as an object (`id`, `key`, `name`, `homepageId`, ...); an empty `results` (or none) is `CliError::SpaceNotFound`, pointing at `space list`. Exempt from `--select` (`select.or_all()`): one fixed-shape object.
- **`template update`**: same "no partial-patch" shape as `page update`, but `PUT /wiki/rest/api/template` is *not* ID-scoped in the URL the way `PUT /pages/{id}` is — `templateId` goes in the request body instead (`client.rs`'s `update_template` PUTs to the bare `PATH_TEMPLATE`, not a per-ID path — see `template_path` vs `PATH_TEMPLATE`). Fetches the current template via the existing `get_template` to fill in `name`/`templateType`/`body` (and `space.key`, if the fetched template has one) for whichever of `--name`/`--description`/`--body`(-file) weren't overridden. At least one of those four is required (`TemplateUpdateMissingTarget`) — same reasoning as `page update`. Not yet live-verified whether the `GET /wiki/rest/api/template/{id}` response actually includes a `space` object to read back (`current["space"]["key"]` is read defensively — if absent, `space` is simply omitted from the update body rather than assumed).
- **`template delete`**: `DELETE /wiki/rest/api/template/{id}`, 204 No Content. Unlike `page delete`, Confluence's own docs describe content-template deletion as immediate and permanent — no trash/`--purge` distinction, so this command has only `--confirm`.
- **`--select`/`--select-all`** (global flags, see root `CLAUDE.md`): `--select` is mandatory by default. Exempt commands (always print in full via `select.or_all()`) and why:
  | Command | Exempt? | Why |
  |---|---|---|
  | `doctor` | yes | internally-generated report, fixed/small |
  | `auth login` | yes | prints `auth whoami`'s result, or the remote-login start `{authorize_url, state, expires_at}` |
  | `auth whoami` | yes | identity check, fixed/small |
  | `auth logout` | yes | synthesized by us: `{"logged_out": "service"}` / `{"logged_out": "user:<id>"}` |
  | `page get` | **no** | page bodies are arbitrary-length content, can be large |
  | `page create` | **no** | response echoes back the full created page including body — same size risk as `page get`, unlike jira's `issue create` (which returns only `{id,key,self}`) |
  | `page update` | **no** | same reasoning as `page create` |
  | `page search` | **no** | list endpoint, unbounded |
  | `page children` | **no** | list endpoint, cursor-paginated |
  | `page comments` | **no** | list endpoint, cursor-paginated, bodies of any length |
  | `page ancestors` | **no** | list, as long as the page is deep (up to 250) |
  | `page delete` | yes | synthesized by us: `{"deleted": true, "id": ..., "purged": bool}` — Confluence itself returns 204 No Content |
  | `space get` | yes | one space object, fixed shape (`results[0]` of the key filter) |
  | `space list` | **no** | list endpoint, unbounded |
  | `template create` | **no** | response echoes back the full created template including body — same reasoning as `page create` |
  | `template list` | **no** | list endpoint, unbounded |
  | `template update` | **no** | same reasoning as `page create`/`page update` |
  | `template delete` | yes | synthesized by us: `{"deleted": true, "id": ...}` — Confluence itself returns 204 No Content |

## Known gaps

- **No e2e tests yet.** Login, `doctor`, and `auth whoami` have been verified live (see "OAuth / auth design" above), but `page get`/`create`/`update`/`search`/`children`/`ancestors`/`comments`/`delete`, `space get`/`list`, and `template create`/`list`/`update`/`delete` have only been verified against `--help` output, clap parsing, and unit-testable pure logic — not against a real Confluence site. Add `tests/e2e_tests.rs` (mirroring `jira`'s `IssueGuard`-style pattern: a `PageGuard`/`TemplateGuard` that deletes/removes resources created during tests) the first time these commands are exercised live — see the `add-confluence-command` skill's `ADDENDUM.md` for the live-test target once one is chosen.
- **No `doctor` permission-scheme layer** — unlike `jira`'s `service_user`/`projects` checks (which walk Jira's `mypermissions` API per-project), `confluence doctor` stops at `oauth_scopes`. Confluence's space-permission model is a different API surface; add a check here once a command actually needs to distinguish "token has the right OAuth scope" from "this account has permission in this specific space." This also applies to `template create`/`update`/`delete`'s Admin/Confluence-Administrator permission requirement, distinct from any OAuth scope.
- **`page delete --purge` against a non-trashed page is unverified** — see "API design notes" above.
- **`template update`'s `space` carry-over is unverified** — whether `GET /wiki/rest/api/template/{id}` actually returns a `space` object to read back is not yet confirmed live; see "API design notes" above.

## Planned commands (build incrementally, smallest first)

Candidates for the next concrete need, not committed yet: attachment upload/download, page label management. Follow root `CLAUDE.md`'s incremental-build rule — don't build these speculatively. **Not planned**: page reordering/move — Confluence Cloud has no public API for it (see "API design notes" above), so there's nothing to build against.
