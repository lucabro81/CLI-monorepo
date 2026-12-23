//! Handler for the `repo` command group.

use serde_json::{json, Value};

use crate::cli::{RepoCommand, SourceCommand};
use crate::client::{BitbucketClient, ClientError};
use crate::auth::Identity;
use crate::context::{authenticated_client, print_json, split_repository, client_error_to_cli};
use crate::endpoints;
use crate::error::CliError;

/// Dispatches a `RepoCommand` variant to the appropriate Bitbucket API call.
pub fn run(command: RepoCommand, select: cli_fields::Select<'_>, identity: &Identity) -> Result<(), CliError> {
    match command {
        RepoCommand::Get { repository } => {
            let (workspace, repo_slug) = split_repository(&repository)?;
            let value = authenticated_client(identity)?
                .get_repository(workspace, repo_slug)
                .map_err(client_error_to_cli)?;
            // Exempt: a single repository object, fixed shape.
            print_json(&value, select.or_all())
        }
        RepoCommand::List { workspace, page } => {
            let value = authenticated_client(identity)?
                .list_repositories(&workspace, page)
                .map_err(client_error_to_cli)?;
            print_json(&value, select)
        }
        RepoCommand::Create { repository, description, private, project } => {
            let (workspace, repo_slug) = split_repository(&repository)?;
            let body = build_create_body(description, private, project);
            let value = authenticated_client(identity)?
                .create_repository(workspace, repo_slug, &body)
                .map_err(client_error_to_cli)?;
            // Exempt: a single repository object, fixed shape.
            print_json(&value, select.or_all())
        }
        RepoCommand::Delete { repository, confirm } => {
            if !confirm {
                return Err(CliError::RepoDeleteNotConfirmed { repository });
            }
            let (workspace, repo_slug) = split_repository(&repository)?;
            authenticated_client(identity)?
                .delete_repository(workspace, repo_slug)
                .map_err(client_error_to_cli)?;
            // Exempt: synthesized by us, always small.
            print_json(&json!({"deleted": true, "repository": repository}), select.or_all())
        }
        RepoCommand::Source { command } => run_source(command, select, identity),
    }
}

fn run_source(command: SourceCommand, select: cli_fields::Select<'_>, identity: &Identity) -> Result<(), CliError> {
    match command {
        SourceCommand::List { repository, path, revision, max_depth, page } => {
            let client = authenticated_client(identity)?;
            let value = list_source(&client, &repository, path.as_deref(), &revision, max_depth, page.as_deref())?;
            print_json(&value, select)
        }
        SourceCommand::Read { repository, path, revision } => {
            let text = read_source(&authenticated_client(identity)?, &repository, &path, &revision)?;
            print!("{text}");
            Ok(())
        }
    }
}

/// Lists the directory `path` (the root when `None`) at `revision`.
fn list_source(
    client: &BitbucketClient,
    repository: &str,
    path: Option<&str>,
    revision: &str,
    max_depth: Option<u32>,
    page: Option<&str>,
) -> Result<Value, CliError> {
    let (workspace, repo_slug) = split_repository(repository)?;
    check_source_path(workspace, repo_slug, path.unwrap_or_default())?;
    let commit = resolve_revision(client, repository, revision)?;
    if let Some(path) = path {
        // Listing a file returns its raw contents instead of an error, so its
        // type is checked first.
        let meta = source_meta(client, repository, &commit, path, revision)?;
        if meta["type"] == "commit_file" {
            return Err(CliError::SourcePathIsFile {
                repository: repository.to_string(),
                path: path.to_string(),
                revision: revision.to_string(),
            });
        }
    }
    client
        .list_source(workspace, repo_slug, &commit, path.unwrap_or_default(), max_depth, page)
        .map_err(|e| match e {
            // Without a path nothing was checked yet: only the revision or the
            // repository can be missing.
            ClientError::Status { status: 404, .. } if path.is_none() => CliError::RevisionNotFound {
                repository: repository.to_string(),
                revision: revision.to_string(),
            },
            other => client_error_to_cli(other),
        })
}

/// Refuses a path with `.` or `..` before `resolve_revision` sends anything.
fn check_source_path(workspace: &str, repo_slug: &str, path: &str) -> Result<(), CliError> {
    endpoints::path_source(workspace, repo_slug, "HEAD", path)
        .map(|_| ())
        .map_err(|e| client_error_to_cli(e.into()))
}

