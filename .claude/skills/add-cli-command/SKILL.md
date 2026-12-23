---
name: add-cli-command
description: Use when adding a new command or subcommand to any CLI crate in this monorepo (crates/jira, crates/bitbucket, future crates). Walks through scoping, REST API research, TDD implementation, and a verification loop until the command works end-to-end against a real account/site/workspace, following this repo's conventions. Crate-specific details (API docs URL, pagination style, scope/permission system, e2e setup) live in that crate's ADDENDUM.md, which this skill reads as it goes.
---

# Adding a command to a CLI crate

This skill drives the full lifecycle of adding one command (or subcommand) to
a crate in this monorepo. Follow the steps in order. Don't skip the research
or the verification loop — "compiles and unit tests pass" is not "done" for
these crates.

## 0. Issue, approved plan, and branch

Follow root `CLAUDE.md`'s "Feature workflow: issue → approved plan → branch".
Steps 1-4 below (scope, API research, design) are what feeds the plan, so do
them **before** writing any test or code, in this order:

1. Open the issue with the need and the open questions:
   `gh issue create --title "<crate>: <command>" --body "<need, open questions>"`
2. Do steps 1-3, settling the open questions with the user.
3. Enter plan mode (`EnterPlanMode`), write the plan (step 4's design is its
   core) and submit it with `ExitPlanMode`. Stop there until the user approves
   it: a plan in the issue or in chat is not approval.
4. Put the approved plan in the issue, then create the linked branch:

```sh
gh issue edit <issue-number> --body-file <plan-file>
gh issue develop <issue-number> --name "issue<issue-number>" --checkout
```

Everything from step 5 onward happens on this branch. The plan's last step is
always the independent review (step 10: `cold-reviewer` + `docs-auditor`).

## 1. Identify the crate and load its addendum

Determine the target crate from the current working directory (e.g. cwd
`crates/bitbucket` -> crate `bitbucket`) or from what the user asked. If
ambiguous, ask.

Read, in order:

1. The workspace root `CLAUDE.md` (monorepo-wide rules: TDD, error handling,
   flag conventions, structure convention).
2. `crates/<crate>/CLAUDE.md` (module map, auth design, API design notes,
   implemented commands table).
3. `crates/<crate>/.claude/skills/add-<crate>-command/ADDENDUM.md` — the
   crate-specific facts this skill refers to throughout: API docs URL,
   pagination style, scope/permission system and where it's checked,
   destructive-command precedent, GitHub issue scope label, live-test
   target (project/site/workspace), and whether e2e tests exist.

All three are short. If the addendum is missing or a crate has none yet,
note that and proceed with generic defaults, flagging gaps in the final
report.

## 2. Scope the command — ask, don't assume

Before writing anything, make sure these are nailed down. Use AskUserQuestion
for anything ambiguous — guessing wrong here means rework later. This initial
briefing is the most important step: once the plan is approved, the rest of
this skill runs largely unsupervised, so anything not pinned down here becomes an assumption baked
into the implementation.

