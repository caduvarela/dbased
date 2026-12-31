//! The server's own text for a trigger, an event or an account (docs/PROJECT.md 33.2).

use dbased_commands::{Ddl, DdlNote, DdlOrigin, DetailUnavailable, Details};
use sqlx::Row as _;
use sqlx::mysql::{MySql, MySqlDatabaseError, MySqlRow};
use sqlx::{MySqlConnection, QueryBuilder};

use super::details_ddl::{connection_sql_mode, mode_note};
use super::details_passwords::without_passwords;
use super::details_text::{shown_text, terminated};
use super::errors::map_sqlx_error;
use super::quote_identifier;
use crate::CoreError;

/// Access denied to the database, to the account, to a table, and for lack of a privilege.
const DENIED: [u16; 4] = [1044, 1045, 1142, 1227];

/// `None` when the server says this user may not see it.
async fn show(
    connection: &mut MySqlConnection,
    statement: &str,
) -> Result<Option<Vec<MySqlRow>>, CoreError> {
    let mut builder = QueryBuilder::<MySql>::new("SHOW ");
    builder.push(statement);
    match builder.build().fetch_all(connection).await {
        Ok(rows) => Ok(Some(rows)),
        Err(error) if is_denied(&error) => Ok(None),
        Err(error) => Err(map_sqlx_error(error)),
    }
}

fn is_denied(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(|error| error.try_downcast_ref::<MySqlDatabaseError>())
        .is_some_and(|error| DENIED.contains(&error.number()))
}

fn qualified(schema: &str, name: &str) -> String {
    format!("{}.{}", quote_identifier(schema), quote_identifier(name))
}

fn hidden() -> Details {
    Details::Unavailable(DetailUnavailable::SourceHidden)
}

fn server_ddl(sql: String, notes: Vec<DdlNote>) -> Details {
    Details::Ddl(Ddl {
        sql,
        origin: DdlOrigin::Server,
        gaps: Vec::new(),
        notes,
    })
}

pub(super) async fn trigger(
    connection: &mut MySqlConnection,
    schema: &str,
    name: &str,
) -> Result<Details, CoreError> {
    let statement = format!("CREATE TRIGGER {}", qualified(schema, name));
    let Some(rows) = show(connection, &statement).await? else {
        return Ok(hidden());
    };
    // @NOTE: trigger, `sql_mode`, statement.
    let Some((mode, source)) = mode_and_source(rows.first(), 1, 2)? else {
        return Ok(hidden());
    };
    let connection_mode = connection_sql_mode(connection).await?;
    let notes = mode_note(name.to_owned(), mode, &connection_mode);
    Ok(server_ddl(terminated(&source), notes.into_iter().collect()))
}

pub(super) async fn event(
    connection: &mut MySqlConnection,
    schema: &str,
    name: &str,
) -> Result<Details, CoreError> {
    let statement = format!("CREATE EVENT {}", qualified(schema, name));
    let Some(rows) = show(connection, &statement).await? else {
        return Ok(hidden());
    };
    // @NOTE: event, `sql_mode`, time zone, statement.
    let Some((mode, source)) = mode_and_source(rows.first(), 1, 3)? else {
        return Ok(hidden());
    };
    let time_zone = match rows.first() {
        Some(row) => shown_text(row, 2)?,
        None => None,
    };
    let connection_mode = connection_sql_mode(connection).await?;
    let global_zone = sqlx::query_scalar::<_, String>("SELECT CAST(@@GLOBAL.time_zone AS CHAR)")
        .fetch_one(connection)
        .await
        .map_err(map_sqlx_error)?;
    let mut sql = terminated(&source);
    // @NOTE: the times of the schedule are written in the zone the event was created in.
    if let Some(zone) = time_zone.filter(|zone| *zone != global_zone) {
        let zone = zone.replace(['\r', '\n'], " ");
        sql = format!("-- The times are in the time zone {zone}\n{sql}");
    }
    let notes = mode_note(name.to_owned(), mode, &connection_mode);
    Ok(server_ddl(sql, notes.into_iter().collect()))
}

fn mode_and_source(
    row: Option<&MySqlRow>,
    mode_column: usize,
    source_column: usize,
) -> Result<Option<(String, String)>, CoreError> {
    let Some(row) = row else {
        return Ok(None);
    };
    let mode = shown_text(row, mode_column)?.unwrap_or_default();
    Ok(shown_text(row, source_column)?.map(|source| (mode, source)))
}

/// The grants of a user or role. `SHOW CREATE USER` can answer the password hash, so it is
/// never sent.
pub(super) async fn account(
    connection: &mut MySqlConnection,
    name: &str,
    host: Option<&str>,
) -> Result<Details, CoreError> {
    let statement = format!(
        "GRANTS FOR {}@{}",
        quote_identifier(name),
        quote_identifier(host.unwrap_or("%"))
    );
    let Some(rows) = show(connection, &statement).await? else {
        return Ok(hidden());
    };
    let mut sql = "-- The password is not shown\n".to_owned();
    for row in &rows {
        if let Some(grant) = lossy_text(row)? {
            sql.push_str(&terminated(&without_passwords(&grant)));
            sql.push('\n');
        }
    }
    Ok(server_ddl(sql, vec![DdlNote::PasswordNotShown]))
}

// @NOTE: an old server can print a hash that is not UTF-8, which is cut anyway.
fn lossy_text(row: &MySqlRow) -> Result<Option<String>, CoreError> {
    let bytes = row
        .try_get_unchecked::<Option<Vec<u8>>, _>(0)
        .map_err(|error| CoreError::Protocol(format!("cannot read a grant: {error}")))?;
    Ok(bytes.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
}
