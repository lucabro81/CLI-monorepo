#![allow(clippy::unwrap_used, clippy::expect_used)]
// Regression tests for #286: account and org ids went into paths raw, so
// `../../v1/orgs/X` or `?` reached another endpoint or the query string.

use super::{path_list_users, path_organization, path_user_manage_profile};

#[test]
fn plain_ids_keep_today_s_urls() {
    assert_eq!(path_organization("org-1").unwrap(), "https://api.atlassian.com/admin/v1/orgs/org-1");
    assert_eq!(
        path_user_manage_profile("5b10ac8d82e05b22cc7d4ef5").unwrap(),
        "https://api.atlassian.com/users/5b10ac8d82e05b22cc7d4ef5/manage/profile"
    );
    assert_eq!(path_list_users("org-1").unwrap(), "https://api.atlassian.com/admin/v1/orgs/org-1/users");
}

#[test]
fn a_traversal_or_query_in_an_id_stays_one_segment() {
    assert_eq!(
        path_user_manage_profile("../../admin/v1/orgs/x?y").unwrap(),
        "https://api.atlassian.com/users/..%2F..%2Fadmin%2Fv1%2Forgs%2Fx%3Fy/manage/profile"
    );
}

#[test]
fn dot_dot_and_empty_ids_are_refused() {
    assert_eq!(path_user_manage_profile("..").unwrap_err().value, "..");
    assert_eq!(path_organization("").unwrap_err().value, "");
}
