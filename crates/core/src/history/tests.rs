//! The store on temporary directories and the real SQLite.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use dbased_commands::{
    ConnectionId, HistoryEntry, HistoryOutcome, HistoryPage, HistoryProblem, HistoryQuery,
    HistoryRows, SavedConnection,
};
use dbased_sql::Dialect;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Row, SqliteConnection};
use tempfile::TempDir;

use super::queries::{CONNECTIONS, FIND_REPEAT, page_ids, sql_hash};
use super::{HistoryStore, NewRun, Retention};
use crate::CoreError;

pub(super) const HOUR_MS: i64 = 60 * 60 * 1000;

pub(super) fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    i64::try_from(since.unwrap().as_millis()).unwrap()
}

fn connection(id: u64, name: &str) -> SavedConnection {
    SavedConnection {
        id: ConnectionId(id),
        name: name.to_owned(),
    }
}

pub(super) fn run(sql: &str, ran_at_ms: i64) -> NewRun {
    NewRun {
        sql: sql.to_owned(),
        dialect: Dialect::Postgres,
        ran_at_ms,
        connection: connection(1, "shop"),
        database: Some("shop".to_owned()),
        statements: 1,
        elapsed: Duration::from_millis(35),
        rows: Some(HistoryRows::Returned(3)),
        outcome: HistoryOutcome::Completed,
        parameters: Vec::new(),
    }
}

pub(super) fn store(directory: &TempDir) -> HistoryStore {
    HistoryStore::new(Some(directory.path().join("history")))
}

pub(super) fn file(directory: &TempDir) -> std::path::PathBuf {
    directory.path().join("history").join("history.db")
}

pub(super) async fn add(store: &mut HistoryStore, sql: &str, ran_at_ms: i64) {
    store.record(vec![run(sql, ran_at_ms)]).await.unwrap();
}

pub(super) async fn page(store: &mut HistoryStore, text: &str) -> HistoryPage {
    let query = HistoryQuery {
        text: text.to_owned(),
        ..HistoryQuery::default()
    };
    store.search(&query).await.unwrap()
}

pub(super) async fn texts(store: &mut HistoryStore, text: &str) -> Vec<String> {
    let entries = page(store, text).await.entries;
    entries.iter().map(|entry| entry.sql.to_string()).collect()
}

pub(super) async fn raw(path: &Path) -> SqliteConnection {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .connect()
        .await
        .unwrap()
}

/// Whether any file of the history directory holds these bytes.
fn any_file_holds(directory: &TempDir, needle: &str) -> bool {
    let entries = fs::read_dir(directory.path().join("history")).unwrap();
    entries.into_iter().any(|entry| {
        let bytes = fs::read(entry.unwrap().path()).unwrap();
        bytes
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
    })
}

pub(super) fn problem(outcome: Result<(), CoreError>) -> HistoryProblem {
    match outcome {
        Err(CoreError::HistoryStorage { problem, .. }) => problem,
        other => panic!("expected a history failure, got {other:?}"),
    }
}

#[tokio::test]
async fn a_run_comes_back_with_its_facts() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    let mut failed = run("select nope", now_ms());
    failed.statements = 4;
    failed.rows = None;
    failed.outcome = HistoryOutcome::Failed {
        statement: 2,
        message: "é".repeat(2_000),
    };

    store.record(vec![failed]).await.unwrap();

    let entry: HistoryEntry = page(&mut store, "").await.entries.remove(0);
    assert_eq!(&*entry.sql, "select nope");
    assert_eq!(entry.connection, connection(1, "shop"));
    assert_eq!(entry.database.as_deref(), Some("shop"));
    assert_eq!((entry.statements, entry.run_count), (4, 1));
    assert_eq!(entry.elapsed, Duration::from_millis(35));
    let HistoryOutcome::Failed { statement, message } = entry.outcome else {
        panic!("not failed");
    };
    assert_eq!((statement, message.chars().count()), (2, 1_000));
    assert!(entry.ran_at.year >= 2026);
}

