//! Centralized URL and path constants for the Confluence Cloud REST API,
//! used by [`crate::client`]. Keeping these in one place avoids subtly
//! inconsistent hardcoded strings spread across the module. Atlassian OAuth
//! endpoints (used by `auth.rs`) live in the shared `atlassian_auth::endpoints`
//! crate instead — see root `CLAUDE.md`'s "Shared library: crates/atlassian-auth".
//!
//! Confluence Cloud exposes two REST API generations side by side under the
//! same site: v2 (`/wiki/api/v2/...`), the current actively developed
//! surface, and v1 (`/wiki/rest/api/...`) for the handful of things v2
//! doesn't cover (current-user identity, CQL search, templates). See this
//! crate's CLAUDE.md "API design notes" for why each command picks the
//! version it does.

/// Base URL for Confluence Cloud REST API calls; the client appends
/// `/<cloud_id>` to this, then a `/wiki/...` path.
pub const CONFLUENCE_API_BASE_URL: &str = "https://api.atlassian.com/ex/confluence";

/// Current-user identity check (`auth whoami`). v1 — no v2 equivalent exists.
pub const PATH_USER_CURRENT: &str = "/wiki/rest/api/user/current";

/// CQL search (`page search`), with excerpts, URLs and spaces. v1 — no v2
/// equivalent exists yet.
pub const PATH_SEARCH: &str = "/wiki/rest/api/search";

/// Template lookup (`page create --template-id`) and creation (`template create`).
/// v1 — no v2 equivalent exists.
pub const PATH_TEMPLATE: &str = "/wiki/rest/api/template";

/// Lists page-type content templates (`template list`). v1 — no v2 equivalent exists.
pub const PATH_TEMPLATE_PAGE: &str = "/wiki/rest/api/template/page";

pub const PATH_PAGES: &str = "/wiki/api/v2/pages";
pub const PATH_SPACES: &str = "/wiki/api/v2/spaces";

// Every caller value goes through `url_path_segment::encode`: it stays one
// path segment, so `../<id>` or `123?purge=true` can't reach another endpoint
// or the query string (#286).
use url_path_segment::{encode, InvalidSegment};

/// `/wiki/api/v2/pages/<id>`
pub fn page_path(id: &str) -> Result<String, InvalidSegment> {
    Ok(format!("{PATH_PAGES}/{}", encode(id)?))
}

/// `/wiki/api/v2/pages/<id>/direct-children` (`/children` is deprecated in v2)
pub fn page_direct_children_path(id: &str) -> Result<String, InvalidSegment> {
    Ok(format!("{}/direct-children", page_path(id)?))
}

/// `/wiki/api/v2/pages/<id>/footer-comments`
pub fn page_footer_comments_path(id: &str) -> Result<String, InvalidSegment> {
    Ok(format!("{}/footer-comments", page_path(id)?))
}

/// `/wiki/api/v2/pages/<id>/ancestors`
pub fn page_ancestors_path(id: &str) -> Result<String, InvalidSegment> {
    Ok(format!("{}/ancestors", page_path(id)?))
}

/// `/wiki/rest/api/template/<id>`
pub fn template_path(id: &str) -> Result<String, InvalidSegment> {
    Ok(format!("{PATH_TEMPLATE}/{}", encode(id)?))
}
