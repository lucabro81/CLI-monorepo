# jira

CLI for Jira Cloud, designed to be driven by an LLM agent (output is JSON, errors are actionable). This README documents it for humans setting it up and maintaining it; new commands get documented here as they're added.

## Table of contents

- [Setup](#setup)
- [How the OAuth flow works](#how-the-oauth-flow-works)
- [Usage](#usage)
  - [`jira init`](#jira-init)
  - [`jira doctor`](#jira-doctor)
  - [`jira auth login`](#jira-auth-login)
  - [`jira auth logout`](#jira-auth-logout)
  - [`jira auth whoami`](#jira-auth-whoami)
  - [`jira issue get <KEY>`](#jira-issue-get-key)
  - [`jira issue create`](#jira-issue-create)
  - [`jira issue delete <KEY>`](#jira-issue-delete-key)
  - [`jira issue transitions <KEY>`](#jira-issue-transitions-key)
  - [`jira issue transition <KEY> --to <STATUS>`](#jira-issue-transition-key---to-status)
  - [`jira issue assign <KEY>`](#jira-issue-assign-key)
  - [`jira issue comment add <KEY> --body <TEXT>`](#jira-issue-comment-add-key---body-text)
  - [`jira issue comment remove <KEY> <COMMENT_ID>`](#jira-issue-comment-remove-key-comment_id)
  - [`jira issue link add <FROM> <TO> --type <NAME>`](#jira-issue-link-add-from-to---type-name)
  - [`jira issue link types`](#jira-issue-link-types)
  - [`jira issue link remove <LINK_ID>`](#jira-issue-link-remove-link_id)
  - [`jira issue search --jql <QUERY>`](#jira-issue-search---jql-query)
  - [`jira user search --query <TEXT>`](#jira-user-search---query-text)
  - [`jira project search --query <TEXT>`](#jira-project-search---query-text)
  - [`--select <PATHS>` (global flag)](#--select-paths-global-flag)
- [Testing](#testing)
- [Error design](#error-design)

## Setup

The CLI holds the Service Account and any number of people side by side, and every command picks one per call:

- **Service Account (the default identity)** — what every command acts as without `--user`. Generated in Atlassian's admin console, with site access assigned by an org admin at generation time; no human ever needs to authorize anything — verified end-to-end against a real org: `jira auth login` and `jira doctor` (all six checks) succeed immediately with no browser step.
- **A person (`--user <USER_ID>`)** — what a command acts as when given `--user <USER_ID>`. `<USER_ID>` is your own name for that person, a lowercase slug (`a-z`, `0-9`, `.`, `_`, `-`, `:`, e.g. `jane.doe` or `chat:u123`); an agent working for many people uses its own id for each. Needs a 3LO app registered in the developer console (one app for everybody), plus each person completing a browser consent once. Only needed if commands must act as people in addition to the agent identity.

All of them live in one config folder, `$XDG_CONFIG_HOME/jira-cli/` (typically `~/.config/jira-cli/`):

| File | Written by | Holds |
|---|---|---|
| `app.json` | `jira init` / `jira init --user <USER_ID>` / `jira init --user-app` | `"service"` section (Service Account Client ID/Secret) and `"user"` section (3LO app Client ID/Secret, shared by every person) — either may be missing |
| `credentials-service.json` | `jira auth login` | the Service Account's token |
| `users/<USER_ID>/credentials.json` | `jira auth login --user <USER_ID>` | that person's token and refresh token |
| `users/<USER_ID>/pending-login.json` | `jira auth login --user <USER_ID> --remote` | that person's [remote login](#remote-login-in-two-steps--jira-auth-login---user-user_id---remote) waiting for its code |

Every file is written with mode `0600` (owner only): they hold client secrets and tokens. An empty `<credentials file>.lock` (mode `0600`) appears next to a credentials file after its first renewal: it keeps parallel commands from renewing the same token twice. Leave it in place.

```json
{
  "service": { "client_id": "service-account-client-id", "client_secret": "service-account-client-secret" },
  "user":    { "client_id": "3lo-app-client-id",        "client_secret": "3lo-app-client-secret" }
}
```

Each `init`/`auth login` touches only its own section and file, so setting up or logging in as one identity never logs another out; `jira auth logout [--user <USER_ID>]` removes one. An `app.json` in the old flat format (`client_id` at top level, before issue #164) is rejected with the commands to recreate it; leftover credentials files of earlier layouts (`credentials.json`, `credentials-user.json`) are ignored and reported by `jira doctor` so they can be deleted.

### Service Account (the default identity, no human login ever)

Requires an Atlassian **organization** (admin.atlassian.com) — a different, org-wide console from developer.atlassian.com's per-developer app console used for the human identity.

1. Go to [admin.atlassian.com](https://admin.atlassian.com) → **Directory** → **Service accounts**. (Free tier includes a small number of free service accounts; Atlassian Guard Standard/Enterprise unlocks more. Check your org's current limit in the console if you're unsure.)
2. Create (or select an existing) service account.
3. On the service account, click **Create credentials** → **OAuth 2.0**.
4. Select scopes: the Jira product scopes matching this CLI's needs — `read:jira-work`, `read:jira-user`, `write:jira-work`. (`offline_access` doesn't apply here: `client_credentials` never returns a refresh token, by design — see "Automatic renewal" below.)
5. Copy the generated **Client ID** and **Client Secret** immediately — they are shown once.
6. Save them, log in and verify — no browser involved:

   ```sh
   cargo run -p jira -- init --client-id <ID> --client-secret <SECRET>
   ```

   `init` writes the `"service"` section of `app.json`, runs `jira auth login` and prints a `jira doctor` report.

Site access for this credential was already assigned by whoever set up the service account in steps 1–3, in the admin console itself — there is no separate "grant access" step.

### People: 3LO app (`--user <USER_ID>`)

Only needed for commands run with `--user <USER_ID>`. One app serves every person.

Go to [developer.atlassian.com/console/myapps](https://developer.atlassian.com/console/myapps/) and create a new **OAuth 2.0 integration**:

- **Access type**: select **Resource-level**, not Account-level. This CLI only supports a single Jira site: `fetch_primary_resource` (`atlassian-auth` crate) takes the first entry returned by the accessible-resources endpoint and assumes it's the only one. Resource-level matches this — the consent screen limits the grant (and what `accessible-resources` returns) to the one site the user selects. Account-level would let one consent cover every site in the user's Atlassian account, which this codebase doesn't handle: multiple accessible sites would make `fetch_primary_resource` silently pick an arbitrary one. Supporting Account-level (letting the user or config pick which site to target) is a separate, deliberate change — not a setup detail to work around here.
- **Callback/redirect URI**: `http://localhost:8080/callback` (add more lines for [remote logins](#remote-login-in-two-steps--jira-auth-login---user-user_id---remote))
- **Permissions**: enable Jira API access with scopes `read:jira-work`, `read:jira-user` and `write:jira-work`

From the app's **Settings** page, note down the **Client ID** and **Client Secret**.

> The fourth scope the CLI requests, `offline_access`, doesn't need to be enabled in the console — it's requested at runtime via the authorization URL and is what makes the refresh token possible.

Make sure the Atlassian account you'll log in with has access to at least one Jira Cloud site (e.g. `your-name.atlassian.net`). If it doesn't, authorization fails with "Access denied — this app requires access to a Jira site...". Create a free site at [atlassian.com/software/jira/free](https://www.atlassian.com/software/jira/free) if needed.

This app has **no** access to any Jira site until a human grants it, by completing the consent screen once:

```sh
cargo run -p jira -- init --user jane.doe --client-id <ID> --client-secret <SECRET>
```

(or `cargo run -p jira -- auth login --user jane.doe` if the `"user"` section is already set up, which is how every further person logs in)

This writes the `"user"` section of `app.json`, then opens the Atlassian **consent screen** in your browser, listing the site(s) the app is requesting access to (`read:jira-work read:jira-user write:jira-work offline_access`). **Approving this is the actual "install"/authorization step** — it's what makes the site show up in `https://api.atlassian.com/oauth/token/accessible-resources`. Finally it prints a `jira doctor --user jane.doe` report.

### Day-to-day use

Once logged in, no identity needs a new login: tokens are renewed automatically (see below). An agent picks the identity on every call:

```sh
cargo run -p jira -- issue get PROJ-1 --select key                   # as the Service Account
cargo run -p jira -- issue get PROJ-1 --select key --user jane.doe   # as jane.doe
```

Only when a person's refresh token expires or is revoked does that person need to run `jira auth login --user <USER_ID>` again; every error says which login to run.

## How the OAuth flow works

The CLI supports two OAuth 2.0 grant types, one per identity: `client_credentials` with `app.json`'s `"service"` section, 3LO + PKCE with its `"user"` section.

### Service account login (default): `client_credentials`

`jira auth login` (no flags) requests an access token directly:

1. **Token request** — the CLI POSTs `grant_type=client_credentials`, `client_id`, `client_secret`, and `audience=api.atlassian.com` to `https://auth.atlassian.com/oauth/token`. No browser, no user interaction. Receives an `access_token` and expiry (no `refresh_token`).
2. **Cloud ID resolution** — same as below: `https://api.atlassian.com/oauth/token/accessible-resources` with the new access token.
3. **Persisting credentials** — `access_token`, `expires_at`, and `cloud_id` are written to `credentials-service.json` (`refresh_token` is omitted/`null`).

This is the expected mode for agent-driven usage: fast, no human interaction, and the resulting account has `accountType: "app"` (visible via `jira auth whoami`).

With a Service Account credential in the `"service"` section this works immediately: site access was already assigned by an org admin when the credential was created. (A 3LO app's credentials there would also work with `client_credentials`, but only after a one-time human consent for that app — Atlassian ties a 3LO app's site access to that authorization; without it the call fails with "no accessible resources".)

### Human login: OAuth 2.0 (3LO) + PKCE — `jira auth login --user <USER_ID>` or `jira init --user <USER_ID>`

The standard flow for apps that can't keep a secret fully safe (a CLI binary on a user's machine), combined with a confidential client (since Atlassian 3LO apps do issue a client secret).

1. **Authorization request** — the CLI generates a PKCE `code_verifier` (random string) and its `code_challenge` (SHA-256 + base64url), plus a random `state` value (CSRF protection). It builds the authorization URL with these, the requested scopes (`read:jira-work read:jira-user write:jira-work offline_access`), and `redirect_uri=http://localhost:8080/callback`, then opens it in the browser.
2. **Local callback** — the CLI binds a TCP listener on `127.0.0.1:8080` (before opening the browser, so a busy port fails right away) and waits for the callback. After you approve access in the browser, Atlassian redirects to `http://localhost:8080/callback?code=...&state=...`. Stray requests such as `/favicon.ico` get a 404 and the CLI keeps waiting. The CLI checks `state` matches (aborting on mismatch — a sign of a hijacked flow), reports a denied consent as such, and replies with a short plain-text page.
3. **Token exchange** — the CLI POSTs the authorization `code`, the PKCE `code_verifier`, and the app's `client_id`/`client_secret` to `https://auth.atlassian.com/oauth/token`, receiving an `access_token`, `refresh_token`, and expiry.
4. **Cloud ID resolution** — Jira's OAuth API is accessed through `https://api.atlassian.com/ex/jira/<cloud_id>/...`, not the site's own URL. The CLI calls `https://api.atlassian.com/oauth/token/accessible-resources` with the new access token to discover the `cloud_id` of the authorized site.
5. **Persisting credentials** — `access_token`, `refresh_token`, `expires_at` (unix timestamp), and `cloud_id` are written to `users/<USER_ID>/credentials.json`.

### Remote login, in two steps — `jira auth login --user <USER_ID> --remote`

The same 3LO grant for a person who is not at the CLI's machine (the CLI runs on a server, the person is in a chat or a web page). Nothing opens a browser or listens on a port; whoever runs the CLI carries the link to the person and the code back. Uses the `"user"` section (a 3LO app): a Service Account credential can't do a user login at all.

1. `jira auth login --user <USER_ID> --remote --redirect-uri <url>` stores a pending login for that person (`state`, PKCE verifier, redirect URI; `users/<USER_ID>/pending-login.json`, mode `0600`) and prints `{"authorize_url", "state", "expires_at"}`. `<url>` must be one of the 3LO app's callback URLs (the console's Callback URL field takes one per line).
2. The person opens `authorize_url`, picks the site and accepts; Atlassian redirects them to `<url>?code=...&state=...`.
3. `jira auth login --user <USER_ID> --code <code> --state <state>` checks the state and the expiry, exchanges the code with the stored verifier and redirect URI, resolves the `cloud_id`, saves `users/<USER_ID>/credentials.json`, and prints what `auth whoami --user <USER_ID>` prints.

`--remote`, `--code` and `--state` always need `--user <USER_ID>` (before or after `auth login`); without it the CLI answers with the corrected commands. A pending login is valid for 10 minutes and its state is single-use (consumed even if Atlassian then refuses the code). Each person has their own pending login, so several people can be mid-login at once; a new step 1 for the same person replaces theirs. `jira doctor --user <USER_ID>` shows it under `pending_login`. For other people to log in, the 3LO app must have sharing enabled (developer console → Distribution).

### Automatic renewal

Before each API call, the CLI checks whether the selected identity's access token is expired (or about to expire within 60s). How it renews depends on whether those credentials have a `refresh_token`:

- **A person's credentials** (`users/<USER_ID>/credentials.json`, `refresh_token` present) — exchanges it for a new token pair via the `refresh_token` grant and **overwrites** the file with the new values. **Atlassian refresh tokens rotate on every use**: each refresh invalidates the previous refresh token and issues a new one. The renewal runs under a lock on the file and re-reads it first, so parallel commands for the same person renew once and share the result. The CLI always persists the freshest pair — if you copy the file to another machine and both machines try to refresh independently, one will end up with a stale, invalidated token.
- **Service account credentials** (`credentials-service.json`, `refresh_token` absent) — re-runs the `client_credentials` token request to get a fresh access token.

**A token revoked before it expires** (e.g. the person ended their session or revoked the app's access; issue #240) only shows up as a `401` from the API. The CLI then renews that identity's token once, under the same lock, and repeats the request (safe: a `401` means the request was not processed). If that renewal is refused, a person's command exits `3` (see [Exit codes](#exit-codes)); a `401` that persists with the fresh token is reported as is.

## Usage

Every command accepts the global `--user <USER_ID>` flag: without it the command acts as the Service Account, with it as that person (see [Setup](#setup)). Examples below omit it unless it changes what the command does.

### `jira init`

Onboarding for one identity. Prints setup instructions, prompts for Client ID and Client Secret — the secret hidden (no echo) on a terminal, a plain line when stdin is piped; an empty answer writes nothing — (or accepts `--client-id`/`--client-secret` flags for non-interactive use), writes that identity's section of `app.json` (leaving the other section alone), logs in, and prints a `jira doctor` JSON report for that identity as final confirmation.

- `jira init` — the Service Account: writes `"service"`, runs the non-interactive `client_credentials` login.
- `jira init --user <USER_ID>` — the 3LO app every person uses: writes `"user"`, runs the browser consent flow for that person.
- `jira init --user-app` — the same 3LO app, logging nobody in (e.g. in a container nobody sits at): writes `"user"` and prints only `{"app_config": ...}` for that section, after the same setup instructions, then a "Nobody is logged in yet" hint with the commands that log people in (`jira auth login --user <USER_ID>` in the browser here, or `jira auth login --user <USER_ID> --remote --redirect-uri <URL>` for a person elsewhere). Takes no `--user`; exits 1 if the section can't be read back.

```sh
cargo run -p jira -- init --client-id <ID> --client-secret <SECRET>          # Service Account
cargo run -p jira -- init --user jane.doe --client-id <ID> --client-secret <SECRET>   # 3LO app, jane.doe logs in
cargo run -p jira -- init --user-app --client-id <ID> --client-secret <SECRET>   # 3LO app only, nobody logged in
```

### `jira doctor`

Runs its checks for the selected identity (the Service Account, or the person with `--user <USER_ID>`) and prints a structured JSON report: `app_config` (app.json exists and has the identity's section), `credentials` (that identity's tokens exist and are not expired), `api` (live call to Jira succeeds), `oauth_scopes`, `service_user` (global permissions of the account), `projects` (per-project permissions and roles). A token the `api` call gets a `401` for is renewed and the call repeated, as every command does; if that renewal fails, `credentials` reports the error (with the login command) and the later checks are `skipped`. Exits non-zero if any check fails. Two informational keys never affect the exit code: `pending_login` (the selected person's remote login waiting for its code) and `identities` (which identity was checked, whether the Service Account is logged in, the ids of the people logged in under `users`, and credentials files of earlier layouts under `legacy_credentials_files`).

```sh
cargo run -p jira -- doctor
cargo run -p jira -- doctor --user jane.doe
cargo run -p jira -- doctor --select app_config.status,credentials.status,api.status,identities
```

The `service_user` check reports which of `BROWSE_PROJECTS`, `CREATE_ISSUES`, `EDIT_ISSUES`, `DELETE_ISSUES`, `ADD_COMMENTS`, `TRANSITION_ISSUES`, `USER_PICKER`, `ASSIGN_ISSUES` and `LINK_ISSUES` the account holds. These are **global** permission checks (no project context), so a permission can show `false` here while still being usable on specific projects — the `projects` check lists them per project.

### `jira auth login`

Logs in one identity and stores its credentials, leaving every other identity's untouched. By default runs the non-interactive `client_credentials` flow for the Service Account (`credentials-service.json`) — no browser, no human interaction. Pass `--user <USER_ID>` for the interactive OAuth 2.0 (3LO) + PKCE flow for that person's Atlassian account (`users/<USER_ID>/credentials.json`), or `--user <USER_ID> --remote` for the [two-step remote login](#remote-login-in-two-steps--jira-auth-login---user-user_id---remote) (step 1 prints `{authorize_url, state, expires_at}`, step 2 prints the `auth whoami --user <USER_ID>` output).

```sh
cargo run -p jira -- auth login              # Service Account (client_credentials)
cargo run -p jira -- auth login --user jane.doe       # a person (OAuth 2.0 3LO + PKCE)
cargo run -p jira -- auth login --user jane.doe --remote --redirect-uri https://app.example.com/oauth/callback   # step 1
cargo run -p jira -- auth login --user jane.doe --code <CODE> --state <STATE>                                   # step 2
```

Run each once per identity per machine, or again if that identity's credentials file is lost or revoked.

### `jira auth logout`

Removes the stored login of the Service Account, or of the person with `--user <USER_ID>` (their whole `users/<USER_ID>/` folder, including a pending remote login), and prints `{"logged_out": "service"}` or `{"logged_out": "user:<USER_ID>"}`. Other identities and `app.json` are untouched. Local only: tokens are not revoked at Atlassian. Fails, naming the login command, if that identity had no stored login.

```sh
cargo run -p jira -- auth logout --user jane.doe
```

### `jira auth whoami`

Prints the account the CLI acts as, as JSON: the Service Account, or the person with `--user <USER_ID>`. Useful to verify that authentication is working. That account is also what JQL's `currentUser()` resolves to — so to filter issues by a person, look up their `accountId` with [`jira user search`](#jira-user-search---query-text) and use it explicitly (e.g. `--jql "assignee=5b10ac8d82e05b22cc7d4ef5"`).

```sh
cargo run -p jira -- auth whoami
cargo run -p jira -- auth whoami --user jane.doe
```

### `jira issue get <KEY>`

Fetches a single issue by its key (e.g. `KAN-4`) and prints it as pretty-printed JSON to stdout. `--select` is required: issues carry arbitrary per-project custom fields, so even one issue can be large (see [`--select`](#--select-paths-global-flag)).

```sh
cargo run -p jira -- issue get KAN-4 --select key,fields.summary,fields.status.name
cargo run -p jira -- issue get KAN-4 --select fields.summary,fields.status.name,fields.assignee.displayName,browse_url
```

On error (issue not found, not authenticated, etc.), prints a message to stderr and exits non-zero. If not authenticated, the hint points you to `jira auth login` (or `jira auth login --user <USER_ID>`, with the person's id, when run with `--user`).

### `jira issue create`

Creates a new issue. Required: `--project`, `--type`, `--summary`. Optional: `--description`, `--assignee`, `--priority`, `--parent`, `--link`.

`--link <TYPE>:<KEY>` links the new issue to an existing one in the same request: the new issue reads with the type's outward wording (`--link Blocks:KAN-1` = the new issue blocks KAN-1). It is repeatable, but with **one link type only**: Jira refuses mixed types on create, so `--link Relates:KAN-1 --link Blocks:KAN-2` fails before anything is created — add the other links afterwards with [`issue link add`](#jira-issue-link-add-from-to---type-name). Type names are matched ignoring case; see [`issue link types`](#jira-issue-link-types). Needs the "Link Issues" project permission (`LINK_ISSUES`).

`--description` accepts Markdown, converted to Jira's document format: headings (`#`…`######`), bullet/numbered lists, inline `` `code` `` and fenced ` ```code blocks``` `, `**bold**`, `_italic_`/`*italic*`, `[links](url)`, tables (`| a | b |` with a `|---|---|` header separator; the first row becomes the header), and line breaks (a blank line starts a new paragraph, a single line break becomes a hard break within one). The output is always valid Jira document format, so a few constructs are simplified: inline code inside bold or italic text keeps no bold/italic, a heading inside a list item becomes a bold paragraph, a table inside a list item becomes one `a | b` paragraph per row, and table column alignment is ignored.

```sh
cargo run -p jira -- issue create --project KAN --type Task --summary "Fix login bug"
cargo run -p jira -- issue create --project KAN --type Bug --summary "Crash on startup" \
  --description "Reproducible on macOS 14" --priority High
cargo run -p jira -- issue create --project KAN --type Task --summary "Add caching" \
  --description "## Plan

- profile the endpoint
- add a cache layer

See \`get_data()\`."
cargo run -p jira -- issue create --project KAN --type Task --summary "Follow-up: retry logic" \
  --link Relates:KAN-4 --link Relates:KAN-7
```

Prints the Jira response (`id`, `key`, `self`) on success.

### `jira issue delete <KEY>`

Permanently deletes an issue. Requires `--confirm` as an explicit acknowledgement — omitting it prints an error with the exact command to run. If the issue has subtasks, also pass `--delete-subtasks` (Jira returns 400 otherwise).

```sh
cargo run -p jira -- issue delete KAN-5 --confirm
cargo run -p jira -- issue delete KAN-5 --confirm --delete-subtasks
```

Prints `{"deleted": true, "key": "KAN-5"}` on success.

### `jira issue transitions <KEY>`

Lists the workflow transitions available for an issue in its current state, as raw JSON.

```sh
cargo run -p jira -- issue transitions KAN-4
```

Useful before `issue transition` to discover valid target states. Use `--select transitions.id,transitions.name` to get a compact list.

### `jira issue transition <KEY> --to <STATUS>`

Moves an issue to a different workflow state. The `--to` value is matched case-insensitively against the available transition names. If the name doesn't match, the error lists the valid options.

```sh
cargo run -p jira -- issue transition KAN-4 --to "In Progress"
cargo run -p jira -- issue transition KAN-4 --to done
```

Prints `{"transitioned": true, "key": "KAN-4", "to": "In Progress"}` on success.

### `jira issue assign <KEY>`

Assigns an issue to a user, or unassigns it. Exactly one of `--assignee` or `--unassign` must be passed — passing both is rejected at parse time, passing neither is rejected at runtime with an error listing both retry commands. Requires the "Assign Issues" project permission (`ASSIGN_ISSUES`, checked by `jira doctor`).

```sh
cargo run -p jira -- issue assign KAN-4 --assignee 5b10ac8d82e05b22cc7d4ef5
cargo run -p jira -- issue assign KAN-4 --unassign
```

Use [`jira user search`](#jira-user-search---query-text) to find an account ID. Prints `{"assigned": true, "key": "KAN-4", "assignee": "5b10ac8d82e05b22cc7d4ef5"}` (or `"assignee": null` after `--unassign`) on success.

### `jira issue comment add <KEY> --body <TEXT>`

Adds a comment to an issue. `--body` accepts Markdown, converted to Jira's document format the same way as `issue create --description` (see above). Prints the created comment as JSON.

```sh
cargo run -p jira -- issue comment add KAN-4 --body "Blocked by network issue, retrying tomorrow"
cargo run -p jira -- issue comment add KAN-4 --body "Root cause:

- stale cache
- missing invalidation on \`update()\`"
```

Two ways to tag/mention a user in the comment, which can be combined:

```sh
# --mention tags a user at the start of the comment
cargo run -p jira -- issue comment add KAN-4 --mention 5b10ac8d82e05b22cc7d4ef5 --body "can you take a look?"

# {{mention:ACCOUNT_ID}} inside --body tags a user at that exact position in the text
cargo run -p jira -- issue comment add KAN-4 --body "Thanks {{mention:5b10ac8d82e05b22cc7d4ef5}} for the fix"
```

Use [`jira user search`](#jira-user-search---query-text) to find the account ID to mention. Both forms resolve the user's current display name via a `GET /rest/api/3/user` lookup before building the comment, so a failure to resolve the account ID (e.g. it doesn't exist) surfaces as the same Jira API error as any other request.

### `jira issue comment remove <KEY> <COMMENT_ID>`

Deletes a comment by ID (the `id` field in the comment JSON from `comment add` or `issue get`). Prints `{"deleted": true, "id": "..."}` on success.

```sh
cargo run -p jira -- issue comment remove KAN-4 10033
```

### `jira issue link add <FROM> <TO> --type <NAME>`

Links two existing issues. The link reads **FROM <outward wording> TO**: with `--type Blocks`, FROM "blocks" TO and TO "is blocked by" FROM. Type names are site-specific (list them with `jira issue link types`) and matched ignoring case; an unknown name fails with the list of the site's types and their wording. Needs the "Link Issues" project permission (`LINK_ISSUES`, checked by `jira doctor`).

```sh
cargo run -p jira -- issue link add KAN-1 KAN-2 --type Blocks      # KAN-1 blocks KAN-2
cargo run -p jira -- issue link add KAN-3 KAN-1 --type relates     # KAN-3 relates to KAN-1
```

Prints `{"linked": true, "id": "35660", "type": "Blocks", "from": "KAN-1", "to": "KAN-2", "description": "KAN-1 blocks KAN-2"}`. The `id` is what `issue link remove` takes (`null` in the unlikely case Jira's response carries no `Location` header).

### `jira issue link types`

Lists the site's issue link types as Jira returns them: `{"issueLinkTypes": [{"id", "name", "inward", "outward", "self"}, ...]}`. `name` is what `--type` and `--link` take, `outward` is how FROM reads ("blocks"), `inward` how TO reads ("is blocked by").

```sh
cargo run -p jira -- issue link types
```

### `jira issue link remove <LINK_ID>`

Deletes an issue link by id: the `id` printed by `issue link add`, or an issue's `fields.issuelinks[].id`. The id must be a number; anything else is refused before any request. Prints `{"deleted": true, "id": "..."}`. No `--confirm`: a removed link can be added again.

```sh
cargo run -p jira -- issue get KAN-1 --select fields.issuelinks.id,fields.issuelinks.type.name,fields.issuelinks.outwardIssue.key,fields.issuelinks.inwardIssue.key
cargo run -p jira -- issue link remove 35660
```

### `jira issue search --jql <QUERY>`

Searches issues using JQL (Jira Query Language). The response has `issues`, `isLast`, and `nextPageToken` (when more pages exist). `--select` is required (see [`--select`](#--select-paths-global-flag)); `--fields` does not replace it.

```sh
cargo run -p jira -- issue search --jql "project=KAN AND status=\"In Progress\"" \
  --select issues.key,issues.fields.summary
cargo run -p jira -- issue search --jql "project=KAN" --fields summary,status,priority --max-results 10 \
  --select issues.key,issues.fields.summary,issues.fields.status.name,issues.fields.priority.name,nextPageToken
cargo run -p jira -- issue search --jql "project=KAN AND status!=Done" --stale-days 14 \
  --select issues.key,issues.fields.summary,issues.fields.updated
```

**Flags:**
- `--max-results <N>` — how many issues to return (default 50, max 100)
- `--fields <NAMES>` — comma-separated Jira field names to include per issue (server-side, reduces payload). Use `*all` for every field, `*navigable` for defaults. Example: `summary,status,assignee,priority`
- `--page-token <TOKEN>` — cursor for the next page, taken from `nextPageToken` in a previous response
- `--stale-days <N>` — only include issues not updated in at least N days. Appends `AND updated <= -Nd` to `--jql` server-side (JQL's own relative-date syntax, evaluated by Jira — inserted before `ORDER BY` if your `--jql` already sorts results)

Combine `--fields` (server-side) with `--select` (client-side) for maximum control:

```sh
cargo run -p jira -- issue search --jql "project=KAN" \
  --fields summary,status \
  --select issues.key,issues.fields.summary,issues.fields.status.name,isLast
```

### `jira user search --query <TEXT>`

Searches for Jira users by name or email fragment. Returns a JSON array of matches (up to Jira's own limit of the first 1000 users). `--select` is required.

```sh
cargo run -p jira -- user search --query "Jane Doe" --select accountId,displayName
cargo run -p jira -- user search --query jane.doe@example.com --select accountId,displayName,emailAddress
```

Requires the "Browse users and groups" global permission. Without it, Jira does not return an error — it silently returns an empty match list. Check `jira doctor`'s permissions report (the `USER_PICKER` key) if searches unexpectedly return nothing.

### `jira project search --query <TEXT>`

Searches for Jira projects by name or key fragment — use this to find a project's key when you only know (part of) its name. `--query` is a literal substring/prefix filter (case-insensitive) against both key and name, not a query language; JQL's `project = <value>` clause can also resolve a project's *exact, full* name to its key, but does not do fragment/substring matching (verified live: `project = Mercury` resolves, `project = mercur` returns zero results).

`--select` is required.

```sh
cargo run -p jira -- project search --query Mercury --select values.key,values.name
cargo run -p jira -- project search --query mercur --select values.key,values.name
```

Use the `key` from the result as the `--project` value for `issue create` or in JQL.

### `--select <PATHS>` (global flag)

Client-side field projection: pass a comma-separated list of dot-notation paths and only those paths are printed. The nested shape is kept, and arrays are projected element-wise.

**`--select` is mandatory** on commands whose output can be large: `issue get`, `issue search`, `user search`, `project search`. Without it they print nothing and exit non-zero, reporting the response's byte size and top-level field names so you can retry with an informed `--select`. To print the whole response anyway, pass `--select-all`. It is still refused above 30000 bytes, and the error reports the actual size and top-level fields.

All other commands are **exempt** and always print their full (small, fixed-shape) result: `doctor`, `auth whoami`, `auth logout`, `issue create`, `issue delete`, `issue transitions`, `issue transition`, `issue assign`, `issue comment add`, `issue comment remove`, `issue link add`, `issue link types`, `issue link remove`. `--select` still narrows their output if passed.

Paths are relative to the top level of the response and must match its exact structure: a path that doesn't exist is silently dropped, not an error. For example, `issue get KAN-4 --select summary` prints `{}` with exit 0, because the summary lives under `fields.summary`. Use the top-level field names from the refusal message to build the right path.

```sh
# compact transitions list
cargo run -p jira -- issue transitions KAN-4 --select transitions.id,transitions.name

# just the key fields of an issue
cargo run -p jira -- issue get KAN-4 --select fields.summary,fields.status.name,fields.assignee.displayName

# only your account details
cargo run -p jira -- auth whoami --select accountId,displayName,emailAddress
```

The flag can appear before or after the subcommand. Arrays (like `transitions`) are projected element-wise automatically — no special syntax needed.

## Testing

### Unit tests

No external dependencies. Run with:

```sh
cargo test -p jira
```

### End-to-end tests

E2e tests call the real Jira API. They are all marked `#[ignore]` and never run as part of the normal test suite.

**Prerequisites:**

1. `jira auth login` must have been completed on this machine.
2. A writable Jira project must exist. Set its key via the `JIRA_E2E_PROJECT` environment variable (e.g. `MER`). The project must allow creating and deleting Task issues.

`JIRA_E2E_PROJECT` can be exported inline per run (as below), or set once in a
workspace-root `.env` file (copy `.env.example`, gitignored) — it's loaded
automatically before every e2e test runs. An inline/exported value always
takes precedence over `.env`.

**Running:**

```sh
# Run all e2e tests (sequentially — see note below)
JIRA_E2E_PROJECT=MER cargo test -p jira -- --ignored --test-threads=1

# Run a single test
JIRA_E2E_PROJECT=MER cargo test -p jira e2e_smoke_doctor -- --ignored

# Same, relying on JIRA_E2E_PROJECT from a workspace-root .env instead:
cargo test -p jira e2e_smoke_doctor -- --ignored
```

> **Note:** use `--test-threads=1`. The search tests run JQL queries scoped to the whole project (e.g. for pagination); when other tests create/delete issues concurrently, those queries can return inconsistent results.

**Isolation:** every issue created by the tests has the `[jira-cli-e2e]` prefix in its summary. An `IssueGuard` (RAII) deletes each issue on drop, so cleanup happens even when a test panics. If a test is interrupted before the guard is set up, run the recovery command:

```sh
JIRA_E2E_PROJECT=MER cargo test -p jira e2e_cleanup -- --ignored
```

This searches for all `[jira-cli-e2e]` issues in the project and deletes them.

> **Note:** both `IssueGuard` and `e2e_cleanup` require the authenticated account to have `DELETE_ISSUES` permission on `JIRA_E2E_PROJECT` (check via `jira doctor`). If that permission is missing, deletes fail with a 403 that is silently swallowed by `IssueGuard::drop` and reported (but not retried) by `e2e_cleanup`. In that case, leftover `[jira-cli-e2e]` issues must be deleted manually from the Jira UI.

## Error design

All errors are plain text, no colors or symbols — designed to be read by an LLM. Each message is self-contained: it states what went wrong and what to do next. Example:

```
not logged in as the service account. Run: jira auth login. To act as a person logged in with jira auth login --user <USER_ID>, pass --user <USER_ID> instead
```

Errors are typed with `thiserror` (`CliError` in `error.rs`). Internal module errors (`LoginError`, `ClientError`) are mapped to `CliError` at the top-level `run()` function and never surface directly to the user.

### Exit codes

- `0` — success.
- `3` — the selected identity needs a new login: nothing stored for it, or its credentials file holds the other identity's login (`not logged in ...` / `user <id> is not logged in ...`), or the person's refresh token was refused (`the login of user <id> is no longer valid ...`), including when the API answered `401` to a token revoked before it expired and renewing it failed. Run the login command the message names. A caller (e.g. an agent acting for many people) can rely on this code instead of the message text.
- `2` — invalid arguments (reported by clap).
- `1` — every other failure, including a renewal that failed for a transient reason (network, 429, 5xx: retry), a refused renewal of the Service Account (its grant is its client id/secret in app.json, so a new login would not help), an app refused by the token endpoint (`invalid_client`: fix app.json, a new login through the same app would fail too), a credentials file that exists but can't be read or is corrupted, a `401` that persists with a freshly renewed token, and `doctor` with a failing check.
