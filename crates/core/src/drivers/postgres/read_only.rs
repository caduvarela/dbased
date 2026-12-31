//! A read-only connection asks for it as it starts, never with `SET`: behind a pooler that shares
//! server connections, a `SET` would make other programs read only too (docs/PROJECT.md 32.3).

use dbased_commands::CoreSentence;
use sqlx::error::DatabaseError;
use sqlx::postgres::PgConnectOptions;
use sqlx::{PgConnection, Row};

use super::errors::map_sqlx_error;
use crate::CoreError;

const SHOW: &str = "SHOW default_transaction_read_only";
/// What PgBouncer answers to a startup parameter it does not know.
const PROTOCOL_VIOLATION: &str = "08P01";
const UNSUPPORTED: &str = "unsupported startup parameter";
/// What RDS Proxy answers to the `options` parameter.
const NOT_SUPPORTED: &str = "0A000";

/// What answered did not take the setting, so writes cannot be ruled out.
#[derive(Debug, thiserror::Error)]
#[error("{}", CoreSentence::ReadOnlyPooler.english())]
pub(super) struct Unguarded;

pub(super) fn ask(options: PgConnectOptions) -> PgConnectOptions {
    options.options([("default_transaction_read_only", "on")])
}

/// Asked of every new connection, because a pooler can be set to drop the parameter unheard.
pub(super) async fn check(
    connection: &mut PgConnection,
    read_only: bool,
) -> Result<(), sqlx::Error> {
    if !read_only {
        return Ok(());
    }
    let row = sqlx::raw_sql(SHOW).fetch_one(connection).await?;
    let setting: String = row.try_get(0)?;
    match setting == "on" {
        true => Ok(()),
        false => Err(sqlx::Error::Configuration(Box::new(Unguarded))),
    }
}

/// Whether what answered takes no such parameter, which is what a pooler does.
pub(super) fn is_pooler_refusal(error: &dyn DatabaseError) -> bool {
    match error.code().as_deref() {
        // @NOTE: PgBouncer uses this code for much else, a wrong password among it.
        Some(PROTOCOL_VIOLATION) => error.message().contains(UNSUPPORTED),
        Some(NOT_SUPPORTED) => true,
        _ => false,
    }
}

pub(super) fn connect_error(error: sqlx::Error, read_only: bool) -> CoreError {
    let refused = read_only && error.as_database_error().is_some_and(is_pooler_refusal);
    match refused {
        true => unguarded(),
        false => map_sqlx_error(error),
    }
}

pub(super) fn unguarded() -> CoreError {
    CoreError::Connection(CoreSentence::ReadOnlyPooler.english().into())
}
