#![cfg(feature = "integration")]
#![allow(clippy::expect_used)]

//! Statements with parameters on a real MySQL (docs/PROJECT.md 29.2 and 29.8).

mod support;

use std::time::Duration;

use dbased_commands::{ParameterKind, Value};
use dbased_core::drivers::mysql::{MysqlConfig, MysqlDriver};
use dbased_core::{
    Driver, DriverFactory, Portion, Resume, RowSink, RowSinkMessage, Session, SessionHealth,
    SessionLimits, StatementStatus, TransactionControl, UserSql,
};
use dbased_sql::Dialect;
use sqlx::{Connection as _, MySqlConnection};
use support::mysql::TestDatabase;
use support::parameters::{Ran, done, list, null, of_kind, one, run_sql, run_values};
use support::run;
use tokio_util::sync::CancellationToken;

const DIALECT: Dialect = Dialect::MySql;

async fn open_with(config: MysqlConfig) -> (Box<dyn Driver>, Box<dyn Session>) {
    let driver = MysqlDriver::connect(config).await.expect("connects");
    let session = driver.open_session().await.expect("opens a session");
    (driver, session)
}

async fn open(database: &TestDatabase) -> (Box<dyn Driver>, Box<dyn Session>) {
    open_with(database.config()).await
}

// @NOTE: `dbased_probe` belongs to the transaction probe, which runs without values too.
/// No variable holds a value and no statement stays prepared on the session.
async fn assert_nothing_left(database: &TestDatabase, session: &dyn Session) {
    let mut admin = database.admin().await;
    for table in [
        "performance_schema.user_variables_by_thread v \
         JOIN performance_schema.threads t USING (THREAD_ID) \
         WHERE v.VARIABLE_VALUE IS NOT NULL AND v.VARIABLE_NAME <> 'dbased_probe' AND",
        "performance_schema.prepared_statements_instances p \
         JOIN performance_schema.threads t ON t.THREAD_ID = p.OWNER_THREAD_ID WHERE COALESCE(p.STATEMENT_NAME, '') <> 'dbased_probe' AND",
    ] {
        let counting = format!("SELECT COUNT(*) FROM {table} t.PROCESSLIST_ID = ?");
        let found: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(counting))
            .bind(session.session_id().0)
            .fetch_one(&mut admin)
            .await
            .expect("performance_schema");
        assert_eq!(found, 0, "{table}");
    }
    admin.close().await.ok();
}

async fn single(session: &mut Box<dyn Session>, sql: &str) -> Value {
    run(session, sql).await.rows.remove(0).remove(0)
}

#[tokio::test]
async fn cells_and_headers_are_the_same_with_and_without_values() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE matrix (
                big BIGINT UNSIGNED, small INT UNSIGNED, num DECIMAL(30,10), doc JSON,
                blobby BLOB, varbin VARBINARY(8), mood ENUM('sad','happy'), tags SET('a','b','c'),
                bits BIT(8), yr YEAR, tm TIME, d DATE, dt DATETIME, ts TIMESTAMP(1) NULL,
                flag TINYINT(1), dbl DOUBLE, fl FLOAT, txt VARCHAR(20), nul INT, zero_d DATE,
                zerofilled INT(6) ZEROFILL)",
            "SET SESSION sql_mode = ''",
            "INSERT INTO matrix VALUES (
                18446744073709551615, 4294967295, 12345678901234567890.1234567890,
                '{\"a\":[1,2]}', x'DEADBEEF', x'0001', 'happy', 'a,c', b'00000101', 2024,
                '-838:59:59', '2024-03-05', '2024-03-05 10:20:30', '2024-03-05 10:20:30.5',
                1, 1.5, 2.5, 'héllo', NULL, '0000-00-00', 42)",
        ])
        .await;
    let (_driver, mut session) = open(&database).await;
    let written = run(&mut session, "SELECT * FROM matrix").await;

    let values = [
        one(":big", "18446744073709551615"),
        one(":d", "2024-03-05"),
        one(":txt", "héllo"),
        one(":dt", "2024-03-05 10:20:30"),
        one(":small", "4294967295"),
    ];
    let statement = "SELECT * FROM matrix WHERE big = :big AND d = :d AND txt = :txt \
                     AND dt = :dt AND small = :small";
    let bound = done(&mut session, DIALECT, statement, &values).await;

    assert_eq!(bound.columns, written.columns);
    assert_eq!(bound.rows, written.rows);
    assert_nothing_left(&database, session.as_ref()).await;

    // An empty result still has its headers.
    let none = done(
        &mut session,
        DIALECT,
        statement,
        &[
            one(":big", "1"),
            null(":d"),
            one(":txt", "x"),
            null(":dt"),
            null(":small"),
        ],
    )
    .await;
    assert!(none.rows.is_empty());
    assert_eq!(none.columns, written.columns);
    assert_nothing_left(&database, session.as_ref()).await;
}