#[tokio::test]
async fn the_same_text_connection_and_database_is_one_entry() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    let start = now_ms() - HOUR_MS;
    let long = format!("select '{}'", "x".repeat(100));
    let mut elsewhere = run(&long, start + 3);
    elsewhere.database = None;
    let mut renamed = run(&long, start + 4);
    renamed.connection = connection(1, "other name");

    add(&mut store, &long, start).await;
    add(&mut store, &format!("{long} "), start + 1).await;
    add(&mut store, &long, start + 2).await;
    store.record(vec![elsewhere, renamed]).await.unwrap();

    let entries = page(&mut store, "").await.entries;
    let counts: Vec<u32> = entries.iter().map(|entry| entry.run_count).collect();
    assert_eq!(counts, [1, 1, 2, 1]);
}

#[test]
fn the_stored_hash_is_fnv_1a() {
    assert_eq!(sql_hash("").cast_unsigned(), 0xcbf2_9ce4_8422_2325);
    assert_eq!(sql_hash("a").cast_unsigned(), 0xaf63_dc4c_8601_ec8c);
}

#[tokio::test]
async fn texts_with_the_same_hash_stay_two_entries() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    add(&mut store, "select 1", now_ms()).await;
    let mut other = raw(&file(&directory)).await;
    sqlx::query("update runs set sql_hash = ?")
        .bind(sql_hash("select 2"))
        .execute(&mut other)
        .await
        .unwrap();

    add(&mut store, "select 2", now_ms() + 1).await;
    add(&mut store, "select 2", now_ms() + 2).await;

    let entries = page(&mut store, "").await.entries;
    let found: Vec<(&str, u32)> = entries
        .iter()
        .map(|entry| (&*entry.sql, entry.run_count))
        .collect();
    assert_eq!(found, [("select 2", 2), ("select 1", 1)]);
}

/// Were a repeat found by size or by how a text starts, this would take minutes.
#[tokio::test]
async fn many_texts_alike_in_size_and_start_are_written_quickly() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    let start = now_ms() - HOUR_MS;
    let shared = "select id, total from orders where status = 'open' and ".repeat(20);
    let runs = (0..10_000).map(|i| run(&format!("{shared}{i:05}"), start + i));

    let started = Instant::now();
    store.record(runs.collect()).await.unwrap();
    let elapsed = started.elapsed();

    assert!(elapsed < Duration::from_secs(60), "{elapsed:?}");
    let mut reader = raw(&file(&directory)).await;
    let count: i64 = sqlx::query_scalar("select count(*) from runs")
        .fetch_one(&mut reader)
        .await
        .unwrap();
    assert_eq!(count, 10_000);
}

#[tokio::test]
async fn every_word_must_match_and_wildcards_mean_nothing() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    let start = now_ms();
    add(
        &mut store,
        "select * from ORDERS where state = 'late'",
        start,
    )
    .await;
    add(&mut store, "select '100%', 'a_b', 'c\\d'", start + 1).await;
    add(&mut store, "select '1000', 'axb', 'cd'", start + 2).await;

    assert_eq!(texts(&mut store, "late  orders").await.len(), 1);
    assert_eq!(texts(&mut store, "100%").await.len(), 1);
    assert_eq!(texts(&mut store, "a_b").await.len(), 1);
    assert_eq!(texts(&mut store, "c\\d").await.len(), 1);
    assert!(texts(&mut store, "late refunds").await.is_empty());
}

#[tokio::test]
async fn pages_follow_on_and_hold_at_most_a_megabyte() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    let start = now_ms() - HOUR_MS;
    let runs = (0..250).map(|index| run(&format!("select {index}"), start + index));
    store.record(runs.collect()).await.unwrap();
    let mut query = HistoryQuery::default();
    let mut sizes = Vec::new();
    let mut seen = Vec::new();

    loop {
        let page = store.search(&query).await.unwrap();
        assert_eq!(page.connections.is_empty(), query.after.is_some());
        sizes.push(page.entries.len());
        seen.extend(page.entries.iter().map(|entry| entry.sql.to_string()));
        let Some(next) = page.next else { break };
        query.after = Some(next);
        // @NOTE: what is added meanwhile shifts nothing.
        add(&mut store, "select 'new'", now_ms()).await;
    }

    assert_eq!(sizes, [100, 100, 50]);
    let newest_first: Vec<String> = (0..250).rev().map(|i| format!("select {i}")).collect();
    assert_eq!(seen, newest_first);

    let big = (0..6).map(|i| run(&format!("{i}{}", "y".repeat(250_000)), now_ms() + i));
    store.record(big.collect()).await.unwrap();
    assert_eq!(page(&mut store, "").await.entries.len(), 4);
}

