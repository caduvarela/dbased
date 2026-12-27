//! The values of a run's parameters in the history, and the step from version 1.

use std::fs;

use dbased_commands::{HistoryProblem, ParameterKind};
use dbased_commands::{SavedParameter, SavedParameterText, SavedValue};
use sqlx::{Connection, SqliteConnection};
use tempfile::TempDir;

use super::tests::{file, now_ms, page, raw, run, store, texts};
use super::{HistoryStore, NewRun, Retention};
use crate::CoreError;

/// The schema 0.2 writes.
const VERSION_1: [&str; 5] = [
    "create table runs (
        id integer primary key autoincrement,
        ran_at integer not null,
        run_count integer not null default 1,
        connection_id integer not null,
        connection_name text not null,
        database_name text,
        statements integer not null,
        stopped_at integer,
        elapsed_ms integer not null,
        rows_returned integer,
        rows_affected integer,
        outcome integer not null,
        error text,
        size integer not null,
        sql_hash integer not null,
        sql text not null
    ) strict",
    "create index runs_by_time on runs (ran_at desc, id desc, size)",
    "create index runs_by_connection on runs (connection_id, connection_name, ran_at desc, id desc)",
    "create index runs_by_text on runs (connection_id, sql_hash)",
    "pragma user_version = 1",
];

async fn version_1_file(directory: &TempDir, rows: &[&str]) -> SqliteConnection {
    fs::create_dir_all(directory.path().join("history")).unwrap();
    let mut old = raw(&file(directory)).await;
    for statement in VERSION_1 {
        sqlx::query(statement).execute(&mut old).await.unwrap();
    }
    for sql in rows {
        sqlx::query(
            "insert into runs (ran_at, run_count, connection_id, connection_name, database_name,
             statements, elapsed_ms, rows_returned, outcome, size, sql_hash, sql)
             values (?1, 3, 1, 'shop', 'shop', 1, 35, 7, 0, ?2, ?3, ?4)",
        )
        .bind(now_ms())
        .bind(sql.len() as i64)
        .bind(super::queries::sql_hash(sql))
        .bind(*sql)
        .execute(&mut old)
        .await
        .unwrap();
    }
    old
}

async fn version_of(connection: &mut SqliteConnection) -> i64 {
    sqlx::query_scalar("pragma user_version")
        .fetch_one(connection)
        .await
        .unwrap()
}

fn value(name: &str, value: Option<SavedValue>) -> SavedParameter {
    SavedParameter {
        name: name.to_owned(),
        value,
    }
}

fn one(text: &str) -> Option<SavedValue> {
    Some(SavedValue::One(SavedParameterText {
        text: text.to_owned(),
        kind: ParameterKind::Automatic,
    }))
}

fn run_with(sql: &str, parameters: Vec<SavedParameter>) -> NewRun {
    NewRun {
        parameters,
        ..run(sql, now_ms())
    }
}

async fn values_of(store: &mut HistoryStore, text: &str) -> Vec<Vec<SavedParameter>> {
    let entries = page(store, text).await.entries;
    entries.into_iter().map(|entry| entry.parameters).collect()
}

#[tokio::test]
async fn a_version_1_file_keeps_its_rows_and_gains_the_column() {
    let directory = TempDir::new().unwrap();
    let old = version_1_file(&directory, &["select 1", "select :id"]).await;
    old.close().await.unwrap();
    let mut store = store(&directory);

    assert_eq!(texts(&mut store, "").await, ["select :id", "select 1"]);
    let entries = page(&mut store, "").await.entries;
    assert!(entries.iter().all(|entry| entry.parameters.is_empty()));
    assert!(entries.iter().all(|entry| entry.run_count == 3));

    let with_value = run_with("select :id", vec![value(":id", one("42"))]);
    store.record(vec![with_value]).await.unwrap();
    store.close().await;

    let mut migrated = raw(&file(&directory)).await;
    assert_eq!(version_of(&mut migrated).await, 2);
    migrated.close().await.unwrap();
    let mut store = super::tests::store(&directory);
    let repeated = page(&mut store, "id").await.entries;
    assert_eq!(repeated.len(), 1);
    assert_eq!(repeated[0].run_count, 4);
    assert_eq!(repeated[0].parameters, [value(":id", one("42"))]);
}

#[tokio::test]
async fn a_migration_that_fails_changes_nothing() {
    let directory = TempDir::new().unwrap();
    let mut old = version_1_file(&directory, &["select 1"]).await;
    // @NOTE: the step that adds the column then fails.
    sqlx::query("alter table runs add column parameters integer")
        .execute(&mut old)
        .await
        .unwrap();
    old.close().await.unwrap();
    let mut store = store(&directory);

    let searched = store.search(&Default::default()).await;

    assert!(matches!(
        searched,
        Err(CoreError::HistoryStorage {
            problem: HistoryProblem::Storage(_),
            ..
        })
    ));
    let mut after = raw(&file(&directory)).await;
    assert_eq!(version_of(&mut after).await, 1);
}

#[tokio::test]
async fn a_repeat_takes_the_values_of_the_last_run() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    let many = Some(SavedValue::Many(Vec::new()));
    let first = vec![value(":a", one("first")), value(":b", many)];
    let last = vec![value(":a", Some(SavedValue::Null)), value(":pw", None)];

    store
        .record(vec![run_with("select :a", first)])
        .await
        .unwrap();
    store
        .record(vec![run_with("select :a", last.clone())])
        .await
        .unwrap();

    assert_eq!(values_of(&mut store, "").await, [last]);
    store
        .record(vec![run_with("select :a", Vec::new())])
        .await
        .unwrap();
    assert_eq!(values_of(&mut store, "").await, [Vec::new()]);
}

#[tokio::test]
async fn values_count_in_the_size_of_an_entry() {
    let directory = TempDir::new().unwrap();
    let retention = Retention {
        text_bytes: 20,
        ..Retention::default()
    };
    let mut store = store(&directory).with_retention(retention);
    let short = run_with("select :a", vec![value(":a", one("12345"))]);
    let long = run_with("select :b", vec![value(":b", one("1234567890"))]);

    store.record(vec![short, long]).await.unwrap();

    assert_eq!(texts(&mut store, "").await, ["select :a"]);
}
