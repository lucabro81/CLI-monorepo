#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;

use super::print_json;
use crate::error::CliError;
use cli_fields::{RenderError, Select};

#[test]
fn required_select_returns_select_error() {
    let value = json!({"email": "x", "name": "y"});

    let err = print_json(&value, Select::Required).expect_err("should require --select");
    match err {
        CliError::Select(RenderError::SelectRequired { size, available_fields }) => {
            assert!(size > 0);
            assert_eq!(available_fields, "top-level fields: email, name");
        }
        other => panic!("expected CliError::Select(SelectRequired), got {other:?}"),
    }
}

#[test]
fn select_all_still_succeeds() {
    let value = json!({"email": "x"});

    assert!(print_json(&value, Select::All).is_ok());
}

#[test]
fn non_empty_fields_still_succeeds() {
    let value = json!({"email": "x"});

    assert!(print_json(&value, Select::Fields(&["email"])).is_ok());
}

#[test]
fn an_invalid_path_segment_names_the_value() {
    // #286: a value that can't be one URL path segment is refused before any request.
    let error = super::client_error_to_cli(crate::client::ClientError::InvalidPathSegment(
        url_path_segment::InvalidSegment { value: "..".to_string() },
    ));
    match &error {
        CliError::InvalidPathSegment { value } => assert_eq!(value, ".."),
        other => panic!("unexpected {other:?}"),
    }
    let message = error.to_string();
    assert!(message.contains("'..'") && message.contains("account_id"), "{message}");
}

#[test]
fn other_client_errors_stay_api_request_failed() {
    let error = super::client_error_to_cli(crate::client::ClientError::Request("timeout".to_string()));
    assert!(matches!(error, CliError::ApiRequestFailed { .. }), "got {error:?}");
}