Check open GitHub issues for this crate (`gh issue list --label <crate>`, per
root `CLAUDE.md`'s "Tracking known issues and design notes") — a planned edge
case or design note may be directly relevant to the command being added.

- **Command shape**: top-level (`Command` enum) or subcommand of an existing
  group (per the addendum's command-group list)? Exact name — long,
  descriptive, no abbreviations (per root CLAUDE.md).
- **Inputs**: required vs optional flags, all `#[arg(long)]`, no short
  aliases. Follow the addendum's precedent for typed-flags-vs-raw-body.
- **Output**: what JSON shape does it return? Full API response, or a small
  synthesized object (e.g. `{"deleted": true, ...}`)?
- **Destructive?** If it deletes/modifies state irreversibly, it needs an
  explicit `--confirm` flag — no interactive prompts, an LLM can't respond to
  those. The error message should include the exact retry command. See the
  addendum for this crate's existing precedent.
- **Auth/scope impact**: does this need a permission/scope not currently
  granted? Check this crate's `doctor` output against the endpoint's
  documented requirement (see step 3). If a new scope/permission is needed,
  flag this explicitly to the user — see the addendum for what human step
  (re-consent, OAuth consumer edit, etc.) that requires, and whether `doctor`
  itself needs a new check (usually not — see addendum).

## 3. Research the REST API endpoint

Don't guess endpoint paths or payload shapes. For each endpoint involved:

1. Check the official docs (URL in the addendum) for: HTTP method, path,
   required/optional params, request body shape, response shape, and the
   permission/scope required.
2. Check the response's pagination style against the addendum (e.g.
   cursor-based `nextPageToken` vs page-number `?page=N`) — follow the
   existing pattern for this crate, don't introduce a new one without reason.
3. Note any crate-specific encoding requirements (e.g. Atlassian Document
   Format for text fields — see addendum if relevant).
4. Note the exact path string(s)/path-builder function(s) — these go into
   `endpoints.rs`, not inlined in `client.rs`/`auth.rs`.

If the endpoint behavior is uncertain (e.g. exact field names, or whether a
field is required), it's faster to do a quick manual `curl`/`cargo run` probe
against the real test target (see addendum) than to keep re-reading docs. Ask
the user for a project/site/workspace identifier if one isn't already
established in the conversation.

## 4. Design — write it down before coding

This design goes into the plan the user approves in plan mode (step 0). Sketch:

- The `endpoints.rs` constant(s)/path-builder function(s) needed. Every caller
  value in a path goes through `url_path_segment::encode` (and a query value
  built by hand through `encode_query_value`), so the builder returns
  `Result` — see root `CLAUDE.md`'s "Shared library: crates/url-path-segment".
- The `client.rs` method signature (return type: raw `serde_json::Value`
  unless there's a strong reason for a typed struct, per existing pattern;
  reuse existing `get_json`/`post_json`-style helpers, adding a new one only
  if genuinely needed).
- Any new `ClientError`/`CliError`/`LoginError` variants — `thiserror`,
  message = problem + corrective action, no `unwrap`/`expect` outside tests.
- The `cli.rs` struct/variant, with `after_help` examples if the command has
  multiple meaningful flag combinations.
- The `commands/<group>.rs` handler function signature, and any pure helper
  functions (e.g. body builders, identifier splitters) that should be
  unit-tested in isolation from the network call. Check whether a helper
  needed here already exists in a shared location (e.g. `context.rs`) before
  writing a new one.

Once the plan is approved, implement **incrementally, one logical unit at a time** (per root
CLAUDE.md): e.g. endpoints → client method → error variants → cli parsing →
handler → dispatch, each as its own edit with a one-line description of what
it does and why, so the pieces remain individually reviewable even though the
loop runs end-to-end without pausing for approval between them (the plan's
approval covers them).

## 5. TDD — red, then green

Per root CLAUDE.md, tests must exist and fail before implementation:

1. **`cli_tests.rs`**: write parsing tests for the new command/flags first
   (e.g. `parses_<group>_<new>_with_no_optional_flags`,
   `parses_<group>_<new>_with_all_flags`). Run `cargo test -p <crate>` —
   confirm these fail to compile or fail because the variant doesn't exist
   yet.
2. If the command involves new client-side logic beyond a passthrough HTTP
   call (e.g. body construction, response reshaping, identifier splitting) —
   write unit tests for that logic first too.
3. **Review the tests as a senior engineer would**, before implementing
   anything (per root CLAUDE.md): are edge cases covered, are assertions
   meaningful (exact-output where practical, not just "doesn't crash"), do
   they reflect realistic LLM-agent usage? Revise the tests until satisfied —
   only then move on.
4. If a new `<module>_tests.rs` file is created, it needs
   `#![allow(clippy::unwrap_used, clippy::expect_used)]` at the top (test
   files are exempt from the workspace-wide deny on those lints).
5. Implement the minimum code to make these pass: `endpoints.rs` →
   `client.rs` → `error.rs` (if needed) → `cli.rs` → `commands/<group>.rs` →
   `main.rs` dispatch (often already a generic passthrough — check before
   adding a new match arm).
6. `cargo test -p <crate>` — all green. `cargo clippy -p <crate>
   --all-targets` — zero warnings (fix `pedantic` lints too, don't `#[allow]`
   them away unless there's a real reason).

## 6. Manual smoke test

```sh
cargo run -p <crate> -- <command> --help          # accurate, complete help text?
cargo run -p <crate> -- <command> ...             # against the real test target
```

Iterate here against the live API until the output looks right — this is
where wrong endpoint assumptions from step 3 usually surface (e.g. an
unexpected 4xx because of an account/workspace-level constraint, a field name
that differs from the docs).

If the command is destructive or creates persistent state, tell the user what
was created/modified in the real target as part of the final report (step 11)
— don't silently leave test artifacts without mentioning them.

## 7. Extended verification (e2e, if this crate has it)

Check the addendum: some crates have an automated e2e suite, others rely on
step 6's manual live verification only. If this crate has e2e tests, add one
following the addendum's conventions (cleanup helpers, naming prefixes,
self-contained scoping, thread-safety constraints).

If this is the **first** e2e test for the crate, the `src/tests/e2e_tests.rs`
file itself doesn't exist yet and isn't created by the scaffold script
(`new-cli-crate`'s `new-crate.sh` deliberately skips it — see its header
comment). Create it now, mirroring an existing crate's e2e_tests.rs (e.g.
`crates/jira/src/tests/e2e_tests.rs`): a module doc-comment stating
prerequisites (credentials, any required env var) and the run command
(`cargo test -p <crate> -- --ignored`), every test annotated
`#[ignore = "e2e: requires ..."]`, and a `setup()` helper that loads
credentials and builds the authenticated client. Wire it into `main.rs`:

```rust
#[cfg(test)]
#[path = "tests/e2e_tests.rs"]
mod e2e_tests;
```

