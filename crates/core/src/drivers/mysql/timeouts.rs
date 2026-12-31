//! A pause counts against `max_execution_time`, so a session or a statement with one does not
//! keep it open (docs/PROJECT.md 26.1).

use dbased_sql::{Dialect, first_keyword, is_clearly_read_only};
use sqlx::{MySqlConnection, Row as _};

/// Words of a statement that has its own limit, or that asks about the statement before it,
/// which the question to the server would replace.
const UNASKED: [&str; 5] = [
    "max_execution_time",
    "row_count",
    "found_rows",
    "warning_count",
    "error_count",
];

/// Whether `sql` is ended at its portion without asking the server.
pub(super) fn closes_unasked(sql: &str) -> bool {
    let lower = sql.to_ascii_lowercase();
    // @NOTE: `SHOW WARNINGS` and its kind are small and also about the statement before.
    first_keyword(sql, Dialect::MySql) == "show" || UNASKED.iter().any(|word| lower.contains(word))
}

/// Whether the answer must be asked again after `sql`: a setting, or anything that is not
/// plainly a read. A function can still change it unseen.
pub(super) fn may_change_one(sql: &str) -> bool {
    !is_clearly_read_only(sql, Dialect::MySql)
        || sql.to_ascii_lowercase().contains("max_execution_time")
}

pub(super) async fn is_limited(connection: &mut MySqlConnection) -> Result<bool, sqlx::Error> {
    let answer = sqlx::raw_sql("SELECT @@SESSION.max_execution_time")
        .fetch_one(connection)
        .await?;
    Ok(answer.try_get::<u64, _>(0)? != 0)
}