#[tokio::test]
async fn the_connections_come_latest_used_first_and_filter() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    let mut other = run("select 2", now_ms());
    other.connection = connection(2, "dev");
    add(&mut store, "select 1", now_ms() - HOUR_MS).await;
    store.record(vec![other]).await.unwrap();

    let all = page(&mut store, "").await.connections;
    store
        .rename(&connection(1, "shop"), "shop-prod")
        .await
        .unwrap();
    let query = HistoryQuery {
        connection: Some(connection(1, "shop-prod")),
        ..HistoryQuery::default()
    };
    let filtered = store.search(&query).await.unwrap().entries;

    assert_eq!(all, [connection(2, "dev"), connection(1, "shop")]);
    assert_eq!(filtered.len(), 1);
}

#[tokio::test]
async fn long_texts_and_passwords_are_in_no_file() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    let long = format!("select 'TOOLONG{}'", "z".repeat(300_000));
    add(&mut store, "select 1", now_ms()).await;

    add(
        &mut store,
        "alter role app password 'hunter2secret'",
        now_ms(),
    )
    .await;
    add(&mut store, &long, now_ms()).await;

    assert_eq!(texts(&mut store, "").await, ["select 1"]);
    assert!(!any_file_holds(&directory, "hunter2secret"));
    assert!(!any_file_holds(&directory, "TOOLONG"));
    assert!(any_file_holds(&directory, "select 1"));
}

#[tokio::test]
async fn clearing_leaves_no_text_and_no_broken_file() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    fs::create_dir_all(directory.path().join("history")).unwrap();
    fs::write(file(&directory), "junk with BROKENMARK".repeat(100)).unwrap();
    for index in 0..50 {
        add(&mut store, &format!("select 'CLEARMARK {index}'"), now_ms()).await;
    }
    assert!(any_file_holds(&directory, "BROKENMARK"));

    store.clear().await.unwrap();

    assert!(!any_file_holds(&directory, "CLEARMARK"));
    assert!(!any_file_holds(&directory, "BROKENMARK"));
    let page = page(&mut store, "").await;
    assert_eq!((page.entries.len(), page.notice), (0, None));
}

#[tokio::test]
async fn deleting_and_clearing_create_no_file() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);

    store.delete(dbased_commands::HistoryId(1)).await.unwrap();
    store.clear().await.unwrap();

    assert!(!file(&directory).exists());
}

#[tokio::test]
async fn a_restart_keeps_everything() {
    let directory = TempDir::new().unwrap();
    let mut first = store(&directory);
    add(&mut first, "select 1", now_ms()).await;
    first.close().await;

    assert_eq!(texts(&mut store(&directory), "").await, ["select 1"]);
}

#[tokio::test]
async fn each_limit_removes_the_oldest() {
    let day = Duration::from_secs(24 * 60 * 60);
    let wide = Retention {
        age: day,
        entries: 100,
        sql_bytes: 1_000_000,
        text_bytes: 1024,
    };
    let cases = [
        wide,
        Retention { entries: 2, ..wide },
        Retention {
            sql_bytes: 17,
            ..wide
        },
    ];
    let mut kept = Vec::new();
    for limits in cases {
        let directory = TempDir::new().unwrap();
        let mut store = store(&directory).with_retention(limits);
        let now = now_ms();
        let runs = vec![
            run("select 0", now - 25 * HOUR_MS),
            run("select 1", now - 3),
            run("select 2", now - 2),
            run("select 3", now - 1),
        ];
        store.record(runs).await.unwrap();
        kept.push(texts(&mut store, "").await);
    }

    assert_eq!(kept[0], ["select 3", "select 2", "select 1"]);
    assert_eq!(kept[1], ["select 3", "select 2"]);
    assert_eq!(kept[2], ["select 3", "select 2"]);
}

#[tokio::test]
async fn the_limits_are_applied_again_after_a_hundred_writes() {
    let directory = TempDir::new().unwrap();
    let limits = Retention {
        entries: 1,
        ..Retention::default()
    };
    let mut store = store(&directory).with_retention(limits);

    for index in 0..100 {
        add(&mut store, &format!("select {index}"), now_ms() + index).await;
    }
    assert_eq!(texts(&mut store, "").await.len(), 100);
    add(&mut store, "select 100", now_ms() + 100).await;

    assert_eq!(texts(&mut store, "").await, ["select 100"]);
}

