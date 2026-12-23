//! Handler for the `commit` command group.

use serde_json::Value;

use crate::auth::Identity;
use crate::cli::{CommitCommand, CommitSelection};
use crate::client::{BitbucketClient, ClientError};
use crate::context::{authenticated_client, client_error_to_cli, print_json, split_repository};
use crate::endpoints::Changes;
use crate::error::CliError;

/// Dispatches a `CommitCommand` variant to the appropriate Bitbucket API call.
pub fn run(command: CommitCommand, select: cli_fields::Select<'_>, identity: &Identity) -> Result<(), CliError> {
    let client = authenticated_client(identity)?;
    match command {
        CommitCommand::List { repository, revision, path, page } => {
            print_json(&list_commits(&client, &repository, &revision, path.as_deref(), page)?, select)
        }
        CommitCommand::ChangedFiles { repository, selection, page } => {
            print_json(&changed_files(&client, &repository, changes(&selection)?, page)?, select)
        }
        CommitCommand::Diff { repository, selection, context, path } => {
            print!("{}", commit_diff(&client, &repository, changes(&selection)?, context, path.as_deref())?);
            Ok(())
        }
    }
}

/// The changes the arguments ask for. clap already requires exactly one of the
/// two forms, so the last arm is unreachable.
fn changes(selection: &CommitSelection) -> Result<Changes<'_>, CliError> {
    match (&selection.commit, &selection.from, &selection.to) {
        (Some(commit), None, None) => Ok(Changes::OfCommit(commit)),
        (None, Some(from), Some(to)) => Ok(Changes::Between { from, to, only_changes_of_to: selection.only_changes_of_to }),
        _ => Err(CliError::Internal("neither one commit nor both --from and --to reached the command".to_string())),
    }
}

fn list_commits(client: &BitbucketClient, repository: &str, revision: &str, path: Option<&str>, page: Option<u32>) -> Result<Value, CliError> {
    let (workspace, repo_slug) = split_repository(repository)?;
    client
        .list_commits(workspace, repo_slug, revision, path, page)
        .map_err(|e| commit_error(e, repository, revision))
}

fn changed_files(client: &BitbucketClient, repository: &str, changes: Changes<'_>, page: Option<u32>) -> Result<Value, CliError> {
    let (workspace, repo_slug) = split_repository(repository)?;
    check_no_ranges(repository, changes)?;
    client
        .list_commit_changed_files(workspace, repo_slug, changes, page)
        .map_err(|e| changes_error(e, repository, changes))
}

fn commit_diff(client: &BitbucketClient, repository: &str, changes: Changes<'_>, context: Option<u32>, path: Option<&str>) -> Result<String, CliError> {
    let (workspace, repo_slug) = split_repository(repository)?;
    check_no_ranges(repository, changes)?;
    client
        .get_commit_diff(workspace, repo_slug, changes, context, path)
        .map_err(|e| changes_error(e, repository, changes))
}

/// Refuses `A..B`: Bitbucket reads it in the opposite order to git, so
/// `old..new` would silently answer with no changes. No branch or tag name
/// contains `..`.
fn check_no_ranges(repository: &str, changes: Changes<'_>) -> Result<(), CliError> {
    let revisions = match changes {
        Changes::OfCommit(commit) => vec![commit],
        Changes::Between { from, to, .. } => vec![from, to],
    };
    match revisions.into_iter().find(|revision| revision.contains("..")) {
        Some(range) => Err(CliError::CommitRangeNotSupported { repository: repository.to_string(), value: range.to_string() }),
        None => Ok(()),
    }
}

/// `commit_error` for one commit; for a comparison, Bitbucket's 404 does not
/// say which of the two revisions is missing, so both are named.
fn changes_error(error: ClientError, repository: &str, changes: Changes<'_>) -> CliError {
    match (changes, error) {
        (Changes::OfCommit(commit), error) => commit_error(error, repository, commit),
        (Changes::Between { from, to, .. }, ClientError::Status { status: 404, .. }) => CliError::ComparedRevisionNotFound {
            repository: repository.to_string(),
            from: from.to_string(),
            to: to.to_string(),
        },
        (_, error) => client_error_to_cli(error),
    }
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
