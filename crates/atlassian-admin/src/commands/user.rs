//! Handler for the `user` command group.

use crate::cli::UserCommand;
use crate::context::{authenticated_client, client_error_to_cli, print_json};
use crate::error::CliError;

/// Dispatches a `UserCommand` variant to the appropriate Admin API call.
pub fn run(command: UserCommand, select: cli_fields::Select<'_>) -> Result<(), CliError> {
    match command {
        UserCommand::Get { account_id } => {
            let value = authenticated_client()?
                .get_user(&account_id)
                .map_err(client_error_to_cli)?;
            // Exempt: a single profile object, fixed shape.
            print_json(&value, select.or_all())
        }
        UserCommand::List { cursor } => {
            let value = authenticated_client()?
                .list_users(cursor.as_deref())
                .map_err(client_error_to_cli)?;
            // Mandatory: paginated collection, size scales with org membership.
            print_json(&value, select)
        }
    }
}