/// The metadata of `path` at `commit`; errors name `revision`, what the caller
/// passed. Bitbucket answers 404 with an empty body here, so it is explained.
fn source_meta(client: &BitbucketClient, repository: &str, commit: &str, path: &str, revision: &str) -> Result<Value, CliError> {
    let (workspace, repo_slug) = split_repository(repository)?;
    client.get_source_meta(workspace, repo_slug, commit, path).map_err(|e| match e {
        ClientError::Status { status: 404, .. } => CliError::SourcePathNotFound {
            repository: repository.to_string(),
            path: path.to_string(),
            revision: revision.to_string(),
        },
        other => client_error_to_cli(other),
    })
}

/// Returns the text of the file `path` at `revision`.
fn read_source(client: &BitbucketClient, repository: &str, path: &str, revision: &str) -> Result<String, CliError> {
    let (workspace, repo_slug) = split_repository(repository)?;
    check_source_path(workspace, repo_slug, path)?;
    let commit = resolve_revision(client, repository, revision)?;
    let meta = source_meta(client, repository, &commit, path, revision)?;
    if meta["type"] == "commit_directory" {
        return Err(CliError::SourcePathIsDirectory {
            repository: repository.to_string(),
            path: path.to_string(),
            revision: revision.to_string(),
        });
    }
    if meta["attributes"].as_array().is_some_and(|attributes| attributes.iter().any(|a| a == "binary")) {
        return Err(CliError::SourceFileIsBinary {
            repository: repository.to_string(),
            path: path.to_string(),
            size: meta["size"].as_u64().unwrap_or_default(),
        });
    }
    let bytes = client.get_source_file(workspace, repo_slug, &commit, path).map_err(client_error_to_cli)?;
    decode_text(bytes, repository, path)
}

/// The file's text, or `SourceFileIsBinary` when it isn't valid UTF-8.
fn decode_text(bytes: Vec<u8>, repository: &str, path: &str) -> Result<String, CliError> {
    String::from_utf8(bytes).map_err(|e| CliError::SourceFileIsBinary {
        repository: repository.to_string(),
        path: path.to_string(),
        size: e.as_bytes().len() as u64,
    })
}

/// The revision to put in a `/src` URL. Bitbucket refuses names containing `/`
/// there, even percent-encoded, so those are resolved to their commit hash: as
/// a branch first, then as a tag.
fn resolve_revision(client: &BitbucketClient, repository: &str, revision: &str) -> Result<String, CliError> {
    if !revision.contains('/') {
        return Ok(revision.to_string());
    }
    let (workspace, repo_slug) = split_repository(repository)?;
    let reference = match client.get_branch(workspace, repo_slug, revision) {
        Err(ClientError::Status { status: 404, .. }) => client.get_tag(workspace, repo_slug, revision),
        other => other,
    };
    match reference {
        Ok(reference) => reference["target"]["hash"].as_str().map(str::to_string).ok_or_else(|| CliError::ApiRequestFailed {
            reason: format!("Bitbucket's answer for '{revision}' has no target.hash. Pass a commit hash as --revision"),
        }),
        Err(ClientError::Status { status: 404, .. }) => Err(CliError::RevisionNotFound {
            repository: repository.to_string(),
            revision: revision.to_string(),
        }),
        Err(e) => Err(client_error_to_cli(e)),
    }
}

/// Builds the `POST /2.0/repositories/{workspace}/{repo_slug}` request body.
/// `scm` is always `"git"`; other fields are included only if set.
fn build_create_body(description: Option<String>, private: bool, project: Option<String>) -> Value {
    let mut body = json!({"scm": "git"});
    let map = body.as_object_mut().unwrap_or_else(|| {
        unreachable!("body is always constructed as a JSON object literal above")
    });

    if let Some(description) = description {
        map.insert("description".to_string(), Value::String(description));
    }
    if private {
        map.insert("is_private".to_string(), Value::Bool(true));
    }
    if let Some(project) = project {
        map.insert("project".to_string(), json!({"key": project}));
    }

    body
}

#[cfg(test)]
#[path = "../tests/commands/repo_tests.rs"]
mod tests;
