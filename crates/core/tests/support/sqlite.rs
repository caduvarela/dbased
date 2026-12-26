//! Shared by the SQLite test binaries.

use std::path::PathBuf;

use dbased_commands::{ColumnMeta, Value};
use dbased_core::drivers::sqlite::{SqliteConfig, SqliteDriver};
use dbased_core::{
    Driver, DriverFactory, RowSink, RowSinkMessage, Session, StatementOutcome, StatementStatus,
    UserSql,
};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection as _, SqliteConnection};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

pub struct Database {
    pub directory: TempDir,
    pub path: PathBuf,
}

impl Database {
    /// An empty database file, created outside the driver, which never creates one.
    pub async fn create() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("database.db");
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let connection = SqliteConnection::connect_with(&options).await.unwrap();
        connection.close().await.unwrap();
        Self { directory, path }
    }

    pub fn config(&self) -> SqliteConfig {
        SqliteConfig::new(&self.path)
    }

    pub async fn driver(&self) -> Box<dyn Driver> {
        SqliteDriver::connect(self.config()).await.unwrap()
    }
}

pub struct Run {
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<Vec<Value>>,
    pub outcome: StatementOutcome,
}

impl Run {
    pub fn column_names(&self) -> Vec<&str> {
        self.columns
            .iter()
            .map(|column| column.name.as_str())
            .collect()
    }

    pub fn error_message(&self) -> &str {
        &self.outcome.server_error.as_ref().unwrap().message
    }
}

pub async fn run(session: &mut Box<dyn Session>, sql: &str) -> Run {
    run_with(session, sql, CancellationToken::new()).await
}

pub async fn run_with(session: &mut Box<dyn Session>, sql: &str, token: CancellationToken) -> Run {
    let (sink, mut receiver) = RowSink::channel(64);
    let collect = async {
        let mut columns = None;
        let mut rows = Vec::new();
        let mut last = None;
        while let Some(message) = receiver.recv().await {
            match message {
                RowSinkMessage::Columns(found) => {
                    assert!(
                        columns.is_none() && rows.is_empty(),
                        "columns come first, once"
                    );
                    columns = Some(found);
                }
                RowSinkMessage::Row(values) => rows.push(values),
                RowSinkMessage::Outcome(outcome) => last = Some(outcome),
                RowSinkMessage::Origins(_) => {}
                RowSinkMessage::Paused => panic!("no portion was asked for"),
            }
        }
        (columns.unwrap(), rows, last.unwrap())
    };
    let (executed, (columns, rows, sent)) =
        tokio::join!(session.execute(UserSql::new(sql), sink, token), collect);
    let outcome = executed.unwrap();
    assert_eq!(outcome, sent);
    Run {
        columns,
        rows,
        outcome,
    }
}

/// Runs a statement that must succeed.
pub async fn succeed(session: &mut Box<dyn Session>, sql: &str) -> Run {
    let result = run(session, sql).await;
    assert_eq!(
        result.outcome.status,
        StatementStatus::Completed,
        "{sql}: {:?}",
        result.outcome.server_error
    );
    result
}

pub async fn count(session: &mut Box<dyn Session>, table: &str) -> i64 {
    let result = succeed(session, &format!("SELECT count(*) FROM {table}")).await;
    let Value::Int(count) = result.rows[0][0] else {
        panic!("count(*) is an integer");
    };
    count
}
