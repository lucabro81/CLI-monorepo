//! Bitbucket REST API v2.0 HTTP client.
//!
//! `BitbucketClient` wraps a blocking `reqwest` client pre-configured with a
//! `Bearer` token and the base URL `https://api.bitbucket.org/2.0`. All
//! methods return raw `serde_json::Value` so callers decide how much
//! structure to impose; the `--select` flag can then filter the output
//! client-side without requiring typed response structs for every endpoint.
//!
//! Every request goes through `send`, which adds the token, renews it once and
//! repeats the request when Bitbucket answers 401 (issue #240: a token revoked
//! before it expires).

use oauth_user_login::BearerToken;

use crate::auth::Credentials;
use crate::endpoints::{self, Changes};
use crate::error::CliError;

/// Error returned by `BitbucketClient` methods.
///
/// `Request` covers network-level failures (connection refused, timeout, etc.).
/// `Status` covers HTTP-level failures where the server responded with a non-2xx status.
#[derive(Debug)]
pub enum ClientError {
    /// Network or serialization error — no HTTP response was received.
    Request(String),
    /// The server responded but with a non-2xx status code.
    Status { status: u16, body: String },
    /// Renewing the token after a 401 failed; carries the error for the user.
    Renewal(Box<CliError>),
    /// A caller value can't be one URL path segment (#286); nothing was sent.
    InvalidPathSegment(url_path_segment::InvalidSegment),
}

impl From<url_path_segment::InvalidSegment> for ClientError {
    fn from(error: url_path_segment::InvalidSegment) -> Self {
        ClientError::InvalidPathSegment(error)
    }
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientError::Request(msg) => write!(f, "request failed: {msg}"),
            ClientError::Status { status, body } => {
                write!(f, "Bitbucket returned status {status}: {body}")
            }
            ClientError::Renewal(error) => write!(f, "{error}"),
            ClientError::InvalidPathSegment(error) => write!(f, "{error}"),
        }
    }
}

/// Blocking HTTP client for the Bitbucket REST API v2.0.
pub struct BitbucketClient {
    base_url: String,
    token: BearerToken<CliError>,
    http: reqwest::blocking::Client,
}

impl BitbucketClient {
    /// Builds a client from stored credentials.
    pub fn new(credentials: &Credentials) -> Self {
        Self {
            base_url: endpoints::BITBUCKET_API_BASE_URL.to_string(),
            token: BearerToken::new(credentials.access_token.clone()),
            http: reqwest::blocking::Client::new(),
        }
    }

    /// On a 401 the client calls `renewer` once with the rejected token and
    /// repeats the request with the token it returns (issue #240).
    #[must_use]
    pub fn with_renewer(mut self, renewer: oauth_user_login::Renewer<CliError>) -> Self {
        self.token = self.token.with_renewer(renewer);
        self
    }

    /// Sends every request to `base_url` instead of the real API (local test server).
    #[cfg(test)]
    pub(crate) fn with_base_url(mut self, base_url: &str) -> Self {
        self.base_url = base_url.to_string();
        self
    }

    /// The token the next request will send (renewed after a 401).
    #[cfg(test)]
    pub(crate) fn access_token(&self) -> String {
        self.token.current()
    }

    /// Returns the account associated with the access token, as raw JSON.
    pub fn get_current_user(&self) -> Result<serde_json::Value, ClientError> {
        self.get_json(endpoints::PATH_USER)
    }

