//! Handler for the `commit` command group.

use serde_json::Value;

use crate::auth::Identity;
use crate::cli::CommitCommand;
use crate::client::{BitbucketClient, ClientError};
use crate::context::{authenticated_client, client_error_to_cli, print_json, split_repository};
use crate::error::CliError;

/// Dispatches a `CommitCommand` variant to the appropriate Bitbucket API call.
pub fn run(command: CommitCommand, select: cli_fields::Select<'_>, identity: &Identity) -> Result<(), CliError> {
    let client = authenticated_client(identity)?;
    match command {
        CommitCommand::List { repository, revision, path, page } => {
            print_json(&list_commits(&client, &repository, &revision, path.as_deref(), page)?, select)
        }
        CommitCommand::ChangedFiles { repository, commit, page } => {
            print_json(&changed_files(&client, &repository, &commit, page)?, select)
        }
        CommitCommand::Diff { repository, commit, context, path } => {
            print!("{}", commit_diff(&client, &repository, &commit, context, path.as_deref())?);
            Ok(())
        }
    }
}

fn list_commits(client: &BitbucketClient, repository: &str, revision: &str, path: Option<&str>, page: Option<u32>) -> Result<Value, CliError> {
    let (workspace, repo_slug) = split_repository(repository)?;
    client
        .list_commits(workspace, repo_slug, revision, path, page)
        .map_err(|e| commit_error(e, repository, revision))
}

fn changed_files(client: &BitbucketClient, repository: &str, commit: &str, page: Option<u32>) -> Result<Value, CliError> {
    let (workspace, repo_slug) = split_repository(repository)?;
    check_single_commit(repository, commit)?;
    client
        .list_commit_changed_files(workspace, repo_slug, commit, page)
        .map_err(|e| commit_error(e, repository, commit))
}

fn commit_diff(client: &BitbucketClient, repository: &str, commit: &str, context: Option<u32>, path: Option<&str>) -> Result<String, CliError> {
    let (workspace, repo_slug) = split_repository(repository)?;
    check_single_commit(repository, commit)?;
    client
        .get_commit_diff(workspace, repo_slug, commit, context, path)
        .map_err(|e| commit_error(e, repository, commit))
}

/// Refuses `A..B`: Bitbucket reads it in the opposite order to git, so
/// `old..new` would silently answer with no changes. No branch or tag name contains `..`.
fn check_single_commit(repository: &str, commit: &str) -> Result<(), CliError> {
    if commit.contains("..") {
        return Err(CliError::CommitRangeNotSupported { repository: repository.to_string(), value: commit.to_string() });
    }
    Ok(())
}

/// A 404 means the revision or the repository is missing; Bitbucket's body for
/// it can be a whole HTML page, so it is not shown.
fn commit_error(error: ClientError, repository: &str, revision: &str) -> CliError {
    match error {
        ClientError::Status { status: 404, .. } => CliError::RevisionNotFound {
            repository: repository.to_string(),
            revision: revision.to_string(),
        },
        other => client_error_to_cli(other),
    }
}

#[cfg(test)]
#[path = "../tests/commands/commit_tests.rs"]
mod tests;
