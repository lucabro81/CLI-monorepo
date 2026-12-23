//! Centralized URL and path constants for the Bitbucket OAuth and REST API v2.0
//! endpoints used by [`crate::auth`] and [`crate::client`].

// ── Bitbucket OAuth (auth.rs) ──────────────────────────────────────────────

/// Token endpoint for every grant (`client_credentials`, `authorization_code`,
/// `refresh_token`). Authenticated with HTTP Basic auth using the OAuth
/// consumer's `client_id`/`client_secret`.
pub const BITBUCKET_TOKEN_URL: &str = "https://bitbucket.org/site/oauth2/access_token";

/// Authorization endpoint for the `authorization_code` grant (`auth login --user`).
/// An optional `redirect_uri` parameter picks one of the consumer's callback
/// URLs (needed when it has several); without it Bitbucket redirects to the
/// consumer's only callback URL (issue #250).
pub const BITBUCKET_AUTHORIZE_URL: &str = "https://bitbucket.org/site/oauth2/authorize";

/// Local address `auth login --user` listens on for the authorization callback.
pub const CALLBACK_LISTEN_ADDRESS: &str = "127.0.0.1:8080";
/// Path of [`CALLBACK_URL`].
pub const CALLBACK_PATH: &str = "/callback";
/// `redirect_uri` the browser login (`auth login --user`) sends: it must be one
/// of the OAuth consumer's callback URLs.
pub const CALLBACK_URL: &str = "http://localhost:8080/callback";

// ── Bitbucket REST API v2.0 (client.rs) ────────────────────────────────────

/// Base URL for Bitbucket REST API v2.0 calls.
pub const BITBUCKET_API_BASE_URL: &str = "https://api.bitbucket.org/2.0";

/// The authenticated user's account.
pub const PATH_USER: &str = "/user";

// Every caller value goes through `url_path_segment`: a workspace or repo slug
// stays one path segment and a query value stays one value, so `..`, `/`, `?`,
// `&` or `#` can't reach another endpoint or add parameters (#286).
use url_path_segment::{encode, encode_query_value, InvalidSegment};

/// `/repositories/<workspace>/<repo_slug>`, the base of every repository path.
fn repository_base(workspace: &str, repo_slug: &str) -> Result<String, InvalidSegment> {
    Ok(format!("/repositories/{}/{}", encode(workspace)?, encode(repo_slug)?))
}

/// `base?a=1&b=2` (each value already encoded), or `base` without parameters.
fn with_query(base: String, params: &[String]) -> String {
    if params.is_empty() { base } else { format!("{base}?{}", params.join("&")) }
}

/// A single repository, identified by workspace slug and repo slug.
pub fn path_repository(workspace: &str, repo_slug: &str) -> Result<String, InvalidSegment> {
    repository_base(workspace, repo_slug)
}

/// Repositories within a workspace, optionally paginated.
pub fn path_repositories(workspace: &str, page: Option<u32>) -> Result<String, InvalidSegment> {
    let base = format!("/repositories/{}", encode(workspace)?);
    Ok(with_query(base, &page.map(|page| format!("page={page}")).into_iter().collect::<Vec<_>>()))
}

/// A single pull request, identified by its numeric ID.
pub fn path_pull_request(workspace: &str, repo_slug: &str, id: u64) -> Result<String, InvalidSegment> {
    Ok(format!("{}/pullrequests/{id}", repository_base(workspace, repo_slug)?))
}

/// Comments on a single pull request, identified by its numeric ID, optionally paginated.
pub fn path_pull_request_comments(workspace: &str, repo_slug: &str, id: u64, page: Option<u32>) -> Result<String, InvalidSegment> {
    let base = format!("{}/comments", path_pull_request(workspace, repo_slug, id)?);
    Ok(with_query(base, &page.map(|page| format!("page={page}")).into_iter().collect::<Vec<_>>()))
}

/// A single comment on a pull request. `PUT` to update its text.
pub fn path_pull_request_comment(workspace: &str, repo_slug: &str, id: u64, comment_id: u64) -> Result<String, InvalidSegment> {
    Ok(format!("{}/comments/{comment_id}", path_pull_request(workspace, repo_slug, id)?))
}