#[tokio::test]
async fn text_is_never_read_as_sql() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE notes (body VARCHAR(100) COLLATE utf8mb4_bin, old VARCHAR(20) \
                  CHARACTER SET latin1)",
        ])
        .await;
    let (_driver, mut session) = open(&database).await;
    let hostile = "it's; -- not \\ a \" comment\r\n:x ? @dbased_1 é";

    for mode in [
        "SET SESSION sql_mode = ''",
        "SET SESSION sql_mode = 'NO_BACKSLASH_ESCAPES'",
    ] {
        run(&mut session, mode).await;
        run(&mut session, "DELETE FROM notes").await;
        let values = [one(":body", hostile), one(":old", "café")];
        let inserted = done(
            &mut session,
            DIALECT,
            "INSERT INTO notes VALUES (:body, :old)",
            &values,
        )
        .await;
        assert_eq!(inserted.outcome.rows_affected, Some(1));

        let written = run(&mut session, "SELECT body, old FROM notes").await;
        let statement = "SELECT body, old FROM notes WHERE body = :body AND old = :old";
        let found = done(&mut session, DIALECT, statement, &values).await;

        assert_eq!(found.rows, written.rows);
        assert_eq!(found.columns, written.columns);
        // @NOTE: a `_bin` column is read as bytes, with or without values.
        assert_eq!(
            found.rows,
            [[
                Value::Bytes(hostile.as_bytes().to_vec()),
                Value::Text("café".into())
            ]]
        );
    }
    assert_nothing_left(&database, session.as_ref()).await;
}

#[tokio::test]
async fn values_reach_the_server_as_the_design_says() {
    let database = TestDatabase::create().await;
    database.create_numbers(6000).await;
    database
        .setup(&[
            "CREATE TABLE ids (id BIGINT PRIMARY KEY, code VARCHAR(20), born DATE)",
            "INSERT INTO ids VALUES (9007199254740992, '05551234', '2024-03-05'), \
             (9007199254740993, '5551234', '2024-03-06')",
        ])
        .await;
    let (_driver, mut session) = open(&database).await;
    let count = |ran: &Ran| ran.rows.clone();
    let int = |value: i64| vec![vec![Value::Int(value)]];

    let big = done(
        &mut session,
        DIALECT,
        "SELECT code FROM ids WHERE id = :id",
        &[one(":id", "9007199254740993")],
    )
    .await;
    assert_eq!(big.rows, [[Value::Text("5551234".into())]]);
    // Text against a text column is exact.
    let exact = done(
        &mut session,
        DIALECT,
        "SELECT count(*) FROM ids WHERE code = :c",
        &[one(":c", "5551234")],
    )
    .await;
    assert_eq!(count(&exact), int(1));
    let dated = done(
        &mut session,
        DIALECT,
        "SELECT count(*) FROM ids WHERE born > :d",
        &[one(":d", "2024-03-05")],
    )
    .await;
    assert_eq!(count(&dated), int(1));

    let page = "SELECT n FROM nums ORDER BY n LIMIT :size OFFSET :skip";
    let page = done(
        &mut session,
        DIALECT,
        page,
        &[one(":size", "2"), one(":skip", "3")],
    )
    .await;
    assert_eq!(page.rows, [[Value::Int(4)], [Value::Int(5)]]);

    let listed = "SELECT count(*) FROM nums WHERE n IN (:ids)";
    for size in [1, 3, 5000] {
        let found = done(&mut session, DIALECT, listed, &[list(":ids", 1..=size)]).await;
        assert_eq!(count(&found), int(size));
    }

    let optional = "SELECT count(*) FROM nums WHERE :x IS NULL OR n = :x OR n = :x + 1";
    let every = done(&mut session, DIALECT, optional, &[null(":x")]).await;
    assert_eq!(count(&every), int(6000));
    let two = done(&mut session, DIALECT, optional, &[one(":x", "7")]).await;
    assert_eq!(count(&two), int(2));

    let number = |value| of_kind(":a", value, ParameterKind::Number);
    let decimal = done(&mut session, DIALECT, "SELECT :a", &[number("1.50")]).await;
    assert_eq!(decimal.rows, [[Value::Decimal("1.50".into())]]);
    let whole = done(&mut session, DIALECT, "SELECT :a + 1", &[number("41")]).await;
    assert_eq!(count(&whole), int(42));
    let double = done(&mut session, DIALECT, "SELECT :a", &[number("1e3")]).await;
    assert_eq!(double.rows, [[Value::Float(1000.0)]]);
    assert_nothing_left(&database, session.as_ref()).await;
}

