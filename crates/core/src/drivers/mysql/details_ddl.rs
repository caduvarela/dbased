//! The server's own `SHOW CREATE` statements (docs/PROJECT.md 19.6).

use dbased_commands::{Ddl, DdlGap, DdlNote, DdlOrigin, DetailUnavailable, Details};
use sqlx::mysql::{MySql, MySqlRow};
use sqlx::{MySqlConnection, QueryBuilder};

use super::details_text::{shown_text, terminated};
use super::details_triggers::{source, visible_triggers};
use super::errors::map_sqlx_error;
use super::quote_identifier;
use crate::{CoreError, TableRef};

pub(super) async fn relation(
    connection: &mut MySqlConnection,
    table: &TableRef,
    is_view: bool,
) -> Result<Details, CoreError> {
    let keyword = if is_view { "VIEW" } else { "TABLE" };
    let row = show_create(connection, keyword, &table.schema, &table.name).await?;
    let statement = shown_text(&row, 1)?;
    let Some(statement) = statement else {
        return Ok(Details::Unavailable(DetailUnavailable::SourceHidden));
    };
    let mut ddl = Ddl {
        sql: terminated(&statement),
        origin: DdlOrigin::Server,
        gaps: Vec::new(),
        notes: Vec::new(),
    };
    if !is_view {
        add_triggers(connection, table, &mut ddl).await?;
    }
    Ok(Details::Ddl(ddl))
}

// @NOTE: `SHOW CREATE TABLE` leaves the triggers out.
async fn add_triggers(
    connection: &mut MySqlConnection,
    table: &TableRef,
    ddl: &mut Ddl,
) -> Result<(), CoreError> {
    let Some(triggers) = visible_triggers(connection, table).await? else {
        ddl.gaps.push(DdlGap::TriggersHidden);
        ddl.sql = format!("{}{}", incomplete_header(table), ddl.sql);
        return Ok(());
    };
    let connection_mode = connection_sql_mode(connection).await?;
    for trigger in &triggers {
        let (name, source) = source(connection, table, trigger).await?;
        ddl.sql.push_str("\n\n");
        ddl.sql.push_str(&terminated(&source.statement));
        ddl.notes
            .extend(mode_note(name, source.sql_mode, &connection_mode));
    }
    Ok(())
}

/// Line breaks in a name would end the comment and turn the rest into SQL.
fn incomplete_header(table: &TableRef) -> String {
    let name = format!(
        "{}.{}",
        quote_identifier(&table.schema),
        quote_identifier(&table.name)
    )
    .replace(['\r', '\n'], " ");
    format!(
        "-- INCOMPLETE: this does not recreate everything {name} has. Missing:\n\
         --   triggers: the database does not show them to this user\n"
    )
}

pub(super) async fn routine(
    connection: &mut MySqlConnection,
    schema: &str,
    name: &str,
    procedure: bool,
) -> Result<Details, CoreError> {
    let keyword = if procedure { "PROCEDURE" } else { "FUNCTION" };
    let row = show_create(connection, keyword, schema, name).await?;
    let Some(statement) = shown_text(&row, 2)? else {
        return Ok(Details::Unavailable(DetailUnavailable::SourceHidden));
    };
    let mode = shown_text(&row, 1)?.unwrap_or_default();
    let connection_mode = connection_sql_mode(connection).await?;
    Ok(Details::Ddl(Ddl {
        sql: terminated(&statement),
        origin: DdlOrigin::Server,
        gaps: Vec::new(),
        notes: mode_note(name.to_owned(), mode, &connection_mode)
            .into_iter()
            .collect(),
    }))
}

async fn show_create(
    connection: &mut MySqlConnection,
    keyword: &'static str,
    schema: &str,
    name: &str,
) -> Result<MySqlRow, CoreError> {
    let mut builder = QueryBuilder::<MySql>::new("SHOW CREATE ");
    builder.push(keyword);
    builder.push(" ");
    builder.push(quote_identifier(schema));
    builder.push(".");
    builder.push(quote_identifier(name));
    builder
        .build()
        .fetch_one(connection)
        .await
        .map_err(map_sqlx_error)
}

/// The mode user SQL runs under: a tab's session is put on the server's global one.
pub(super) async fn connection_sql_mode(
    connection: &mut MySqlConnection,
) -> Result<String, CoreError> {
    sqlx::query_scalar::<_, String>("SELECT CAST(@@GLOBAL.sql_mode AS CHAR)")
        .fetch_one(connection)
        .await
        .map_err(map_sqlx_error)
}

pub(super) fn mode_note(object: String, mode: String, connection_mode: &str) -> Option<DdlNote> {
    (mode != connection_mode).then_some(DdlNote::SqlMode { object, mode })
}
