//! Jira REST API v3 HTTP client.
//!
//! `JiraClient` wraps a blocking `reqwest` client pre-configured with a
//! `Bearer` token and the base URL `https://api.atlassian.com/ex/jira/<cloud_id>/`.
//! All methods return raw `serde_json::Value` so callers decide how much
//! structure to impose; the `--select` flag can then filter the output
//! client-side without requiring typed response structs for every endpoint.
//!
//! Private helpers `get_json` and `post_json` handle URL construction and JSON
//! decoding; every request, DELETE and PUT included, goes through `send`, which
//! adds the token, renews it once and repeats the request when Jira answers 401
//! (issue #240: a token revoked before it expires), and maps a non-2xx answer.
//!
//! Search uses the current Atlassian endpoint `GET /rest/api/3/search/jql`
//! with cursor-based pagination (`nextPageToken`). The deprecated
//! `POST /rest/api/3/search` endpoint (410 Gone) is not used.

use serde::Deserialize;

use oauth_user_login::BearerToken;

use crate::adf;
use crate::auth::Credentials;
use crate::endpoints;
use crate::error::CliError;

/// A workflow transition available for an issue.
#[derive(Debug, Deserialize)]
pub struct JiraTransition {
    pub id: String,
    pub name: String,
}

/// Error returned by `JiraClient` methods.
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
                write!(f, "Jira returned status {status}: {body}")
            }
            ClientError::Renewal(error) => write!(f, "{error}"),
            ClientError::InvalidPathSegment(error) => write!(f, "{error}"),
        }
    }
}

/// Blocking HTTP client for the Jira REST API v3.
pub struct JiraClient {
    base_url: String,
    token: BearerToken<CliError>,
    site_url: Option<String>,
    http: reqwest::blocking::Client,
}

impl JiraClient {
    /// Builds a client from stored credentials. The base URL is derived from `cloud_id`.
    pub fn new(credentials: &Credentials) -> Self {
        Self {
            base_url: format!("{}/{}", endpoints::JIRA_API_BASE_URL, credentials.cloud_id),
            token: BearerToken::new(credentials.access_token.clone()),
            site_url: credentials.site_url.clone(),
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
    pub fn access_token(&self) -> String {
        self.token.current()
    }

    /// The Atlassian site's browsable base URL, if resolved at login
    /// (see `Credentials::site_url`); `None` until the caller re-runs `auth login`.
    pub fn site_url(&self) -> Option<&str> {
        self.site_url.as_deref()
    }

    /// Fetches a Jira issue by key and returns the raw JSON response.
    pub fn get_issue(&self, key: &str) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::issue_path(key)?)
    }

    /// Returns the currently authenticated user as raw JSON.
    pub fn get_myself(&self) -> Result<serde_json::Value, ClientError> {
        self.get_json(endpoints::PATH_MYSELF)
    }

    /// Returns the permissions granted to the current user/token, restricted to
    /// `permission_keys` (e.g. `["CREATE_ISSUES", "BROWSE_PROJECTS"]`). If
    /// `project_key` is `Some`, the permissions are evaluated in that project's
    /// context; if `None`, the result reflects global (instance-level) grants.
    /// The result is the raw Jira response:
    /// `{"permissions": {"<KEY>": {"havePermission": bool, ...}}}`.
    pub fn get_my_permissions(
        &self,
        permission_keys: &[&str],
        project_key: Option<&str>,
    ) -> Result<serde_json::Value, ClientError> {
        let mut pairs: Vec<(&str, String)> = vec![("permissions", permission_keys.join(","))];
        if let Some(key) = project_key {
            pairs.push(("projectKey", key.to_string()));
        }
        let query = serde_urlencoded::to_string(&pairs)
            .map_err(|e| ClientError::Request(format!("failed to encode query params: {e}")))?;
        self.get_json(&format!("{}?{query}", endpoints::PATH_MY_PERMISSIONS))
    }

    /// Returns the key of every project visible to the current user, paginating
    /// through `/rest/api/3/project/search` until `isLast` is true.
    pub fn list_projects(&self) -> Result<Vec<String>, ClientError> {
        let mut keys = Vec::new();
        let mut start_at = 0u32;

        loop {
            let page = self.get_json(&format!(
                "{}?startAt={start_at}&maxResults=50",
                endpoints::PATH_PROJECT_SEARCH
            ))?;

            let values = page["values"].as_array().cloned().unwrap_or_default();
            for value in &values {
                if let Some(key) = value["key"].as_str() {
                    keys.push(key.to_string());
                }
            }

            if page["isLast"].as_bool().unwrap_or(true) || values.is_empty() {
                break;
            }
            start_at += u32::try_from(values.len()).unwrap_or(u32::MAX);
        }

        Ok(keys)
    }

