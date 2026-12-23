---
name: new-cli-crate
description: Use when adding a brand-new CLI crate to this monorepo for a service that doesn't have one yet (e.g. "let's add a GitHub CLI"). Scaffolds the crate skeleton, drives the auth-design discussion, proposes a minimal command pool, writes the crate's CLAUDE.md/README/ADDENDUM, then bootstraps init/doctor/auth and the first commands via add-cli-command.
---

# Creating a new CLI crate

This skill takes a service name (e.g. "GitHub", "Slack") from zero to a
working crate with `init`/`doctor`/`auth`/`whoami` and a small set of agreed
core commands, following this repo's conventions. It hands off to
`add-cli-command` for the actual per-command implementation loop — this
skill's job is everything that has to happen *before* that loop can start.

Read the workspace root `CLAUDE.md` first if you haven't already (structure
convention, error handling, flag conventions).

## 0. Issue, approved plan, and branch

Follow root `CLAUDE.md`'s "Feature workflow: issue → approved plan → branch".
The auth design (step 2) and the command pool (step 3) are discussed with the
user **before** scaffolding, because they are the core of the plan:

1. Open the issue with the need and the open questions:
   `gh issue create --title "New crate: <service>" --body "<need, open questions>"`
2. Do the research and discussion of steps 2 and 3 (nothing is written to the
   repo yet).
3. Enter plan mode (`EnterPlanMode`), write the plan (service, auth design,
   command pool) and submit it with `ExitPlanMode`. Stop there until the user
   approves it: a plan in the issue or in chat is not approval.
4. Put the approved plan in the issue, then create the linked branch:

```sh
gh issue edit <issue-number> --body-file <plan-file>
gh issue develop <issue-number> --name "issue<issue-number>" --checkout
```

Then run step 1 (scaffold) and everything after it on this branch. The plan's
last step is always the independent review (step 7: `cold-reviewer` +
`docs-auditor`). If the plan changes materially later, update the issue body
rather than letting it go stale.

## 1. Scaffold

```sh
.claude/skills/new-cli-crate/scripts/new-crate.sh <crate-name> "<short service description>"
```