    /// Returns the repository identified by `workspace`/`repo_slug`, as raw JSON.
    pub fn get_repository(&self, workspace: &str, repo_slug: &str) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_repository(workspace, repo_slug)?)
    }

    /// Returns a page of repositories in `workspace`, as raw JSON.
    pub fn list_repositories(&self, workspace: &str, page: Option<u32>) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_repositories(workspace, page)?)
    }

    /// Returns a page of members of `workspace`, as raw JSON.
    pub fn list_workspace_members(&self, workspace: &str, page: Option<u32>) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_workspace_members(workspace, page)?)
    }

    /// Returns a page of branches in `workspace`/`repo_slug`, as raw JSON.
    pub fn list_branches(&self, workspace: &str, repo_slug: &str, page: Option<u32>) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_branches(workspace, repo_slug, page)?)
    }

    /// Creates a branch in `workspace`/`repo_slug` with the given JSON body.
    /// Returns the created branch, as raw JSON.
    pub fn create_branch(&self, workspace: &str, repo_slug: &str, body: &serde_json::Value) -> Result<serde_json::Value, ClientError> {
        self.post_json(&endpoints::path_branches(workspace, repo_slug, None)?, body)
    }

    /// Returns the branch `name` (its last commit is `target.hash`), as raw JSON.
    pub fn get_branch(&self, workspace: &str, repo_slug: &str, name: &str) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_branch(workspace, repo_slug, name)?)
    }

    /// Returns the tag `name` (its commit is `target.hash`), as raw JSON.
    pub fn get_tag(&self, workspace: &str, repo_slug: &str, name: &str) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_tag(workspace, repo_slug, name)?)
    }

    /// Returns a page of the files and directories in `path` at `revision`, as raw JSON.
    /// `page` is the opaque cursor from the previous page's `next` URL.
    pub fn list_source(
        &self,
        workspace: &str,
        repo_slug: &str,
        revision: &str,
        path: &str,
        max_depth: Option<u32>,
        page: Option<&str>,
    ) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_source_listing(workspace, repo_slug, revision, path, max_depth, page)?)
    }

    /// Returns the metadata of the file or directory `path` at `revision`, as raw JSON.
    pub fn get_source_meta(&self, workspace: &str, repo_slug: &str, revision: &str, path: &str) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_source_meta(workspace, repo_slug, revision, path)?)
    }

    /// Returns the raw bytes of the file `path` at `revision`.
    pub fn get_source_file(&self, workspace: &str, repo_slug: &str, revision: &str, path: &str) -> Result<Vec<u8>, ClientError> {
        self.get_bytes(&endpoints::path_source(workspace, repo_slug, revision, path)?)
    }

    /// Returns one page of the history of `revision`, newest first, as raw JSON;
    /// with `path`, only the commits that changed that file or directory.
    pub fn list_commits(&self, workspace: &str, repo_slug: &str, revision: &str, path: Option<&str>, page: Option<u32>) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_commits(workspace, repo_slug, revision, path, page)?)
    }

    /// Returns one page of the files that `changes` touches, as raw JSON.
    pub fn list_commit_changed_files(&self, workspace: &str, repo_slug: &str, changes: Changes<'_>, page: Option<u32>) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_commit_diffstat(workspace, repo_slug, changes, page)?)
    }

    /// Returns the raw unified diff of `changes`, as plain text.
    pub fn get_commit_diff(&self, workspace: &str, repo_slug: &str, changes: Changes<'_>, context: Option<u32>, path: Option<&str>) -> Result<String, ClientError> {
        self.get_text(&endpoints::path_commit_diff(workspace, repo_slug, changes, context, path)?)
    }

    /// Returns the effective branching model for `workspace`/`repo_slug`
    /// (configured branch kinds, their prefixes, and enabled state), as raw JSON.
    pub fn get_branching_model(&self, workspace: &str, repo_slug: &str) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_branching_model(workspace, repo_slug)?)
    }

    /// Returns the pull request identified by `id` in `workspace`/`repo_slug`, as raw JSON.
    pub fn get_pull_request(&self, workspace: &str, repo_slug: &str, id: u64) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_pull_request(workspace, repo_slug, id)?)
    }

    /// Returns the raw unified diff for the pull request identified by `id` in
    /// `workspace`/`repo_slug`. `context` adds extra unchanged lines around each
    /// change; `path` restricts the diff to a single file.
    pub fn get_pull_request_diff(&self, workspace: &str, repo_slug: &str, id: u64, context: Option<u32>, path: Option<&str>) -> Result<String, ClientError> {
        self.get_text(&endpoints::path_pull_request_diff(workspace, repo_slug, id, context, path)?)
    }

    /// Returns a page of pull requests for `workspace`/`repo_slug`, as raw JSON.
    /// `state` filters to `OPEN`, `MERGED`, `DECLINED`, or `SUPERSEDED`; `None` returns
    /// pull requests in any state.
    pub fn list_pull_requests(
        &self,
        workspace: &str,
        repo_slug: &str,
        state: Option<&str>,
        page: Option<u32>,
    ) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_pull_requests(workspace, repo_slug, state, page)?)
    }

    /// Creates a pull request in `workspace`/`repo_slug` with the given JSON body.
    /// Returns the created pull request, as raw JSON.
    pub fn create_pull_request(
        &self,
        workspace: &str,
        repo_slug: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ClientError> {
        self.post_json(&endpoints::path_pull_requests(workspace, repo_slug, None, None)?, body)
    }

    /// Updates the pull request identified by `id` in `workspace`/`repo_slug` with the
    /// given JSON body. The pull request must be open. Returns the updated pull
    /// request, as raw JSON.
    pub fn update_pull_request(
        &self,
        workspace: &str,
        repo_slug: &str,
        id: u64,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ClientError> {
        self.put_json(&endpoints::path_pull_request(workspace, repo_slug, id)?, body)
    }

    /// Adds a comment to the pull request identified by `id` in `workspace`/`repo_slug`.
    /// Returns the created comment, as raw JSON.
    pub fn create_pull_request_comment(
        &self,
        workspace: &str,
        repo_slug: &str,
        id: u64,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ClientError> {
        self.post_json(&endpoints::path_pull_request_comments(workspace, repo_slug, id, None)?, body)
    }

    /// Returns a page of comments (including deleted ones and replies) on the pull
    /// request identified by `id` in `workspace`/`repo_slug`, as raw JSON.
    pub fn list_pull_request_comments(
        &self,
        workspace: &str,
        repo_slug: &str,
        id: u64,
        page: Option<u32>,
    ) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::path_pull_request_comments(workspace, repo_slug, id, page)?)
    }

    /// Updates the comment identified by `comment_id` on pull request `id` in
    /// `workspace`/`repo_slug` with the given JSON body. Returns the updated
    /// comment, as raw JSON.
    pub fn update_pull_request_comment(
        &self,
        workspace: &str,
        repo_slug: &str,
        id: u64,
        comment_id: u64,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ClientError> {
        self.put_json(&endpoints::path_pull_request_comment(workspace, repo_slug, id, comment_id)?, body)
    }

    /// Approves the pull request identified by `id` in `workspace`/`repo_slug`.
    /// Returns the participant entry created by the approval, as raw JSON.
    pub fn approve_pull_request(&self, workspace: &str, repo_slug: &str, id: u64) -> Result<serde_json::Value, ClientError> {
        self.post_json(&endpoints::path_pull_request_approve(workspace, repo_slug, id)?, &serde_json::json!({}))
    }

    /// Removes the current user's approval from the pull request identified by `id`
    /// in `workspace`/`repo_slug`.
    pub fn unapprove_pull_request(&self, workspace: &str, repo_slug: &str, id: u64) -> Result<(), ClientError> {
        self.delete(&endpoints::path_pull_request_approve(workspace, repo_slug, id)?)
    }

    /// Declines the pull request identified by `id` in `workspace`/`repo_slug`.
    /// Returns the updated pull request, as raw JSON.
    pub fn decline_pull_request(&self, workspace: &str, repo_slug: &str, id: u64) -> Result<serde_json::Value, ClientError> {
        self.post_json(&endpoints::path_pull_request_decline(workspace, repo_slug, id)?, &serde_json::json!({}))
    }

    /// Merges the pull request identified by `id` in `workspace`/`repo_slug` with the
    /// given JSON body (`message`, `merge_strategy`, `close_source_branch`).
    /// Returns the merged pull request, as raw JSON.
    pub fn merge_pull_request(
        &self,
        workspace: &str,
        repo_slug: &str,
        id: u64,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ClientError> {
        self.post_json(&endpoints::path_pull_request_merge(workspace, repo_slug, id)?, body)
    }

    /// Creates a repository at `workspace`/`repo_slug` with the given JSON body.
    /// Returns the created repository, as raw JSON.
    pub fn create_repository(
        &self,
        workspace: &str,
        repo_slug: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ClientError> {
        self.post_json(&endpoints::path_repository(workspace, repo_slug)?, body)
    }

    /// Deletes the repository identified by `workspace`/`repo_slug`. Permanent.
    pub fn delete_repository(&self, workspace: &str, repo_slug: &str) -> Result<(), ClientError> {
        self.delete(&endpoints::path_repository(workspace, repo_slug)?)
    }

    fn get_json(&self, path: &str) -> Result<serde_json::Value, ClientError> {
        let url = format!("{}{path}", self.base_url);
        Self::json(self.send(|| self.http.get(&url).header("Accept", "application/json"))?)
    }

    fn get_text(&self, path: &str) -> Result<String, ClientError> {
        let url = format!("{}{path}", self.base_url);
        let response = self.send(|| self.http.get(&url).header("Accept", "text/plain"))?;
        let status = response.status();
        let body = response.text().map_err(|e| ClientError::Request(e.to_string()))?;
        if !status.is_success() {
            return Err(ClientError::Status {
                status: status.as_u16(),
                body,
            });
        }

        Ok(body)
    }

    fn get_bytes(&self, path: &str) -> Result<Vec<u8>, ClientError> {
        let url = format!("{}{path}", self.base_url);
        let response = Self::success(self.send(|| self.http.get(&url))?)?;
        Ok(response.bytes().map_err(|e| ClientError::Request(e.to_string()))?.to_vec())
    }

    fn delete(&self, path: &str) -> Result<(), ClientError> {
        let url = format!("{}{path}", self.base_url);
        Self::success(self.send(|| self.http.delete(&url).header("Accept", "application/json"))?)?;
        Ok(())
    }

    fn post_json(&self, path: &str, body: &serde_json::Value) -> Result<serde_json::Value, ClientError> {
        let url = format!("{}{path}", self.base_url);
        Self::json(self.send(|| self.http.post(&url).header("Accept", "application/json").json(body))?)
    }

    fn put_json(&self, path: &str, body: &serde_json::Value) -> Result<serde_json::Value, ClientError> {
        let url = format!("{}{path}", self.base_url);
        Self::json(self.send(|| self.http.put(&url).header("Accept", "application/json").json(body))?)
    }

    /// Sends the request `build` makes with the current token. On a 401 renews
    /// the token once (if a renewer is set) and sends a rebuilt request: a 401
    /// means Bitbucket did not process it, so repeating a POST is safe.
    fn send(
        &self,
        build: impl Fn() -> reqwest::blocking::RequestBuilder,
    ) -> Result<reqwest::blocking::Response, ClientError> {
        self.token
            .send(
                |token| build().bearer_auth(token).send(),
                |response| matches!(response, Ok(r) if r.status() == reqwest::StatusCode::UNAUTHORIZED),
            )
            .map_err(|e| ClientError::Renewal(Box::new(e)))?
            .map_err(|e| ClientError::Request(e.to_string()))
    }

    /// A non-2xx response becomes `Status` with its body.
    fn success(response: reqwest::blocking::Response) -> Result<reqwest::blocking::Response, ClientError> {
        let status = response.status();
        if !status.is_success() {
            let body = response.text().unwrap_or_default();
            return Err(ClientError::Status {
                status: status.as_u16(),
                body,
            });
        }
        Ok(response)
    }

    fn json(response: reqwest::blocking::Response) -> Result<serde_json::Value, ClientError> {
        Self::success(response)?
            .json()
            .map_err(|e| ClientError::Request(e.to_string()))
    }
}

#[cfg(test)]
#[path = "tests/client_tests.rs"]
mod tests;
