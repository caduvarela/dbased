//! The store on temporary directories and the real SQLite.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use dbased_commands::{
    ConnectionId, HistoryEntry, HistoryNotice, HistoryOutcome, HistoryPage, HistoryProblem,
    HistoryQuery, HistoryRows, SavedConnection, StorageProblem,
};
use dbased_sql::Dialect;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection, Row, SqliteConnection};
use tempfile::TempDir;

use super::queries::{CONNECTIONS, FIND_REPEAT, page_ids};
use super::{HistoryStore, Limits, NewRun};
use crate::CoreError;

const HOUR_MS: i64 = 60 * 60 * 1000;

fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    i64::try_from(since.unwrap().as_millis()).unwrap()
}

fn connection(id: u64, name: &str) -> SavedConnection {
    SavedConnection {
        id: ConnectionId(id),
        name: name.to_owned(),
    }
}

fn run(sql: &str, ran_at_ms: i64) -> NewRun {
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
    }
}

fn store(directory: &TempDir) -> HistoryStore {
    HistoryStore::new(Some(directory.path().join("history")))
}

fn file(directory: &TempDir) -> std::path::PathBuf {
    directory.path().join("history").join("history.db")
}

async fn add(store: &mut HistoryStore, sql: &str, ran_at_ms: i64) {
    store.record(vec![run(sql, ran_at_ms)]).await.unwrap();
}

async fn page(store: &mut HistoryStore, text: &str) -> HistoryPage {
    let query = HistoryQuery {
        text: text.to_owned(),
        ..HistoryQuery::default()
    };
    store.search(&query).await.unwrap()
}

async fn texts(store: &mut HistoryStore, text: &str) -> Vec<String> {
    let entries = page(store, text).await.entries;
    entries.iter().map(|entry| entry.sql.to_string()).collect()
}

async fn raw(path: &Path) -> SqliteConnection {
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

fn problem(outcome: Result<(), CoreError>) -> HistoryProblem {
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

/// Texts of many sizes, repeats that move rows and deletions, so that pages split and merge:
/// no deleted text may survive in any file.
#[tokio::test]
async fn deleted_texts_are_in_no_file() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    let start = now_ms() - HOUR_MS;
    let text = |index: i64| {
        let length = 1 + (index * 37 % 97) as usize * if index % 11 == 0 { 90 } else { 3 };
        format!("select '{}'", format!("m{index:04}q").repeat(length))
    };
    for index in 0..300 {
        add(&mut store, &text(index), start + index).await;
    }
    for index in (0..300).step_by(3) {
        add(&mut store, &text(index), start + 1_000 + index).await;
    }
    let mut doomed = Vec::new();
    let mut query = HistoryQuery::default();
    loop {
        let page = store.search(&query).await.unwrap();
        doomed.extend(page.entries.iter().filter_map(|entry| {
            let index: i64 = entry.sql[9..13].parse().unwrap();
            (index % 4 == 0).then_some((entry.id, index))
        }));
        let Some(next) = page.next else { break };
        query.after = Some(next);
    }
    assert_eq!(doomed.len(), 75);

    for (id, _) in &doomed {
        store.delete(*id).await.unwrap();
    }

    let survivors: Vec<i64> = doomed
        .iter()
        .map(|(_, index)| *index)
        .filter(|index| any_file_holds(&directory, &format!("m{index:04}q")))
        .collect();
    assert!(survivors.is_empty(), "still in a file: {survivors:?}");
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
    let wide = Limits {
        age: day,
        entries: 100,
        sql_bytes: 1_000_000,
    };
    let cases = [
        wide,
        Limits { entries: 2, ..wide },
        Limits {
            sql_bytes: 17,
            ..wide
        },
    ];
    let mut kept = Vec::new();
    for limits in cases {
        let directory = TempDir::new().unwrap();
        let mut store = store(&directory).with_limits(limits);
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
    let limits = Limits {
        entries: 1,
        ..Limits::default()
    };
    let mut store = store(&directory).with_limits(limits);

    for index in 0..100 {
        add(&mut store, &format!("select {index}"), now_ms() + index).await;
    }
    assert_eq!(texts(&mut store, "").await.len(), 100);
    add(&mut store, "select 100", now_ms() + 100).await;

    assert_eq!(texts(&mut store, "").await, ["select 100"]);
}

#[cfg(unix)]
#[tokio::test]
async fn only_the_user_can_read_the_files() {
    use std::os::unix::fs::PermissionsExt as _;

    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    add(&mut store, "select 1", now_ms()).await;

    let history = directory.path().join("history");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&history), 0o700);
    let mut names = Vec::new();
    for entry in fs::read_dir(&history).unwrap() {
        let path = entry.unwrap().path();
        assert_eq!(mode(&path), 0o600, "{}", path.display());
        names.push(path);
    }
    assert_eq!(names.len(), 3, "{names:?}");
}

