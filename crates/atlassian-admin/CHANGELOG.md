# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
## [0.2.2](https://github.com/lucabro81/CLI-monorepo/compare/atlassian-admin-v0.2.1...atlassian-admin-v0.2.2) - 2026-11-30

### Fixed
- *(atlassian-admin)* caller account and org ids stay one URL path segment (#286)

### Other
- url-path-segment shared library, its use in each crate and in add-cli-command (#286)
- Merge pull request #289 from lucabro81/issue286 ([#289](https://github.com/lucabro81/CLI-monorepo/pull/289))
## [0.2.1](https://github.com/lucabro81/CLI-monorepo/compare/atlassian-admin-v0.2.0...atlassian-admin-v0.2.1) - 2026-10-07

### Fixed
- *(atlassian-admin)* write app.json owner-only

### Other
- review fixes for #218 (help texts, oauth-user-login users, error wording)
- Merge pull request #219 from lucabro81/issue218 ([#219](https://github.com/lucabro81/CLI-monorepo/pull/219))
## [0.2.0](https://github.com/lucabro81/CLI-monorepo/compare/atlassian-admin-v0.1.2...atlassian-admin-v0.2.0) - 2026-10-07

### Added
- *(atlassian-admin)* init prompts on a terminal, the API key hidden

### Fixed
- *(atlassian-admin)* an empty prompt answer writes nothing

### Other
- remove resolved entries from BACKLOG.md
- Merge pull request #65 from lucabro81/chore/backlog-cleanup ([#65](https://github.com/lucabro81/CLI-monorepo/pull/65))
- migrate BACKLOG.md to GitHub issues
- Merge pull request #212 from lucabro81/issue196 ([#212](https://github.com/lucabro81/CLI-monorepo/pull/212))
## [0.1.2](https://github.com/lucabro81/CLI-monorepo/compare/atlassian-admin-v0.1.1...atlassian-admin-v0.1.2) - 2026-07-24

### Fixed
- *(cli-fields)* cap --select-all response size to prevent context flooding
## [0.1.1](https://github.com/lucabro81/CLI-monorepo/compare/atlassian-admin-v0.1.0...atlassian-admin-v0.1.1) - 2026-07-22

### Fixed
- *(atlassian-admin)* correct user get's endpoint path/scope, add user list
