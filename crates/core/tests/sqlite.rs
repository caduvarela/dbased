#![allow(clippy::unwrap_used, clippy::expect_used)]

//! SQLite driver acceptance tests (docs/PROJECT.md 12.13). No container is needed: every test
//! works on its own file in a temporary directory.

use std::path::{Path, PathBuf};

use dbased_commands::{ColumnMeta, Value};
use dbased_core::drivers::sqlite::{SqliteConfig, SqliteDriver};
use dbased_core::{
    CoreError, Driver, DriverFactory, RowSink, RowSinkMessage, Session, SessionHealth,
    StatementOutcome, StatementStatus, TableRef, UserSql,
};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection as _, SqliteConnection};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

struct Database {
    directory: TempDir,
    path: PathBuf,
}

impl Database {
    /// An empty database file, created outside the driver, which never creates one.
    async fn create() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("database.db");
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let connection = SqliteConnection::connect_with(&options).await.unwrap();
        connection.close().await.unwrap();
        Self { directory, path }
    }

    fn config(&self) -> SqliteConfig {
        SqliteConfig::new(&self.path)
    }

    async fn driver(&self) -> Box<dyn Driver> {
        SqliteDriver::connect(self.config()).await.unwrap()
    }
}

struct Run {
    columns: Vec<ColumnMeta>,
    rows: Vec<Vec<Value>>,
    outcome: StatementOutcome,
}

impl Run {
    fn column_names(&self) -> Vec<&str> {
        self.columns
            .iter()
            .map(|column| column.name.as_str())
            .collect()
    }

    fn error_message(&self) -> &str {
        &self.outcome.server_error.as_ref().unwrap().message
    }
}

async fn run(session: &mut Box<dyn Session>, sql: &str) -> Run {
    run_with(session, sql, CancellationToken::new()).await
}