#[tokio::test]
async fn errors_keep_the_line_and_the_session_is_left_clean() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE t (id INT PRIMARY KEY)",
            "INSERT INTO t VALUES (1)",
        ])
        .await;
    let (_driver, mut session) = open(&database).await;
    let value = [one(":a", "1")];

    let syntax = run_values(&mut session, DIALECT, "SELECT 1,\n :a,\n FROM t", &value).await;
    assert_eq!(syntax.outcome.status, StatementStatus::Failed);
    assert!(
        syntax.message().ends_with("at line 3"),
        "{}",
        syntax.message()
    );
    assert_nothing_left(&database, session.as_ref()).await;

    let duplicate = run_values(&mut session, DIALECT, "INSERT INTO t VALUES (:a)", &value).await;
    assert_eq!(duplicate.outcome.status, StatementStatus::Failed);
    assert_eq!(
        duplicate
            .outcome
            .server_error
            .as_ref()
            .expect("an error")
            .sqlstate,
        "23000"
    );
    assert_eq!(duplicate.outcome.session, SessionHealth::Healthy);
    assert_nothing_left(&database, session.as_ref()).await;
}

#[tokio::test]
async fn transactions_hold_over_values_and_errors() {
    let database = TestDatabase::create().await;
    database
        .setup(&["CREATE TABLE t (id INT PRIMARY KEY)"])
        .await;
    let (_driver, mut session) = open(&database).await;
    let value = [one(":a", "1")];
    session
        .control(TransactionControl::Begin)
        .await
        .expect("begins");

    let inserted = done(&mut session, DIALECT, "INSERT INTO t VALUES (:a)", &value).await;
    let failed = run_values(&mut session, DIALECT, "INSERT INTO t VALUES (:a)", &value).await;

    assert_eq!(inserted.outcome.session, SessionHealth::InTransaction);
    assert_eq!(failed.outcome.session, SessionHealth::InTransaction);
    assert_eq!(
        single(&mut session, "SELECT count(*) FROM t").await,
        Value::Int(1)
    );
    session
        .control(TransactionControl::Rollback)
        .await
        .expect("rolls back");
    assert_eq!(
        single(&mut session, "SELECT count(*) FROM t").await,
        Value::Int(0)
    );
    assert_nothing_left(&database, session.as_ref()).await;
}

#[tokio::test]
async fn a_call_with_values_shows_its_first_result() {
    let database = TestDatabase::create().await;
    database
        .setup(&["CREATE PROCEDURE two (IN a INT) BEGIN SELECT a AS first; SELECT 2; END"])
        .await;
    let (_driver, mut session) = open(&database).await;

    let called = done(&mut session, DIALECT, "CALL two(:a)", &[one(":a", "7")]).await;

    assert_eq!(called.rows, [[Value::Int(7)]]);
    assert!(!called.outcome.extra_statements_discarded);
    assert_nothing_left(&database, session.as_ref()).await;
}

