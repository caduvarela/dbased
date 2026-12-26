//! What a tab's session holds that an export has to take over (docs/PROJECT.md 3.3): the
//! attached databases, and the temporary tables it cannot.

use sqlx::{Row as _, SqliteConnection};

use crate::SessionContext;

const TEMPORARY_SQL: &str = "SELECT name FROM temp.sqlite_schema WHERE type IN ('table', 'view')";

pub(super) async fn read(connection: &mut SqliteConnection) -> Result<SessionContext, sqlx::Error> {
    let mut context = SessionContext {
        settings: Vec::new(),
        temporary_objects: sqlx::query_scalar(TEMPORARY_SQL)
            .fetch_all(&mut *connection)
            .await?,
    };
    for row in sqlx::raw_sql("PRAGMA database_list")
        .fetch_all(connection)
        .await?
    {
        let name: String = row.try_get("name")?;
        let file: String = row.try_get("file")?;
        // @NOTE: an attached database without a file lives in this connection only.
        if name != "main" && name != "temp" && !file.is_empty() {
            context.settings.push((name, file));
        }
    }
    Ok(context)
}

/// Attaches the same files under the same names.
pub(super) async fn adopt(
    connection: &mut SqliteConnection,
    context: &SessionContext,
) -> Result<(), sqlx::Error> {
    for (name, file) in &context.settings {
        sqlx::query("ATTACH DATABASE ? AS ?")
            .bind(file)
            .bind(name)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}
