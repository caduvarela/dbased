use std::time::Duration;

use sqlx::SqliteConnection;
use tokio::time::timeout;

use super::errors::{database_error_info, is_generic_error, is_io_error};
use crate::TransactionControl;

/// Statements that never begin or end a transaction when they succeed.
const STATE_PRESERVING_KEYWORDS: &[&str] = &[
    "select", "insert", "update", "delete", "replace", "with", "values", "create", "drop", "alter",
    "pragma", "explain", "analyze", "reindex", "attach", "detach", "vacuum",
];

/// Statements with which the user ends a transaction on purpose.
const ENDING_KEYWORDS: &[&str] = &["commit", "end", "rollback", "release"];

/// Whether the session sits inside a user transaction. sqlx only counts its own transaction API,
/// so the driver tracks it (docs/PROJECT.md 12.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TransactionState {
    Idle,
    InTransaction,
    /// The probe could not tell.
    Unknown,
}

impl TransactionState {
    /// After DBased's own `control` succeeded.
    pub(super) fn after_control(control: TransactionControl) -> Self {
        match control {
            TransactionControl::Begin => Self::InTransaction,
            TransactionControl::Commit | TransactionControl::Rollback => Self::Idle,
        }
    }

    /// Unknown counts as inside a transaction: skipping an interrupt only costs time,
    /// interrupting could undo the user's work.
    pub(super) fn protects_user_work(self) -> bool {
        self != Self::Idle
    }
}

pub(super) fn can_change_state(keyword: &str) -> bool {
    !STATE_PRESERVING_KEYWORDS.contains(&keyword)
}

/// SQLite rolls back a whole transaction on its own after some failures, such as an interrupted
/// write. The user must be told.
pub(super) fn rolled_back_implicitly(
    before: TransactionState,
    after: TransactionState,
    keyword: &str,
) -> bool {
    before == TransactionState::InTransaction
        && after == TransactionState::Idle
        && !ENDING_KEYWORDS.contains(&keyword)
}

/// `BEGIN` only succeeds outside a transaction, and is then undone at once: a deferred
/// transaction takes no lock and the pair leaves the change counters alone. `Err` means the
/// connection cannot be trusted any more and must be released.
pub(super) async fn probe_transaction_state(
    connection: &mut SqliteConnection,
    limit: Duration,
) -> Result<TransactionState, ()> {
    let probing = begin_and_undo(connection);
    timeout(limit, probing).await.map_err(|_| ())?
}

async fn begin_and_undo(connection: &mut SqliteConnection) -> Result<TransactionState, ()> {
    match sqlx::raw_sql("BEGIN").execute(&mut *connection).await {
        Ok(_) => {
            // @NOTE: a transaction DBased opened must never outlive the probe.
            sqlx::raw_sql("ROLLBACK")
                .execute(connection)
                .await
                .map_err(|_| ())?;
            Ok(TransactionState::Idle)
        }
        Err(sqlx::Error::Database(error)) => {
            let info = database_error_info(error.as_ref());
            if is_generic_error(&info) {
                return Ok(TransactionState::InTransaction);
            }
            if is_io_error(&info) {
                return Err(());
            }
            Ok(TransactionState::Unknown)
        }
        Err(_) => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::{AssertSqlSafe, Connection as _};
    use tempfile::TempDir;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(5);

    async fn connection() -> (TempDir, SqliteConnection) {
        let directory = tempfile::tempdir().unwrap();
        let options = SqliteConnectOptions::new()
            .filename(directory.path().join("probe.db"))
            .create_if_missing(true);
        let connection = SqliteConnection::connect_with(&options).await.unwrap();
        (directory, connection)
    }

    async fn run(connection: &mut SqliteConnection, sql: &str) -> Result<(), sqlx::Error> {
        sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
            .execute(connection)
            .await
            .map(drop)
    }

    #[tokio::test]
    async fn the_probe_follows_transactions_and_savepoints() {
        use TransactionState::{Idle, InTransaction};
        let (_directory, mut connection) = connection().await;
        run(&mut connection, "CREATE TABLE t (a UNIQUE)")
            .await
            .unwrap();

        for (sql, succeeds, expected) in [
            ("SELECT 1", true, Idle),
            ("BEGIN", true, InTransaction),
            ("INSERT INTO t VALUES (1)", true, InTransaction),
            ("INSERT INTO t VALUES (1)", false, InTransaction),
            ("COMMIT", true, Idle),
            ("COMMIT", false, Idle),
            ("SAVEPOINT s", true, InTransaction),
            ("RELEASE s", true, Idle),
            ("BEGIN IMMEDIATE", true, InTransaction),
            ("SAVEPOINT s", true, InTransaction),
            ("RELEASE s", true, InTransaction),
            ("END", true, Idle),
            ("BEGIN", true, InTransaction),
            ("INSERT OR ROLLBACK INTO t VALUES (1)", false, Idle),
        ] {
            let ran = run(&mut connection, sql).await;
            assert_eq!(ran.is_ok(), succeeds, "{sql}");
            // @NOTE: probed twice because the probe itself must not change the answer.
            for _ in 0..2 {
                let state = probe_transaction_state(&mut connection, LIMIT).await;
                assert_eq!(state, Ok(expected), "{sql}");
            }
        }
    }

    #[tokio::test]
    async fn the_probe_leaves_the_change_counters_alone() {
        let (_directory, mut connection) = connection().await;
        run(&mut connection, "CREATE TABLE t (a)").await.unwrap();
        run(&mut connection, "INSERT INTO t VALUES (1), (2), (3)")
            .await
            .unwrap();
        let counters = "SELECT last_insert_rowid(), changes(), total_changes()";
        let read = sqlx::query_as::<_, (i64, i64, i64)>(counters);
        let before = read.fetch_one(&mut connection).await.unwrap();

        probe_transaction_state(&mut connection, LIMIT)
            .await
            .unwrap();

        let read = sqlx::query_as::<_, (i64, i64, i64)>(counters);
        let after = read.fetch_one(&mut connection).await.unwrap();
        assert_eq!(before, (3, 3, 3));
        assert_eq!(after, before);
    }

    #[test]
    fn only_a_rollback_the_user_did_not_ask_for_is_implicit() {
        use TransactionState::{Idle, InTransaction, Unknown};
        assert!(rolled_back_implicitly(InTransaction, Idle, "insert"));
        for keyword in ENDING_KEYWORDS {
            assert!(!rolled_back_implicitly(InTransaction, Idle, keyword));
        }
        assert!(!rolled_back_implicitly(Idle, Idle, "insert"));
        assert!(!rolled_back_implicitly(
            InTransaction,
            InTransaction,
            "insert"
        ));
        assert!(!rolled_back_implicitly(Unknown, Idle, "insert"));
    }

    #[test]
    fn transaction_control_can_change_the_state() {
        for keyword in [
            "begin",
            "commit",
            "end",
            "rollback",
            "savepoint",
            "release",
            "",
        ] {
            assert!(can_change_state(keyword), "{keyword}");
        }
        assert!(!can_change_state("select"));
        assert!(TransactionState::Unknown.protects_user_work());
    }
}
