//! A pause counts against `statement_timeout` and `transaction_timeout`, so a session with
//! one of them does not keep a statement open (docs/PROJECT.md 26.1).

use sqlx::{PgConnection, Row as _};

/// The first server version with `transaction_timeout`.
const HAS_TRANSACTION_TIMEOUT: u32 = 170_000;

/// Whether `sql` itself may set a timer while it runs.
pub(super) fn may_set_one(sql: &str) -> bool {
    sql.to_ascii_lowercase().contains("set_config")
}

// @NOTE: asked before each such statement, since a `SET` or a function may have changed it.
// `SHOW` takes no snapshot, so it does not get in the way of a following `SET TRANSACTION`.
pub(super) async fn is_limited(connection: &mut PgConnection) -> Result<bool, sqlx::Error> {
    let newer = connection
        .server_version_num()
        .is_some_and(|version| version >= HAS_TRANSACTION_TIMEOUT);
    let question = if newer {
        "SHOW statement_timeout; SHOW transaction_timeout"
    } else {
        "SHOW statement_timeout"
    };
    let answers = sqlx::raw_sql(question).fetch_all(connection).await?;
    for answer in answers {
        if answer.try_get::<String, _>(0)? != "0" {
            return Ok(true);
        }
    }
    Ok(false)
}