#[tokio::test]
async fn portions_pause_and_go_on_and_the_row_cap_stops() {
    let database = TestDatabase::create().await;
    database.create_numbers(1000).await;
    let (_driver, mut session) = open(&database).await;
    let statement = "SELECT n FROM nums WHERE n > :a ORDER BY n";
    let sql = UserSql::with_parameters(statement, DIALECT, &[one(":a", "0")]).expect("binds");

    let ran = run_sql(
        &mut session,
        sql.clone(),
        CancellationToken::new(),
        Some(100),
    )
    .await;

    assert_eq!(ran.rows.len(), 1000);
    assert_eq!(ran.pauses, 9);
    assert_eq!(ran.outcome.status, StatementStatus::Completed);
    assert_nothing_left(&database, session.as_ref()).await;

    session.set_limits(SessionLimits {
        max_rows: 10,
        ..SessionLimits::default()
    });
    let capped = run_sql(&mut session, sql, CancellationToken::new(), None).await;
    assert_eq!(capped.outcome.status, StatementStatus::Truncated);
    assert_eq!(capped.rows.len(), 10);
    assert_eq!(capped.outcome.session, SessionHealth::Healthy);
    assert_nothing_left(&database, session.as_ref()).await;
}

#[tokio::test]
async fn ending_a_pause_leaves_the_session_usable_and_clean() {
    let database = TestDatabase::create().await;
    database.create_numbers(5000).await;
    let (_driver, mut session) = open(&database).await;
    let statement = "SELECT n FROM nums WHERE n > :a ORDER BY n";
    let sql = UserSql::with_parameters(statement, DIALECT, &[one(":a", "0")]).expect("binds");
    let portion = Portion {
        rows: 100,
        keep_open: true,
        pause: Duration::from_secs(60),
    };
    let (sink, mut receiver, resume) = RowSink::portioned(64, portion);
    let ending = async {
        let mut rows = 0;
        while let Some(message) = receiver.recv().await {
            match message {
                RowSinkMessage::Row(_) => rows += 1,
                RowSinkMessage::Paused => {
                    let token = CancellationToken::new();
                    resume.send(Resume::End { token }).expect("waiting");
                }
                _ => {}
            }
        }
        rows
    };

    let (executed, rows) =
        tokio::join!(session.execute(sql, sink, CancellationToken::new()), ending);

    let outcome = executed.expect("the session holds");
    assert_eq!(rows, 100);
    assert_eq!(outcome.status, StatementStatus::MoreRows);
    assert_eq!(outcome.session, SessionHealth::Healthy);
    assert_eq!(
        single(&mut session, "SELECT 1").await,
        Value::Int(1),
        "the session goes on"
    );
    assert_nothing_left(&database, session.as_ref()).await;
}

#[tokio::test]
async fn the_longest_list_is_taken_and_one_more_is_refused() {
    let database = TestDatabase::create().await;
    database.create_numbers(10).await;
    let (_driver, mut session) = open(&database).await;
    let statement = "SELECT count(*) FROM nums WHERE n IN (:ids)";

    let longest = [list(":ids", 1..=65_534)];
    let found = done(&mut session, DIALECT, statement, &longest).await;

    assert_eq!(found.rows, [[Value::Int(10)]]);
    assert_nothing_left(&database, session.as_ref()).await;
    let one_more = [list(":ids", 1..=65_535)];
    assert!(UserSql::with_parameters(statement, DIALECT, &one_more).is_err());
}

