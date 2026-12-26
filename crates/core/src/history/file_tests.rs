//! The file itself: who may read it, and what happens when it cannot be used.

use std::fs;
use std::path::Path;

use dbased_commands::{HistoryNotice, HistoryProblem, HistoryQuery, StorageProblem};
use sqlx::{Connection, Row};
use tempfile::TempDir;

use super::HistoryStore;
use super::tests::{HOUR_MS, add, file, now_ms, page, problem, raw, run, store, texts};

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