async fn plan(reader: &mut SqliteConnection, query: &HistoryQuery) -> String {
    let mut builder = page_ids("explain query plan ", query);
    let rows = builder.build().fetch_all(reader).await.unwrap();
    let steps: Vec<String> = rows.iter().map(|row| row.get("detail")).collect();
    steps.join("; ")
}

#[tokio::test]
async fn the_queries_use_their_indexes() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    add(&mut store, "select 1", now_ms()).await;
    let mut reader = raw(&file(&directory)).await;
    let version: String = sqlx::query_scalar("select sqlite_version()")
        .fetch_one(&mut reader)
        .await
        .unwrap();
    assert!(version.as_str() >= "3.51", "{version}");

    let first = plan(&mut reader, &HistoryQuery::default()).await;
    let by_connection = HistoryQuery {
        connection: Some(connection(1, "shop")),
        after: Some(dbased_commands::HistoryCursor {
            ran_at_ms: now_ms(),
            id: dbased_commands::HistoryId(5),
        }),
        ..HistoryQuery::default()
    };
    let filtered = plan(&mut reader, &by_connection).await;
    let mut explain = sqlx::QueryBuilder::<sqlx::Sqlite>::new("explain query plan ");
    explain.push(FIND_REPEAT);
    let rows = explain
        .build()
        .bind(1_i64)
        .bind(sql_hash("select 1"))
        .bind("shop")
        .bind("shop")
        .bind("select 1")
        .fetch_all(&mut reader)
        .await
        .unwrap();
    let repeat: Vec<String> = rows.iter().map(|row| row.get("detail")).collect();
    let mut explain = sqlx::QueryBuilder::<sqlx::Sqlite>::new("explain query plan ");
    explain.push(CONNECTIONS);
    let rows = explain.build().fetch_all(&mut reader).await.unwrap();
    let listed: Vec<String> = rows.iter().map(|row| row.get("detail")).collect();

    assert!(first.contains("COVERING INDEX runs_by_time"), "{first}");
    assert!(!first.contains("TEMP B-TREE"), "{first}");
    assert!(filtered.contains("INDEX runs_by_connection"), "{filtered}");
    assert!(!filtered.contains("TEMP B-TREE"), "{filtered}");
    assert!(
        repeat.join(";").contains("INDEX runs_by_text"),
        "{repeat:?}"
    );
    assert!(
        listed
            .join(";")
            .contains("COVERING INDEX runs_by_connection"),
        "{listed:?}"
    );
}

/// The figures of docs/PROJECT.md 20.7; run with `--release -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "timed"]
async fn timed_search_of_a_full_history() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    let start = now_ms() - 20_000;
    let filler = "select id, total from orders where status = 'open' and ".repeat(93);
    let runs = (0..10_000).map(|i| run(&format!("{filler}{i}"), start + i));
    store.record(runs.collect()).await.unwrap();

    for text in ["", "nothingmatchesthis", "select nothingmatchesthis"] {
        let mut times = Vec::new();
        for _ in 0..7 {
            let started = Instant::now();
            page(&mut store, text).await;
            times.push(started.elapsed());
        }
        times.sort();
        println!("search {text:?}: median {:?}", times[3]);
        assert!(times[3] < Duration::from_millis(100));
    }
    let mut writes = Vec::new();
    for index in 0..200 {
        let started = Instant::now();
        add(&mut store, &format!("select {index}"), now_ms()).await;
        writes.push(started.elapsed());
    }
    writes.sort();
    println!("one write: median {:?}, p95 {:?}", writes[100], writes[190]);

    let doomed = page(&mut store, "").await.entries;
    let mut deletions = Vec::new();
    for entry in doomed.iter().take(7) {
        let started = Instant::now();
        store.delete(entry.id).await.unwrap();
        deletions.push(started.elapsed());
    }
    deletions.sort();
    println!("one deletion: median {:?}", deletions[3]);
}

#[cfg(windows)]
#[tokio::test]
async fn a_damaged_file_still_open_for_a_moment_is_set_aside() {
    use std::os::windows::fs::OpenOptionsExt;

    let directory = TempDir::new().unwrap();
    let path = directory.path().join("history.db");
    fs::write(&path, "junk").unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(fs::rename(&path, directory.path().join("other.db")).is_err());
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        drop(held);
    });

    let broken = super::damage::set_aside(&path).await.unwrap();

    release.join().unwrap();
    assert!(broken.exists() && !path.exists());
}
