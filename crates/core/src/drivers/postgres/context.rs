//! What a tab's session holds that an export has to take over (docs/PROJECT.md 3.3).

use sqlx::{PgConnection, Row as _};

use crate::SessionContext;

/// The settings that change which rows a statement returns or how they are written.
// @NOTE: `role` goes last: it is what `$user` in the search path stands for.
const CARRIED: [(&str, &str); 4] = [
    ("search_path", "SHOW search_path"),
    ("datestyle", "SHOW datestyle"),
    ("timezone", "SHOW timezone"),
    ("role", "SHOW role"),
];

const NO_ROLE: &str = "none";

const TEMPORARY_SQL: &str = "SELECT relname::text FROM pg_class \
     WHERE relnamespace = pg_my_temp_schema() AND relkind IN ('r', 'p', 'v', 'm')";

/// Inside a transaction only `SHOW` runs: a `SELECT` would take its snapshot and make a later
/// `SET TRANSACTION ISOLATION LEVEL` fail. The export warns about the transaction anyway.
pub(super) async fn read(
    connection: &mut PgConnection,
    in_transaction: bool,
) -> Result<SessionContext, sqlx::Error> {
    let mut context = SessionContext::default();
    for (name, show) in CARRIED {
        let row = sqlx::raw_sql(show).fetch_one(&mut *connection).await?;
        let value: String = row.try_get(0)?;
        if name != "role" || value != NO_ROLE {
            context.settings.push((name.to_owned(), value));
        }
    }
    if !in_transaction {
        context.temporary_objects = sqlx::query_scalar(TEMPORARY_SQL)
            .fetch_all(connection)
            .await?;
    }
    Ok(context)
}

/// Sets only what differs: an export of a tab that changed nothing changes nothing, which matters
/// where a pooler shares the server connection with other programs.
const ADOPT: &str =
    "SELECT set_config($1, $2, false) WHERE current_setting($1) IS DISTINCT FROM $2";

pub(super) async fn adopt(
    connection: &mut PgConnection,
    context: &SessionContext,
) -> Result<(), sqlx::Error> {
    for (name, value) in &context.settings {
        sqlx::query(ADOPT)
            .bind(name)
            .bind(value)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}