#[tokio::test]
async fn a_locked_file_saves_nothing_until_it_is_free() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    add(&mut store, "select 1", now_ms()).await;
    let mut other = raw(&file(&directory)).await;
    let lock = other.begin_with("begin immediate").await.unwrap();

    let refused = store.record(vec![run("select 2", now_ms())]).await;

    assert_eq!(problem(refused), HistoryProblem::Busy);
    let notice = page(&mut store, "").await.notice;
    assert_eq!(notice, Some(HistoryNotice::NotSaved(HistoryProblem::Busy)));
    let deleted = page(&mut store, "").await.entries[0].id;
    assert_eq!(problem(store.delete(deleted).await), HistoryProblem::Busy);
    lock.rollback().await.unwrap();
    add(&mut store, "select 3", now_ms()).await;
    let page = page(&mut store, "").await;
    assert_eq!((page.entries.len(), page.notice), (2, None));
}

#[tokio::test]
async fn a_damaged_file_is_kept_and_a_new_one_started() {
    let directory = TempDir::new().unwrap();
    fs::create_dir_all(directory.path().join("history")).unwrap();
    fs::write(file(&directory), "not a database ".repeat(500)).unwrap();
    let mut store = store(&directory);

    add(&mut store, "select 1", now_ms()).await;

    let page = page(&mut store, "").await;
    assert_eq!(page.entries.len(), 1);
    let Some(HistoryNotice::Replaced { broken }) = page.notice else {
        panic!("no notice");
    };
    let kept = fs::read_to_string(broken).unwrap();
    assert!(kept.starts_with("not a database"));
}

#[tokio::test]
async fn damage_found_while_in_use_is_replaced_once() {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    let many = (0..200).map(|i| run(&format!("select {i} {}", "a".repeat(200)), now_ms()));
    store.record(many.collect()).await.unwrap();
    store.close().await;
    let damage = || {
        let mut bytes = fs::read(file(&directory)).unwrap();
        // @NOTE: the header stays, every page after it is overwritten.
        bytes[4096..].fill(0xAB);
        fs::write(file(&directory), bytes).unwrap();
    };
    damage();

    add(&mut store, "select 'after'", now_ms()).await;
    assert_eq!(texts(&mut store, "").await, ["select 'after'"]);

    store.close().await;
    fs::write(file(&directory), "junk".repeat(2_000)).unwrap();
    let refused = store.record(vec![run("select 2", now_ms())]).await;
    assert_eq!(problem(refused), HistoryProblem::Damaged);
}

#[tokio::test]
async fn a_newer_version_is_left_untouched() {
    let directory = TempDir::new().unwrap();
    fs::create_dir_all(directory.path().join("history")).unwrap();
    let mut other = raw(&file(&directory)).await;
    sqlx::query("pragma user_version = 2")
        .execute(&mut other)
        .await
        .unwrap();
    other.close().await.unwrap();
    let before = fs::read(file(&directory)).unwrap();
    let mut store = store(&directory);

    let recorded = store.record(vec![run("select 1", now_ms())]).await;
    let searched = store.search(&HistoryQuery::default()).await.map(|_| ());

    assert_eq!(problem(recorded), HistoryProblem::NewerVersion);
    assert_eq!(problem(searched), HistoryProblem::NewerVersion);
    assert_eq!(problem(store.clear().await), HistoryProblem::NewerVersion);
    assert_eq!(fs::read(file(&directory)).unwrap(), before);
}

#[tokio::test]
async fn a_read_only_file_is_read_and_not_written() {
    let directory = TempDir::new().unwrap();
    let mut first = store(&directory);
    add(&mut first, "select 1", now_ms()).await;
    first.close().await;
    let mut permissions = fs::metadata(file(&directory)).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(file(&directory), permissions).unwrap();
    let mut store = store(&directory);

    assert_eq!(texts(&mut store, "").await, ["select 1"]);
    let refused = store.record(vec![run("select 2", now_ms())]).await;

    let read_only = HistoryProblem::Storage(StorageProblem::ReadOnly);
    assert_eq!(problem(refused), read_only);
}

#[tokio::test]
async fn no_directory_records_nothing_and_says_why() {
    let mut store = HistoryStore::new(None);
    let missing = HistoryProblem::Storage(StorageProblem::NoDirectory);

    let recorded = store.record(vec![run("select 1", now_ms())]).await;
    let searched = store.search(&HistoryQuery::default()).await.map(|_| ());

    assert_eq!(problem(recorded), missing);
    assert_eq!(problem(searched), missing);
    assert_eq!(problem(store.clear().await), missing);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_copies_writing_at_once_lose_nothing() {
    let directory = TempDir::new().unwrap();
    let start = now_ms() - HOUR_MS;
    let copy = |name: &'static str| {
        let mut store = store(&directory);
        async move {
            for index in 0..1_000 {
                add(
                    &mut store,
                    &format!("select '{name} {index}'"),
                    start + index,
                )
                .await;
                add(
                    &mut store,
                    &format!("select 'shared {}'", index % 10),
                    start + index,
                )
                .await;
            }
            store.close().await;
        }
    };

    let (first, second) = (tokio::spawn(copy("first")), tokio::spawn(copy("second")));
    first.await.unwrap();
    second.await.unwrap();

    let mut reader = raw(&file(&directory)).await;
    let row = sqlx::query("select count(*), sum(run_count) from runs")
        .fetch_one(&mut reader)
        .await
        .unwrap();
    assert_eq!((row.get::<i64, _>(0), row.get::<i64, _>(1)), (2_010, 4_000));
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
        .bind(8_i64)
        .bind("select 1")
        .bind("shop")
        .bind("shop")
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
}