This creates `crates/<crate-name>/` with `Cargo.toml` (already depending on
the shared `crates/cli-fields` crate for `--select` support — see root
`CLAUDE.md`'s "Shared library: crates/cli-fields"), the directory layout from
root `CLAUDE.md`, and placeholder `TODO` stubs for everything
service-specific. It also adds the crate to the workspace `members` list.
**It does not compile yet** — that's expected until step 5.

If the crate name is ambiguous (e.g. the service has a generic name, or
there's already a similarly-named crate), confirm with the user before
running this.

## 2. Auth design — research and decide before anything else

This is the step that most determines the shape of everything downstream, and
the one place this skill should slow down and discuss with the user rather
than barrel ahead.

1. **Research** how the service's API handles authentication: OAuth grant
   types available, whether `client_credentials` (no human interaction) is
   viable or whether a 3LO/PKCE-style human consent step is unavoidable,
   token lifetime/refresh behavior, scope model, and any multi-tenancy
   concept analogous to jira's `cloud_id` or bitbucket's workspace slug.
2. **Check for reuse first.** If this service authenticates against the
   Atlassian identity platform (`auth.atlassian.com`/`api.atlassian.com` —
   the same platform `jira` and `confluence` use), it should almost
   certainly depend on the existing `crates/atlassian-auth` shared library
   (see root `CLAUDE.md`'s "Shared library: crates/atlassian-auth") rather
   than duplicating auth code again — read `jira`'s or `confluence`'s
   `auth.rs` for the thin-wrapper pattern to follow. If this service's OAuth
   shape instead resembles an existing crate's *without* actually being the
   same platform (e.g. bitbucket's native OAuth consumer, a different
   provider entirely), read that crate's `auth.rs` and `CLAUDE.md` "Auth
   design" section and judge on the merits whether a new shared library is
   warranted — don't force a fit into `atlassian-auth`'s API just because
   the shape is superficially similar (see root `CLAUDE.md`'s "Shared
   library: crates/atlassian-auth" for the reasoning on why bitbucket and
   atlassian-admin were deliberately kept out of that library despite being
   Atlassian-family crates themselves).
3. **Decide and confirm with the user** (AskUserQuestion for anything
   ambiguous): grant type, scopes needed for the baseline commands (step 3),
   config file layout (`app.json` / `credentials-service.json` /
   `users/<id>/credentials.json` under `$XDG_CONFIG_HOME/<crate>-cli/`,
   matching existing crates unless there's a reason to deviate), whether the
   service has both a non-interactive and a human identity (then follow root
   `CLAUDE.md`'s "Service and per-person identities": global `--user <USER_ID>`,
   one credentials file per identity and per person, renewal under
   `oauth_user_login::lock_exclusive`, secrets written with
   `write_secret_file`, `auth logout`), and whether a one-time human bootstrap
   step (`init --user <id>` equivalent) is required.
4. Write this decision down as a draft "Auth design" section for
   `crates/<crate>/CLAUDE.md` (you'll place it properly in step 4) — don't
   leave it only in conversation, the bootstrap step (step 5) implements
   against it.

## 3. Command pool — propose, don't assume

Per root `CLAUDE.md`'s incremental approach: "start with the smallest useful
command set, add new commands only when a concrete need arises." Propose:

- **Baseline (always)**: `init`, `doctor`, `auth login`, `auth whoami` —
  these exist in every crate so far and are the prerequisite for verifying
  anything else end-to-end.
- **Core (2-4 commands)**: the smallest set that makes the CLI useful for a
  realistic LLM-agent task with this service — e.g. for jira this was
  `issue get`/`create`/`search`. Base this on what the service is *for*, not
  an exhaustive API survey.

Present this pool to the user with brief justification for each command and
get their reaction/adjustments before proceeding — this is a second
checkpoint, separate from the auth discussion, because the user may want a
different starting slice than what seems obvious from the API docs.

## 4. Write the docs

With auth design (step 2) and command pool (step 3) agreed:

- `crates/<crate>/CLAUDE.md` — module map (mirror an existing crate's, e.g.
  bitbucket's, adjusted for this service), "Auth design" section from step
  2, "Implemented commands" table (empty/TODO for now — filled in as step
  5/6 land each command), "Planned commands" table from step 3's core list,
  config layout, API design notes (pagination style if known).
- `crates/<crate>/README.md` — skeleton with the same sections as
  jira/bitbucket's READMEs (Table of contents, Setup, How the OAuth flow
  works, Usage, Testing, Error design), Setup and OAuth sections filled in
  from step 2, Usage left as TODO per command.
- `crates/<crate>/.claude/skills/add-<crate>-command/ADDENDUM.md` — following
  the structure of `crates/jira/.claude/skills/add-jira-command/ADDENDUM.md`
  or `crates/bitbucket/.claude/skills/add-bitbucket-command/ADDENDUM.md`:
  permission/scope check location, API docs URL, e2e conventions (or "no e2e
  yet" if deferred), the crate's GitHub issue scope label (add it to root
  `CLAUDE.md`'s scope-label list if new).
- Root `README.md` — add the crate's row to the CLI registry table (per root
  `CLAUDE.md`'s Development approach).

Commit this as its own small commit ("docs: scaffold <crate> crate docs and
ADDENDUM") — it's a coherent unit separate from the code that follows. This
commit has no crate-specific feature, so it's fine without a `(<crate>)`
scope; every commit from step 5 onward (real code) must use `<crate>` as the
conventional-commit scope, per `add-cli-command`'s commit-and-PR step — this
is what lets the release pipeline (root CLAUDE.md "CI/CD" section) attribute
commits to this crate and compute its version bumps.

Unlike release-plz (which this pipeline replaced), the new git-cliff +
cargo-release pipeline does **not** auto-discover workspace crates — the
crate list is a hardcoded matrix in `.github/workflows/release-pr.yml` and
`release-tag.yml`. Wiring a new crate into the release pipeline (do this
once the crate has its first real command, not at scaffold time) requires:
add `<crate>` to both workflows' `matrix.crate` list; add `publish = false`
and a `[package.metadata.release]` `pre-release-hook` to its `Cargo.toml`
(copy the block from `crates/jira/Cargo.toml`, only the crate name differs —
it's parameterized via `$CRATE_NAME`); create an empty `crates/<crate>/CHANGELOG.md`
with the standard Keep-a-Changelog header (copy from any existing crate) so
git-cliff's `--prepend` has something to prepend to.

## 5. Bootstrap — init, doctor, auth

Invoke `add-cli-command` for `auth login` (and `auth whoami`) first, then
`doctor`, then `init` — in that order, since `doctor` calls into auth checks
and `init` calls `doctor` as its final verification (see existing crates'
`commands/init.rs`). This is the step where the placeholder files from step 1
get real content and the crate starts compiling.

Run `cargo build -p <crate>` and `cargo clippy -p <crate> --all-targets`
after this step — the crate must build clean before moving on.

## 6. Core commands

Loop `add-cli-command` over the commands agreed in step 3, one at a time,
same as adding any command to an existing crate.

## 7. Independent review — last step of the plan

Once the crate and its core commands are committed, and before pushing and
opening the PR, run `add-cli-command`'s step 10 on the whole branch: launch
`cold-reviewer` and `docs-auditor` (`.claude/agents/`) in parallel, by their
own subagent types (never as a fork of this session), with only the issue
number from step 0 and the branch name and no summary of the work, fix and re-run per their
"For the caller" sections until both approve. The `docs-auditor` round must
also confirm the new crate is in the root `README.md` table and in root
`CLAUDE.md`'s crate and scope-label lists. Each `add-cli-command` run inside
steps 5-6 already did this per command; this final pass covers the crate as
a whole. The plan written in step 0 must list this step as its last one.

## 8. Final report

Same shape as `add-cli-command`'s step 11 (including every finding from
step 7 and its outcome): what was created (crate, files,
commits), the tracking issue/branch/PR from step 0, the auth design decided
and why, the command pool and rationale, any GitHub issues opened for edge
cases/design notes (e.g. a new shared-library candidate flagged but
deferred), and a "needs human review" section — most importantly **any
human-side setup required**
(creating an OAuth app/consumer, granting scopes/permissions) before
`doctor`/`init` can pass for real.

Do all of the above on the branch created in step 0 and open a PR against
`main` (per `add-cli-command`'s commit-and-PR step) rather than pushing
straight to `main` — include `Closes #<issue-number>` in the PR body and the
PR link in the final report. Before merging, make sure the release-pipeline
wiring from step 4 (matrix entries, `Cargo.toml` `publish = false` +
`pre-release-hook`, initial `CHANGELOG.md`) is included, or the new crate's
`feat`/`fix` commits will silently never trigger a release PR.
