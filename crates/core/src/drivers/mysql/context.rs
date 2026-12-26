//! What a tab's session holds that an export has to take over (docs/PROJECT.md 3.3).

use sqlx::{MySql, MySqlConnection, QueryBuilder, Row as _};

use super::quote_identifier;
use crate::SessionContext;

const DATABASE: &str = "database";

// @NOTE: it reads no table, so it starts no snapshot in the user's transaction.
const READ_SQL: &str = "SELECT DATABASE(), @@session.sql_mode, @@session.time_zone";

/// Temporary tables are left out: the server lists them nowhere.
pub(super) async fn read(connection: &mut MySqlConnection) -> Result<SessionContext, sqlx::Error> {
    let row = sqlx::raw_sql(READ_SQL).fetch_one(connection).await?;
    let mut context = SessionContext::default();
    // @NOTE: the server labels some of these as binary strings.
    if let Some(database) = row.try_get_unchecked::<Option<String>, _>(0)? {
        context.settings.push((DATABASE.to_owned(), database));
    }
    for (index, name) in [(1, "sql_mode"), (2, "time_zone")] {
        let value = row.try_get_unchecked::<String, _>(index)?;
        context.settings.push((name.to_owned(), value));
    }
    Ok(context)
}

pub(super) async fn adopt(
    connection: &mut MySqlConnection,
    context: &SessionContext,
) -> Result<(), sqlx::Error> {
    for (name, value) in &context.settings {
        let statement = match name.as_str() {
            // @NOTE: the server does not prepare `USE`, so the text goes out as it is, with
            // the name quoted as an identifier.
            DATABASE => {
                let mut using = QueryBuilder::<MySql>::new("USE ");
                using.push(quote_identifier(value));
                sqlx::raw_sql(using.into_sql())
                    .execute(&mut *connection)
                    .await?;
                continue;
            }
            "sql_mode" => "SET SESSION sql_mode = ?",
            "time_zone" => "SET SESSION time_zone = ?",
            _ => continue,
        };
        sqlx::query(statement)
            .bind(value)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}