/// The current user's approval of a pull request. `POST` to approve, `DELETE` to unapprove.
pub fn path_pull_request_approve(workspace: &str, repo_slug: &str, id: u64) -> Result<String, InvalidSegment> {
    Ok(format!("{}/approve", path_pull_request(workspace, repo_slug, id)?))
}

/// Declines a pull request. `POST` only.
pub fn path_pull_request_decline(workspace: &str, repo_slug: &str, id: u64) -> Result<String, InvalidSegment> {
    Ok(format!("{}/decline", path_pull_request(workspace, repo_slug, id)?))
}

/// Merges a pull request. `POST` only.
pub fn path_pull_request_merge(workspace: &str, repo_slug: &str, id: u64) -> Result<String, InvalidSegment> {
    Ok(format!("{}/merge", path_pull_request(workspace, repo_slug, id)?))
}

/// Members of a workspace, optionally paginated.
pub fn path_workspace_members(workspace: &str, page: Option<u32>) -> Result<String, InvalidSegment> {
    let base = format!("/workspaces/{}/members", encode(workspace)?);
    Ok(with_query(base, &page.map(|page| format!("page={page}")).into_iter().collect::<Vec<_>>()))
}

/// Branches within a repository, optionally paginated.
pub fn path_branches(workspace: &str, repo_slug: &str, page: Option<u32>) -> Result<String, InvalidSegment> {
    let base = format!("{}/refs/branches", repository_base(workspace, repo_slug)?);
    Ok(with_query(base, &page.map(|page| format!("page={page}")).into_iter().collect::<Vec<_>>()))
}

/// A single branch by name; `/` in the name is encoded.
pub fn path_branch(workspace: &str, repo_slug: &str, name: &str) -> Result<String, InvalidSegment> {
    Ok(format!("{}/refs/branches/{}", repository_base(workspace, repo_slug)?, encode(name)?))
}

/// A single tag by name; `/` in the name is encoded.
pub fn path_tag(workspace: &str, repo_slug: &str, name: &str) -> Result<String, InvalidSegment> {
    Ok(format!("{}/refs/tags/{}", repository_base(workspace, repo_slug)?, encode(name)?))
}

/// A file or directory at `revision` (raw contents for a file). `path` is
/// relative to the repository root; its `/` separate segments, each encoded on
/// its own, and empty segments (leading, trailing, double `/`) are dropped.
pub fn path_source(workspace: &str, repo_slug: &str, revision: &str, path: &str) -> Result<String, InvalidSegment> {
    let mut url = format!("{}/src/{}", repository_base(workspace, repo_slug)?, encode(revision)?);
    for segment in path.split('/').filter(|segment| !segment.is_empty()) {
        url.push('/');
        url.push_str(&encode(segment)?);
    }
    Ok(url)
}

/// The JSON metadata (`type`, `size`, `attributes`) of a file or directory.
pub fn path_source_meta(workspace: &str, repo_slug: &str, revision: &str, path: &str) -> Result<String, InvalidSegment> {
    // The root directory is only served with a trailing slash.
    let slash = if path.split('/').all(str::is_empty) { "/" } else { "" };
    Ok(format!("{}{slash}?format=meta", path_source(workspace, repo_slug, revision, path)?))
}

/// The entries of a directory. The trailing slash is required for the root
/// directory; Bitbucket's default page holds only 10 entries, so 100 are asked.
/// `page` is the opaque cursor from the previous page's `next` URL.
pub fn path_source_listing(
    workspace: &str,
    repo_slug: &str,
    revision: &str,
    path: &str,
    max_depth: Option<u32>,
    page: Option<&str>,
) -> Result<String, InvalidSegment> {
    let mut params = vec!["pagelen=100".to_string()];
    if let Some(max_depth) = max_depth {
        params.push(format!("max_depth={max_depth}"));
    }
    if let Some(page) = page {
        params.push(format!("page={}", encode_query_value(page)));
    }
    Ok(with_query(format!("{}/", path_source(workspace, repo_slug, revision, path)?), &params))
}