Not every command needs e2e coverage — see the addendum for this crate's
scope (e.g. read-only-only, or some commands excluded because they create
real visible/destructive state and aren't safe to run unattended).

## 8. Verification loop — run until it actually works

Repeat until everything below is green, fixing root causes (not loosening
assertions or adding `--allow` to silence problems):

```sh
cargo test -p <crate>
cargo clippy -p <crate> --all-targets
```

Plus this crate's e2e command, if applicable (see addendum).

If a test fails because an assumption from step 3 was wrong (wrong endpoint,
wrong permission/scope, wrong response field name), go back to step 3,
correct it, and re-run the full loop — don't patch around it locally.

## 9. Docs and commit

- `crates/<crate>/README.md`: add a `### <crate> <command>` section with
  usage, flags, required scope/permission, and at least one example,
  following the style of existing entries.
- `crates/<crate>/CLAUDE.md`: update the "Status" line, module map
  annotations, and the "Implemented commands"/"Planned commands" tables.
  Update "API design notes" if this introduced a new pattern (new pagination
  style, new HTTP method helper, etc.).
- Open a GitHub issue for any edge case discovered but not handled, labeled
  `<type>,<crate>` (per root `CLAUDE.md`'s "Tracking known issues and design
  notes").
- Commit in small atomic units per root CLAUDE.md (e.g. one commit for
  client+endpoints+cli+handler+unit tests+docs if it's genuinely one logical
  unit, separate commits for unrelated refactors or backlog notes). Each
  commit message ends with `Co-Authored-By: Claude Sonnet 4.6`.
- **Every commit message must use `<crate>` as the conventional-commit scope**
  (`feat(<crate>): ...`, `fix(<crate>): ...`, `docs(<crate>): ...`) — this is
  not just style. `release-pr.yml` (root CLAUDE.md "CI/CD" section) filters
  commits by scope+type (only `feat`/`fix`/`perf`/breaking-change count) and
  by which files they touch (`crates/<crate>/**`) to attribute a commit to
  this crate and compute its version bump independently from other crates.
  An unscoped commit, a wrong scope, or one commit spanning multiple crates
  breaks that — split into separate scoped commits if a change genuinely
  touches more than one crate. Note this only applies to crates already
  wired into the release pipeline's matrix (see `new-cli-crate`'s step 4) —
  a brand-new crate isn't auto-discovered.
- After the commits, run step 10 (independent review) **before** pushing.
- Push the branch and **open a PR against `main`** — don't push commits
  directly to `main`. Include `Closes #<issue-number>` in the PR body (the
  issue opened in step 0) so merging the PR closes it automatically. The
  PR's CI run (`.github/workflows/ci.yml`) is the build/test/clippy gate;
  merging it is what eventually triggers `release-pr.yml` to draft a release
  PR for this crate (see root CLAUDE.md).

## 10. Independent review — last step of every plan

Before pushing and opening the PR, launch the two project subagents in
`.claude/agents/` in parallel, by their own subagent types (never as a fork
of this session), each with **only** the issue number from step 0 and the
branch name — no summary of what you did and no hints, so their review
doesn't share this session's context:

- `cold-reviewer` — adversarial review of the branch against the issue:
  spec match, dead code, edge-case test coverage, correctness bugs, root
  `CLAUDE.md` rules (it runs `cargo test`/`cargo clippy` itself).
- `docs-auditor` — README, crate `CLAUDE.md`, `ADDENDUM.md`, root docs and
  `--help` against the code, in both directions. It assumes neither the docs
  nor the code is complete and judges against the issue, so a finding may
  say the code is the wrong side.

Then follow each agent's "For the caller" section:

- `docs-auditor`: fix every finding on the side it says is wrong (docs
  freely; code under the `cold-reviewer` rules below), commit, re-run it,
  until APPROVE.
- `cold-reviewer`: fix minor and medium findings yourself, commit, re-run it,
  until APPROVE (a finding you reject needs a stated reason). Stop and ask
  the user only for **severe** findings or anything you aren't confident
  deciding alone.

Re-run step 8's loop after each round of fixes. The plan written in step 0
must list this step as its last one.

## 11. Final report

After the plan's approval this skill runs largely unsupervised — possibly invoked
by an agent that is itself a user of this CLI, not a human watching every
step. Compensate for that with a **detailed final report** to the user,
covering:

- What was added (command, flags, endpoint(s), required scope/permission,
  files touched, commits made), and the tracking issue/branch/PR from step 0.
- Every assumption made during step 2 that wasn't explicitly confirmed by the
  user (there shouldn't be many, but name them if they exist).
- Any persistent state created/modified in the live target during step 6
  (e.g. a test repository or issue) that the user may want to clean up.
- **Specific points the user should double-check**, called out clearly —
  e.g. "the scope/permission required couldn't be verified against a real
  4xx because the test account already has broad permissions", "this
  endpoint's pagination behavior was inferred from docs, not observed live
  with more than one page of results". Don't bury these in a wall of text —
  a short bulleted "needs human review" section at the end of the report.
- Final state of the verification loop (test/clippy/e2e/live results) and
  any known-skipped checks with a reason.
- The independent review from step 10: every `cold-reviewer` and
  `docs-auditor` finding with its outcome (fixed, rejected and why, or
  waiting for the user), and how many rounds it took to reach APPROVE.