    /// Returns the project roles defined for `project_key` as `(role name, role URL)`
    /// pairs, via `/rest/api/3/project/<key>/role`.
    pub fn get_project_roles(&self, project_key: &str) -> Result<Vec<(String, String)>, ClientError> {
        let value = self.get_json(&endpoints::project_roles_path(project_key)?)?;
        let roles = value
            .as_object()
            .map(|map| {
                map.iter()
                    .filter_map(|(name, url)| url.as_str().map(|url| (name.clone(), url.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        Ok(roles)
    }

    /// Returns the account IDs of the user actors assigned to the project role at
    /// `role_url` (an absolute URL, as returned by [`Self::get_project_roles`]).
    /// Group actors are not resolved and are skipped.
    pub fn get_role_actor_account_ids(&self, role_url: &str) -> Result<Vec<String>, ClientError> {
        let value = self.get_json_absolute(role_url)?;
        let actors = value["actors"].as_array().cloned().unwrap_or_default();
        Ok(actors
            .iter()
            .filter_map(|actor| actor["actorUser"]["accountId"].as_str().map(str::to_string))
            .collect())
    }

    /// Adds a comment to an issue and returns the created comment as JSON.
    /// `content` is a list of pre-built Atlassian Document Format **block-level**
    /// nodes (e.g. `paragraph`, `heading`, `bulletList`), used as-is as the
    /// comment doc's `content` array — this function does not wrap them in an
    /// outer paragraph itself, so callers can emit multiple blocks (e.g. a
    /// Markdown comment with several paragraphs or a heading). Callers build
    /// `content` — see `commands::issue::build_comment_content`, which combines
    /// `crate::adf::markdown_to_adf_content` with mention-placeholder expansion.
    pub fn add_comment(
        &self,
        key: &str,
        content: &[serde_json::Value],
    ) -> Result<serde_json::Value, ClientError> {
        let body = serde_json::json!({
            "body": {
                "type": "doc",
                "version": 1,
                "content": content
            }
        });
        self.post_json(&endpoints::issue_comment_path(key)?, &body)
    }

    /// Searches for users by name or email fragment via `GET /rest/api/3/user/search`
    /// and returns the raw JSON array of matches. Requires the "Browse users and
    /// groups" global permission — without it Jira returns an empty array rather
    /// than an error.
    pub fn search_users(&self, query: &str) -> Result<serde_json::Value, ClientError> {
        let params = serde_urlencoded::to_string([("query", query)])
            .map_err(|e| ClientError::Request(format!("failed to encode query params: {e}")))?;
        self.get_json(&format!("{}?{params}", endpoints::PATH_USER_SEARCH))
    }

    /// Searches projects by name/key fragment via `GET /rest/api/3/project/search?query=`
    /// and returns the raw Jira response (single page, unpaginated — matches
    /// `search_users`'s shape). `query` is a literal substring/prefix filter, not a
    /// query language: it matches against both project key and name, case-insensitive.
    /// Distinct from `list_projects` (used internally by `doctor`), which paginates
    /// through the same endpoint but only extracts keys, discarding names.
    pub fn search_projects(&self, query: &str) -> Result<serde_json::Value, ClientError> {
        let params = serde_urlencoded::to_string([("query", query)])
            .map_err(|e| ClientError::Request(format!("failed to encode query params: {e}")))?;
        self.get_json(&format!("{}?{params}", endpoints::PATH_PROJECT_SEARCH))
    }

    /// Fetches a single user's profile by account ID via `GET /rest/api/3/user`.
    /// Used to resolve a display name when building an ADF mention node.
    pub fn get_user(&self, account_id: &str) -> Result<serde_json::Value, ClientError> {
        let params = serde_urlencoded::to_string([("accountId", account_id)])
            .map_err(|e| ClientError::Request(format!("failed to encode query params: {e}")))?;
        self.get_json(&format!("{}?{params}", endpoints::PATH_USER))
    }

    /// Searches issues using JQL and returns the raw Jira response.
    /// `fields` controls which Jira fields are included per issue (server-side);
    /// defaults to `*navigable` when `None`. Pass `*all` for every field.
    /// `page_token` is the cursor from a previous response's `nextPageToken` field.
    pub fn search_issues(
        &self,
        jql: &str,
        max_results: u32,
        page_token: Option<&str>,
        fields: Option<&str>,
    ) -> Result<serde_json::Value, ClientError> {
        let fields_value = fields.unwrap_or("*navigable");
        let mut pairs: Vec<(&str, String)> = vec![
            ("jql", jql.to_string()),
            ("maxResults", max_results.to_string()),
            ("fields", fields_value.to_string()),
        ];
        if let Some(token) = page_token {
            pairs.push(("nextPageToken", token.to_string()));
        }
        let params = serde_urlencoded::to_string(&pairs)
            .map_err(|e| ClientError::Request(format!("failed to encode query params: {e}")))?;

        self.get_json(&format!("{}?{params}", endpoints::PATH_SEARCH_JQL))
    }

    /// Creates a new issue and returns the Jira response (contains `id`, `key`, `self`).
    // Each parameter is an independent optional Jira field with its own JSON shape
    // (project/type/summary required, the rest optional) — a builder or options
    // struct would add indirection without reducing complexity for 8 fields, so
    // the arg-count lint is allowed here rather than worked around structurally.
    #[allow(clippy::too_many_arguments)]
    pub fn create_issue(
        &self,
        project: &str,
        issue_type: &str,
        summary: &str,
        description: Option<&str>,
        assignee: Option<&str>,
        priority: Option<&str>,
        parent: Option<&str>,
        links: &[(String, String)],
    ) -> Result<serde_json::Value, ClientError> {
        let mut fields = serde_json::json!({
            "project": {"key": project},
            "issuetype": {"name": issue_type},
            "summary": summary,
        });

        if let Some(text) = description {
            fields["description"] = serde_json::json!({
                "type": "doc",
                "version": 1,
                "content": adf::markdown_to_adf_content(text)
            });
        }
        if let Some(id) = assignee {
            fields["assignee"] = serde_json::json!({"accountId": id});
        }
        if let Some(p) = priority {
            fields["priority"] = serde_json::json!({"name": p});
        }
        if let Some(key) = parent {
            fields["parent"] = serde_json::json!({"key": key});
        }

        let mut body = serde_json::json!({"fields": fields});
        if !links.is_empty() {
            body["update"] = issue_links_update(links);
        }

        self.post_json(endpoints::PATH_ISSUE, &body)
    }

    /// Lists the site's issue link types (`{issueLinkTypes: [...]}`).
    pub fn list_issue_link_types(&self) -> Result<serde_json::Value, ClientError> {
        self.get_json(endpoints::PATH_ISSUE_LINK_TYPE)
    }

    /// Creates an issue link. Jira answers 201 with no body; the new link's id
    /// is the last segment of the `Location` header, `None` if it is missing.
    pub fn create_issue_link(&self, body: &serde_json::Value) -> Result<Option<String>, ClientError> {
        let url = format!("{}{}", self.base_url, endpoints::PATH_ISSUE_LINK);
        let response = self.send(|| self.http.post(&url).header("Accept", "application/json").json(body))?;
        Ok(response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .and_then(link_id_from_location))
    }

    /// Deletes an issue link by id (Jira answers 204 No Content).
    pub fn delete_issue_link(&self, id: &str) -> Result<(), ClientError> {
        let url = format!("{}{}", self.base_url, endpoints::issue_link_path(id)?);
        self.send(|| self.http.delete(&url))?;
        Ok(())
    }

    /// Permanently deletes an issue by key.
    /// Set `delete_subtasks` to true if the issue has subtasks; Jira returns 400 otherwise.
    /// Returns `()` on success (Jira responds with 204 No Content).
    pub fn delete_issue(&self, key: &str, delete_subtasks: bool) -> Result<(), ClientError> {
        let url = format!(
            "{}{}?deleteSubtasks={}",
            self.base_url,
            endpoints::issue_path(key)?,
            delete_subtasks
        );

        self.send(|| self.http.delete(&url))?;
        Ok(())
    }

    /// Returns the raw JSON response for available transitions (for display to the caller).
    /// Use this when you want to forward the full response as-is.
    pub fn list_transitions_json(&self, key: &str) -> Result<serde_json::Value, ClientError> {
        self.get_json(&endpoints::issue_transitions_path(key)?)
    }

    /// Returns the list of workflow transitions available for an issue in its current state.
    pub fn get_transitions(&self, key: &str) -> Result<Vec<JiraTransition>, ClientError> {
        #[derive(Deserialize)]
        struct TransitionsResponse {
            transitions: Vec<JiraTransition>,
        }

        let value = self.get_json(&endpoints::issue_transitions_path(key)?)?;
        let resp: TransitionsResponse = serde_json::from_value(value)
            .map_err(|e| ClientError::Request(format!("failed to parse transitions: {e}")))?;
        Ok(resp.transitions)
    }

    /// Executes a workflow transition on an issue by transition ID.
    /// Returns `()` on success (Jira responds with 204 No Content).
    pub fn apply_transition(&self, key: &str, transition_id: &str) -> Result<(), ClientError> {
        let body = serde_json::json!({"transition": {"id": transition_id}});
        let url = format!("{}{}", self.base_url, endpoints::issue_transitions_path(key)?);

        self.send(|| self.http.post(&url).header("Accept", "application/json").json(&body))?;
        Ok(())
    }

    /// Assigns an issue to `account_id`, or unassigns it if `account_id` is `None`
    /// (Jira accepts a `null` accountId in the request body to clear the assignee —
    /// verified live against a Jira Cloud site, since the docs are ambiguous between
    /// the older server-only `name: null` form and this one).
    /// Returns `()` on success (Jira responds with 204 No Content).
    pub fn assign_issue(&self, key: &str, account_id: Option<&str>) -> Result<(), ClientError> {
        let body = serde_json::json!({"accountId": account_id});
        let url = format!("{}{}", self.base_url, endpoints::issue_assignee_path(key)?);

        self.send(|| self.http.put(&url).header("Accept", "application/json").json(&body))?;
        Ok(())
    }

    /// Deletes a comment from an issue by its ID.
    /// Returns `()` on success (Jira responds with 204 No Content).
    pub fn delete_comment(&self, key: &str, comment_id: &str) -> Result<(), ClientError> {
        let url = format!(
            "{}{}",
            self.base_url,
            endpoints::issue_comment_id_path(key, comment_id)?
        );

        self.send(|| self.http.delete(&url))?;
        Ok(())
    }

    fn post_json(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ClientError> {
        let url = format!("{}{path}", self.base_url);

        self.send(|| self.http.post(&url).header("Accept", "application/json").json(body))?
            .json::<serde_json::Value>()
            .map_err(|e| ClientError::Request(e.to_string()))
    }

    fn get_json(&self, path: &str) -> Result<serde_json::Value, ClientError> {
        self.get_json_absolute(&format!("{}{path}", self.base_url))
    }

    /// Like [`Self::get_json`], but `url` is used as-is rather than appended to
    /// `base_url`. Used for endpoints that return absolute URLs to follow, such
    /// as project role actor lists.
    fn get_json_absolute(&self, url: &str) -> Result<serde_json::Value, ClientError> {
        self.send(|| self.http.get(url).header("Accept", "application/json"))?
            .json::<serde_json::Value>()
            .map_err(|e| ClientError::Request(e.to_string()))
    }

    /// Sends the request `build` makes with the current token. On a 401 renews
    /// the token once (if a renewer is set) and sends a rebuilt request: a 401
    /// means Jira did not process it, so repeating a POST is safe. A non-2xx
    /// answer becomes `Status`.
    fn send(
        &self,
        build: impl Fn() -> reqwest::blocking::RequestBuilder,
    ) -> Result<reqwest::blocking::Response, ClientError> {
        let response = self
            .token
            .send(
                |token| build().bearer_auth(token).send(),
                |response| matches!(response, Ok(r) if r.status() == reqwest::StatusCode::UNAUTHORIZED),
            )
            .map_err(|e| ClientError::Renewal(Box::new(e)))?
            .map_err(|e| ClientError::Request(e.to_string()))?;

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
}

/// The link id at the end of a created link's `Location` header
/// (`.../rest/api/3/issueLink/<id>`), `None` when there is no id segment.
pub(crate) fn link_id_from_location(location: &str) -> Option<String> {
    let id = location.trim_end_matches('/').rsplit('/').next()?;
    (!id.is_empty() && id != "issueLink").then(|| id.to_string())
}

/// `update.issuelinks` for a new issue: each `(type name, key)` links the new
/// issue to `key` with the type's outward wording ("NEW blocks KEY", verified
/// live), atomically with the creation.
fn issue_links_update(links: &[(String, String)]) -> serde_json::Value {
    let adds: Vec<serde_json::Value> = links
        .iter()
        .map(|(type_name, key)| {
            serde_json::json!({"add": {"type": {"name": type_name}, "outwardIssue": {"key": key}}})
        })
        .collect();
    serde_json::json!({"issuelinks": adds})
}

#[cfg(test)]
#[path = "tests/client_tests.rs"]
mod tests;