/// The history of `revision` (a hash, branch or tag; `/` is encoded, which
/// Bitbucket accepts here, unlike in `/src`), optionally only the commits that
/// changed `path`, and paginated.
pub fn path_commits(workspace: &str, repo_slug: &str, revision: &str, path: Option<&str>, page: Option<u32>) -> Result<String, InvalidSegment> {
    let mut params = Vec::new();
    if let Some(path) = path {
        params.push(format!("path={}", encode_query_value(path)));
    }
    if let Some(page) = page {
        params.push(format!("page={page}"));
    }
    Ok(with_query(format!("{}/commits/{}", repository_base(workspace, repo_slug)?, encode(revision)?), &params))
}

/// Which changes `commit diff` and `commit changed-files` show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changes<'a> {
    /// What one commit changed, compared with its first parent.
    OfCommit(&'a str),
    /// What turns `from` into `to`; with `only_changes_of_to`, only what `to`
    /// changed since it split from `from`, as a pull request shows.
    Between { from: &'a str, to: &'a str, only_changes_of_to: bool },
}

impl Changes<'_> {
    /// The `{spec}` path segment and the query parameters that go with it.
    ///
    /// Bitbucket's order is the opposite of git's: `<to>..<from>` is what turns
    /// `from` into `to`. `topic` is always sent, since its default (`true`) is
    /// the pull request view.
    fn spec(self) -> Result<(String, Vec<String>), InvalidSegment> {
        match self {
            Self::OfCommit(commit) => Ok((encode(commit)?, Vec::new())),
            Self::Between { from, to, only_changes_of_to } => {
                Ok((format!("{}..{}", encode(to)?, encode(from)?), vec![format!("topic={only_changes_of_to}")]))
            }
        }
    }
}

/// The files that `changes` touches, optionally paginated.
pub fn path_commit_diffstat(workspace: &str, repo_slug: &str, changes: Changes<'_>, page: Option<u32>) -> Result<String, InvalidSegment> {
    let (spec, mut params) = changes.spec()?;
    params.extend(page.map(|page| format!("page={page}")));
    Ok(with_query(format!("{}/diffstat/{spec}", repository_base(workspace, repo_slug)?), &params))
}

/// The raw unified diff of `changes`, optionally with a number of context lines
/// and/or restricted to a single file path.
pub fn path_commit_diff(workspace: &str, repo_slug: &str, changes: Changes<'_>, context: Option<u32>, path: Option<&str>) -> Result<String, InvalidSegment> {
    let (spec, mut params) = changes.spec()?;
    params.extend(diff_params(context, path));
    Ok(with_query(format!("{}/diff/{spec}", repository_base(workspace, repo_slug)?), &params))
}

/// The effective branching model configured for a repository.
pub fn path_branching_model(workspace: &str, repo_slug: &str) -> Result<String, InvalidSegment> {
    Ok(format!("{}/branching-model", repository_base(workspace, repo_slug)?))
}

/// The raw unified diff for a pull request, optionally with extra context lines
/// around each change and/or restricted to a single file path.
pub fn path_pull_request_diff(workspace: &str, repo_slug: &str, id: u64, context: Option<u32>, path: Option<&str>) -> Result<String, InvalidSegment> {
    Ok(with_query(format!("{}/diff", path_pull_request(workspace, repo_slug, id)?), &diff_params(context, path)))
}

fn diff_params(context: Option<u32>, path: Option<&str>) -> Vec<String> {
    let mut params = Vec::new();
    if let Some(context) = context {
        params.push(format!("context={context}"));
    }
    if let Some(path) = path {
        params.push(format!("path={}", encode_query_value(path)));
    }
    params
}

/// Pull requests for a repository, optionally filtered by `state`
/// (`OPEN`, `MERGED`, `DECLINED`, `SUPERSEDED`) and paginated.
pub fn path_pull_requests(workspace: &str, repo_slug: &str, state: Option<&str>, page: Option<u32>) -> Result<String, InvalidSegment> {
    let mut params = Vec::new();
    if let Some(state) = state {
        params.push(format!("state={}", encode_query_value(state)));
    }
    if let Some(page) = page {
        params.push(format!("page={page}"));
    }
    Ok(with_query(format!("{}/pullrequests", repository_base(workspace, repo_slug)?), &params))
}
