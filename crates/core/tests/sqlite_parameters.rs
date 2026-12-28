#![cfg(feature = "integration")]
#![allow(clippy::expect_used)]

//! Statements with parameters on SQLite (docs/PROJECT.md 29.2 and 29.8).

mod support;

use std::time::Duration;

use dbased_commands::{ParameterKind, Value};
use dbased_core::{Session, SessionHealth, StatementStatus, TransactionControl, UserSql};
use dbased_sql::Dialect;
use support::parameters::{done, list, null, of_kind, one, run_sql, run_values};
use support::sqlite::{Database, succeed};
use tokio_util::sync::CancellationToken;

const DIALECT: Dialect = Dialect::Sqlite;

async fn open() -> (Database, Box<dyn Session>) {
    let database = Database::create().await;
    let driver = database.driver().await;
    let session = driver.open_session().await.expect("opens a session");
    (database, session)
}

fn int(value: i64) -> Vec<Vec<Value>> {
    vec![vec![Value::Int(value)]]
}

#[tokio::test]
async fn cells_and_headers_are_the_same_with_and_without_values() {
    let (_database, mut session) = open().await;
    succeed(
        &mut session,
        "CREATE TABLE m (i INTEGER, r REAL, t TEXT, b BLOB, d DATE, n NUMERIC, a)",
    )
    .await;
    succeed(
        &mut session,
        "INSERT INTO m VALUES (9007199254740993, 1.5, 'héllo', x'DEADBEEF', '2024-03-05', \
         '10.50', NULL)",
    )
    .await;
    let written = succeed(&mut session, "SELECT * FROM m").await;

    let statement = "SELECT * FROM m WHERE i = :i AND r = :r AND t = :t AND d = :d";
    let values = [
        one(":i", "9007199254740993"),
        one(":r", "1.5"),
        one(":t", "héllo"),
        one(":d", "2024-03-05"),
    ];
    let bound = done(&mut session, DIALECT, statement, &values).await;

    assert_eq!(bound.columns, written.columns);
    assert_eq!(bound.rows, written.rows);
}

#[tokio::test]
async fn values_reach_the_database_as_the_design_says() {
    let (_database, mut session) = open().await;
    succeed(
        &mut session,
        "CREATE TABLE nums (n INTEGER PRIMARY KEY, code TEXT)",
    )
    .await;
    succeed(
        &mut session,
        "INSERT INTO nums WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c \
         LIMIT 6000) SELECT x, printf('%03d', x) FROM c",
    )
    .await;

    let hostile = "it's; -- not \\ a \" comment\r\n:x ?1";
    let echoed = done(
        &mut session,
        DIALECT,
        "SELECT :a, :a",
        &[one(":a", hostile)],
    )
    .await;
    let text = Value::Text(hostile.into());
    assert_eq!(echoed.rows, [[text.clone(), text]]);

    // `007` stays text, `7` is a number, and the menu overrides both.
    let kind_of = "SELECT typeof(:a)";
    for (value, expected) in [
        (one(":a", "007"), "text"),
        (one(":a", "7"), "integer"),
        (one(":a", "1.5"), "real"),
        (of_kind(":a", "7", ParameterKind::Text), "text"),
        (of_kind(":a", "007", ParameterKind::Number), "integer"),
        (null(":a"), "null"),
    ] {
        let found = done(&mut session, DIALECT, kind_of, &[value]).await;
        assert_eq!(found.rows, [[Value::Text(expected.into())]]);
    }
    let coded = "SELECT n FROM nums WHERE code = :c";
    let found = done(&mut session, DIALECT, coded, &[one(":c", "007")]).await;
    assert_eq!(found.rows, int(7));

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
        assert_eq!(found.rows, int(size));
    }

    let optional = "SELECT count(*) FROM nums WHERE :x IS NULL OR n = :x";
    let every = done(&mut session, DIALECT, optional, &[null(":x")]).await;
    assert_eq!(every.rows, int(6000));
    let single = done(&mut session, DIALECT, optional, &[one(":x", "7")]).await;
    assert_eq!(single.rows, int(1));
}

#[tokio::test]
async fn errors_and_transactions_with_values() {
    let (_database, mut session) = open().await;
    succeed(&mut session, "CREATE TABLE t (id INTEGER PRIMARY KEY)").await;
    let value = [one(":a", "1")];

    let syntax = run_values(&mut session, DIALECT, "SELECT :a FROM", &value).await;
    assert_eq!(syntax.outcome.status, StatementStatus::Failed);
    let unknown = run_values(&mut session, DIALECT, "SELECT nope = :a", &value).await;
    assert!(unknown.message().contains("nope"), "{}", unknown.message());

    session
        .control(TransactionControl::Begin)
        .await
        .expect("begins");
    let insert = "INSERT INTO t VALUES (:a)";
    let inserted = done(&mut session, DIALECT, insert, &value).await;
    let failed = run_values(&mut session, DIALECT, insert, &value).await;

    assert_eq!(inserted.outcome.rows_affected, Some(1));
    assert_eq!(inserted.outcome.session, SessionHealth::InTransaction);
    assert_eq!(failed.outcome.status, StatementStatus::Failed);
    assert_eq!(failed.outcome.session, SessionHealth::InTransaction);
    session
        .control(TransactionControl::Rollback)
        .await
        .expect("rolls back");
    let left = succeed(&mut session, "SELECT count(*) FROM t").await;
    assert_eq!(left.rows, int(0));
}

#[tokio::test]
async fn a_cancel_and_a_portion_end_a_statement_with_values() {
    let (_database, mut session) = open().await;
    let endless = "WITH RECURSIVE c(x) AS (SELECT :a UNION ALL SELECT x + 1 FROM c) \
                   SELECT max(x) FROM c";
    let sql = UserSql::with_parameters(endless, DIALECT, &[one(":a", "1")]).expect("binds");
    let token = CancellationToken::new();
    let later = token.clone();
    let cancelling = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        later.cancel();
    };

    let (ran, ()) = tokio::join!(run_sql(&mut session, sql, token, None), cancelling);

    assert_eq!(ran.outcome.status, StatementStatus::Cancelled);
    assert_eq!(ran.outcome.session, SessionHealth::Healthy);

    // SQLite keeps no statement open: it ends at the portion.
    let rows = "WITH RECURSIVE c(x) AS (SELECT :a UNION ALL SELECT x + 1 FROM c LIMIT 500) \
                SELECT x FROM c";
    let sql = UserSql::with_parameters(rows, DIALECT, &[one(":a", "1")]).expect("binds");
    let portion = run_sql(&mut session, sql, CancellationToken::new(), Some(100)).await;
    assert_eq!(portion.outcome.status, StatementStatus::MoreRows);
    assert_eq!(portion.rows.len(), 100);
}

#[tokio::test]
async fn the_longest_list_is_taken_and_one_more_is_refused() {
    let (_database, mut session) = open().await;
    let statement = "SELECT 7 IN (:ids)";

    let found = done(
        &mut session,
        DIALECT,
        statement,
        &[list(":ids", 1..=32_766)],
    )
    .await;

    assert_eq!(found.rows, int(1));
    let one_more = [list(":ids", 1..=32_767)];
    assert!(UserSql::with_parameters(statement, DIALECT, &one_more).is_err());
}