/// Runs `statement` while `blocker` holds what it needs, cancels, and returns what came of it.
async fn cancelled_while_blocked(
    session: &mut Box<dyn Session>,
    blocker: &mut MySqlConnection,
    statement: &str,
    waiting_for: &str,
) -> Ran {
    let sql = UserSql::with_parameters(statement, DIALECT, &[one(":a", "1")]).expect("binds");
    let token = CancellationToken::new();
    let id = session.session_id().0;
    let cancelling = async {
        for _ in 0..200 {
            let waiting: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(waiting_for.to_owned()))
                .bind(id)
                .fetch_one(&mut *blocker)
                .await
                .expect("the server answers");
            if waiting > 0 {
                token.cancel();
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the statement never waited");
    };
    let (ran, ()) = tokio::join!(run_sql(session, sql, token.clone(), None), cancelling);
    ran
}

#[tokio::test]
async fn a_cancel_stops_the_prepare_and_the_execute() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE t (id INT PRIMARY KEY)",
            "INSERT INTO t VALUES (1)",
        ])
        .await;
    let (_driver, mut session) = open(&database).await;
    let mut blocker = database.connection().await;
    let statement = "SELECT id FROM t WHERE id = :a FOR UPDATE";

    // A table lock holds back the prepare, a row lock only the execute.
    let metadata_lock = "SELECT COUNT(*) FROM information_schema.PROCESSLIST \
                         WHERE ID = ? AND STATE = 'Waiting for table metadata lock'";
    let row_lock = "SELECT COUNT(*) FROM performance_schema.data_lock_waits w \
                    JOIN performance_schema.threads t ON t.THREAD_ID = w.REQUESTING_THREAD_ID \
                    WHERE t.PROCESSLIST_ID = ?";
    for (lock, waiting_for, unlock) in [
        ("LOCK TABLES t WRITE", metadata_lock, "UNLOCK TABLES"),
        ("BEGIN; SELECT * FROM t FOR UPDATE", row_lock, "ROLLBACK"),
    ] {
        sqlx::raw_sql(lock)
            .execute(&mut blocker)
            .await
            .expect("locks");

        let ran = cancelled_while_blocked(&mut session, &mut blocker, statement, waiting_for).await;

        sqlx::raw_sql(unlock)
            .execute(&mut blocker)
            .await
            .expect("unlocks");
        assert_eq!(ran.outcome.status, StatementStatus::Cancelled, "{lock}");
        assert_eq!(ran.outcome.session, SessionHealth::Healthy, "{lock}");
        assert_nothing_left(&database, session.as_ref()).await;
    }
    let again = done(&mut session, DIALECT, statement, &[one(":a", "1")]).await;
    assert_eq!(again.rows, [[Value::Int(1)]]);
}

#[tokio::test]
async fn a_cancel_at_any_moment_leaves_the_session_usable_and_clean() {
    let database = TestDatabase::create().await;
    let (_driver, mut session) = open(&database).await;
    let values = [one(":a", &"x".repeat(100_000))];
    let sql = UserSql::with_parameters("SELECT length(:a)", DIALECT, &values).expect("binds");

    for round in 0..60_u64 {
        let token = CancellationToken::new();
        let later = token.clone();
        let cancelling = async {
            tokio::time::sleep(Duration::from_micros(round * 100)).await;
            later.cancel();
        };
        let (ran, ()) = tokio::join!(run_sql(&mut session, sql.clone(), token, None), cancelling);
        assert!(
            matches!(
                ran.outcome.status,
                StatementStatus::Cancelled | StatementStatus::Completed
            ),
            "{ran:?}"
        );
        assert_eq!(ran.outcome.session, SessionHealth::Healthy, "{round}");
    }
    assert_eq!(single(&mut session, "SELECT 1").await, Value::Int(1));
    assert_nothing_left(&database, session.as_ref()).await;
}

#[tokio::test]
async fn a_later_statement_asks_about_our_cleanup_instead() {
    let database = TestDatabase::create().await;
    database.setup(&["CREATE TABLE t (id INT)"]).await;
    let (_driver, mut session) = open(&database).await;

    done(
        &mut session,
        DIALECT,
        "INSERT INTO t VALUES (:a)",
        &[one(":a", "1")],
    )
    .await;

    assert_eq!(
        single(&mut session, "SELECT ROW_COUNT()").await,
        Value::Int(0)
    );
}