async fn run_with(session: &mut Box<dyn Session>, sql: &str, token: CancellationToken) -> Run {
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
async fn succeed(session: &mut Box<dyn Session>, sql: &str) -> Run {
    let result = run(session, sql).await;
    assert_eq!(
        result.outcome.status,
        StatementStatus::Completed,
        "{sql}: {:?}",
        result.outcome.server_error
    );
    result
}

async fn count(session: &mut Box<dyn Session>, table: &str) -> i64 {
    let result = succeed(session, &format!("SELECT count(*) FROM {table}")).await;
    let Value::Int(count) = result.rows[0][0] else {
        panic!("count(*) is an integer");
    };
    count
}

async fn connect_error(path: &Path) -> CoreError {
    match SqliteDriver::connect(SqliteConfig::new(path)).await {
        Ok(_) => panic!("the connection must fail"),
        Err(error) => error,
    }
}

#[tokio::test]
async fn a_missing_file_fails_and_creates_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("typo.db");

    let error = connect_error(&path).await;

    assert!(matches!(error, CoreError::Connection(_)), "{error:?}");
    assert!(error.to_string().contains("typo.db"), "{error}");
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn a_text_file_fails_with_not_a_database_at_connect() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("notes.txt");
    let text = "just some notes, certainly not a database\n".repeat(20);
    std::fs::write(&path, &text).unwrap();

    let error = connect_error(&path).await;

    assert!(matches!(error, CoreError::Connection(_)), "{error:?}");
    assert!(error.to_string().contains("not a database"), "{error}");
    assert!(error.to_string().contains("notes.txt"), "{error}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[tokio::test]
async fn a_read_only_connection_rejects_writes() {
    let database = Database::create().await;
    let writer = database.driver().await;
    let mut session = writer.open_session().await.unwrap();
    succeed(&mut session, "CREATE TABLE t (a)").await;
    session.close().await;
    writer.close().await;

    let mut config = database.config();
    config.read_only = true;
    let driver = SqliteDriver::connect(config).await.unwrap();
    let mut session = driver.open_session().await.unwrap();
    let result = run(&mut session, "INSERT INTO t VALUES (1)").await;

    assert_eq!(result.outcome.status, StatementStatus::Failed);
    let error = result.outcome.server_error.clone().unwrap();
    assert_eq!(error.sqlstate, "8", "{error:?}");
    assert!(error.hint.unwrap().contains("read-only"));
    assert_eq!(result.outcome.session, SessionHealth::Healthy);
    assert_eq!(count(&mut session, "t").await, 0);
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn opening_and_reading_never_changes_the_file() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    succeed(&mut session, "CREATE TABLE t (a)").await;
    session.close().await;
    driver.close().await;
    let before = std::fs::read(&database.path).unwrap();

    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    let mode = succeed(&mut session, "PRAGMA journal_mode").await;
    assert_eq!(mode.rows, vec![vec![Value::Text("delete".into())]]);
    driver.list_tables("main").await.unwrap();
    session.close().await;
    driver.close().await;

    assert_eq!(std::fs::read(&database.path).unwrap(), before);
    assert_eq!(
        std::fs::read_dir(database.directory.path())
            .unwrap()
            .count(),
        1
    );
}

#[tokio::test]
async fn metadata_lists_tables_views_and_exact_declared_types() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    for statement in [
        "CREATE TABLE \"od d'name\" (id INTEGER PRIMARY KEY AUTOINCREMENT, \
         price DECIMAL(10,2) NOT NULL, title VarChar(20), anything, \
         double_price GENERATED ALWAYS AS (price * 2) VIRTUAL)",
        "CREATE VIRTUAL TABLE search USING fts5(body)",
        "CREATE VIEW cheap AS SELECT * FROM \"od d'name\" WHERE price < 10",
        "CREATE TABLE sqlitex (a)",
        "CREATE TEMP TABLE only_in_this_tab (a)",
    ] {
        succeed(&mut session, statement).await;
    }

    let schemas = driver.list_schemas().await.unwrap();
    assert_eq!(schemas.len(), 1);
    assert_eq!(schemas[0].name, "main");

    // `sqlite_sequence` (from AUTOINCREMENT), `sqlite_schema` and the FTS5 shadow tables are
    // not listed.
    let tables = driver.list_tables("main").await.unwrap();
    let names: Vec<&str> = tables.iter().map(|table| table.name.as_str()).collect();
    assert_eq!(names, ["od d'name", "search", "sqlitex"]);
    assert!(tables.iter().all(|table| table.schema == "main"));

    let views = driver.list_views("main").await.unwrap();
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].name, "cheap");

    let columns = driver.list_columns(&tables[0]).await.unwrap();
    let described: Vec<(&str, &str, bool)> = columns
        .iter()
        .map(|column| {
            (
                column.name.as_str(),
                column.data_type.as_str(),
                column.nullable,
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            ("id", "INTEGER", true),
            ("price", "DECIMAL(10,2)", false),
            ("title", "VarChar(20)", true),
            ("anything", "", true),
            ("double_price", "", true),
        ]
    );

    // The hidden columns of a virtual table are not columns of the user's.
    let search = TableRef {
        schema: "main".into(),
        name: "search".into(),
    };
    let columns = driver.list_columns(&search).await.unwrap();
    assert_eq!(columns.len(), 1);
    assert_eq!(columns[0].name, "body");

    assert!(driver.list_routines("main").await.unwrap().is_empty());
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn the_storage_class_of_each_cell_picks_the_value() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    succeed(&mut session, "CREATE TABLE t (position INTEGER, v)").await;
    succeed(
        &mut session,
        "INSERT INTO t VALUES (1, NULL), (2, 42), (3, 1.5), (4, 'text'), (5, x'00ff'), \
         (6, CAST(x'ff41' AS TEXT)), (7, 9223372036854775807), (8, -9223372036854775808), \
         (9, 0.1 + 0.2), (10, ''), (11, x''), (12, CAST(x'610062' AS TEXT)), (13, 9e999)",
    )
    .await;

    let result = succeed(&mut session, "SELECT v, typeof(v) FROM t ORDER BY position").await;
    let values: Vec<Value> = result.rows.iter().map(|row| row[0].clone()).collect();

    assert_eq!(
        values,
        [
            Value::Null,
            Value::Int(42),
            Value::Float(1.5),
            Value::Text("text".into()),
            Value::Bytes(vec![0x00, 0xff]),
            // Invalid UTF-8 stored as TEXT keeps its exact bytes.
            Value::Bytes(vec![0xff, 0x41]),
            Value::Int(i64::MAX),
            Value::Int(i64::MIN),
            Value::Float(0.1 + 0.2),
            Value::Text(String::new()),
            Value::Bytes(Vec::new()),
            Value::Text("a\0b".into()),
            Value::Float(f64::INFINITY),
        ]
    );
    assert_eq!(result.rows[5][1], Value::Text("text".into()));
    let Value::Float(sum) = values[8] else {
        panic!("a float");
    };
    assert_eq!(sum.to_string(), "0.30000000000000004");
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn the_declared_type_never_changes_the_value() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    succeed(
        &mut session,
        "CREATE TABLE t (flag BOOLEAN, at DATETIME, price DECIMAL(10,2), n INTEGER)",
    )
    .await;
    succeed(
        &mut session,
        "INSERT INTO t VALUES (1, '2024-01-02 03:04:05', '12.50', 'not a number')",
    )
    .await;

    let result = succeed(
        &mut session,
        "SELECT flag, at, price, n, 1 + 1 AS sum FROM t",
    )
    .await;

    assert_eq!(
        result.rows,
        vec![vec![
            Value::Int(1),
            Value::Text("2024-01-02 03:04:05".into()),
            Value::Float(12.5),
            Value::Text("not a number".into()),
            Value::Int(2),
        ]]
    );
    let types: Vec<&str> = result
        .columns
        .iter()
        .map(|column| column.type_name.as_str())
        .collect();
    assert_eq!(types, ["BOOLEAN", "DATETIME", "", "INTEGER", ""]);
    assert!(
        result
            .columns
            .iter()
            .all(|column| column.nullable.is_none())
    );
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn an_empty_result_still_has_headers() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    succeed(&mut session, "CREATE TABLE t (id INTEGER, name TEXT)").await;

    let result = succeed(&mut session, "SELECT id, name FROM t").await;

    assert_eq!(result.column_names(), ["id", "name"]);
    assert!(result.rows.is_empty());
    assert_eq!(result.outcome.rows_affected, None);
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn rows_affected_belongs_only_to_data_changes() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();

    let created = succeed(&mut session, "CREATE TABLE t (id INTEGER)").await;
    assert_eq!(created.outcome.rows_affected, None);
    assert!(created.columns.is_empty());

    let inserted = succeed(&mut session, "INSERT INTO t VALUES (1), (2), (3)").await;
    assert_eq!(inserted.outcome.rows_affected, Some(3));

    // SQLite still remembers the three rows here; DBased must not repeat them.
    let altered = succeed(&mut session, "ALTER TABLE t ADD COLUMN name TEXT").await;
    assert_eq!(altered.outcome.rows_affected, None);
    let began = succeed(&mut session, "BEGIN").await;
    assert_eq!(began.outcome.rows_affected, None);
    succeed(&mut session, "COMMIT").await;

    let updated = succeed(&mut session, "-- all of them\nUPDATE t SET name = 'x'").await;
    assert_eq!(updated.outcome.rows_affected, Some(3));
    let returned = succeed(&mut session, "DELETE FROM t WHERE id = 1 RETURNING id").await;
    assert_eq!(returned.outcome.rows_affected, None);
    assert_eq!(returned.rows, vec![vec![Value::Int(1)]]);
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn a_script_is_rejected_before_anything_runs() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    succeed(&mut session, "CREATE TABLE t (a)").await;

    let result = run(&mut session, "INSERT INTO t VALUES (1); DROP TABLE t").await;

    assert_eq!(result.outcome.status, StatementStatus::Failed);
    assert!(result.outcome.extra_statements_discarded);
    assert!(result.error_message().contains("only one statement"));
    assert_eq!(count(&mut session, "t").await, 0);
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn a_nul_byte_is_rejected_instead_of_hanging() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();

    let result = run(&mut session, "SELECT 1 \0").await;

    assert_eq!(result.outcome.status, StatementStatus::Failed);
    assert!(result.error_message().contains("NUL"));
    succeed(&mut session, "SELECT 1").await;
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn errors_carry_the_extended_result_code() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    succeed(&mut session, "CREATE TABLE t (a UNIQUE)").await;
    succeed(&mut session, "INSERT INTO t VALUES (1)").await;

    let violation = run(&mut session, "INSERT INTO t VALUES (1)").await;
    let error = violation.outcome.server_error.clone().unwrap();
    assert_eq!(error.sqlstate, "2067");
    assert_eq!(error.position, None);
    assert_eq!(violation.outcome.rows_affected, None);
    assert_eq!(violation.outcome.session, SessionHealth::Healthy);

    // A statement that cannot be prepared fails without running, and still sends columns.
    let missing = run(&mut session, "SELECT * FROM nowhere").await;
    assert_eq!(missing.outcome.status, StatementStatus::Failed);
    assert!(missing.error_message().contains("nowhere"));
    assert!(missing.columns.is_empty());

    // A failure while stepping, after the headers.
    let overflow = run(&mut session, "SELECT abs(-9223372036854775808) AS a").await;
    assert_eq!(overflow.outcome.status, StatementStatus::Failed);
    assert_eq!(overflow.column_names(), ["a"]);
    succeed(&mut session, "SELECT 1").await;
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn a_tab_keeps_its_session_state() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut first = driver.open_session().await.unwrap();
    let mut second = driver.open_session().await.unwrap();
    assert_ne!(first.session_id(), second.session_id());

    succeed(&mut first, "CREATE TEMP TABLE scratch (a)").await;
    succeed(&mut first, "INSERT INTO scratch VALUES (1)").await;

    assert_eq!(count(&mut first, "scratch").await, 1);
    let unseen = run(&mut second, "SELECT * FROM scratch").await;
    assert_eq!(unseen.outcome.status, StatementStatus::Failed);
    let foreign_keys = succeed(&mut first, "PRAGMA foreign_keys").await;
    assert_eq!(foreign_keys.rows, vec![vec![Value::Int(1)]]);
    first.close().await;
    second.close().await;
    driver.close().await;
}

#[tokio::test]
async fn extension_loading_stays_disabled() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();

    let result = run(&mut session, "SELECT load_extension('anything')").await;

    assert_eq!(result.outcome.status, StatementStatus::Failed);
    assert!(result.error_message().contains("not authorized"));
    session.close().await;
    driver.close().await;
}

#[test]
fn the_sqlx_load_extension_feature_is_not_enabled() {
    let tree = std::process::Command::new(env!("CARGO"))
        .args(["tree", "--offline", "--workspace", "--edges", "features"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        tree.status.success(),
        "{}",
        String::from_utf8_lossy(&tree.stderr)
    );
    let features = String::from_utf8(tree.stdout).unwrap();

    assert!(features.contains("sqlx feature \"sqlite-bundled\""));
    assert!(!features.contains("load-extension"));
}
