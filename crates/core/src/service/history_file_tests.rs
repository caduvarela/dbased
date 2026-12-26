//! What reaches the file through the running Core, and what a bad file or a quit costs.

use std::fs;
use std::io::{BufRead as _, BufReader};
use std::path::Path;
use std::process::{Command as Process, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dbased_commands::{
    Command, ErrorKind, Event, ExecuteTarget, ExecutionStatus, HistoryNotice, HistoryOutcome,
    HistoryProblem, HistoryQuery, PasswordSource, RequestId, StorageProblem,
};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};

use super::history_tests::{Fixture, TAB, execute, history_of, save};
use super::test_support::{Harness, ScriptedConnector, failed_kind, settings};

/// Set for the process that is killed: the directory it records into.
const CHILD_DIRECTORY: &str = "DBASED_HISTORY_CHILD";

fn any_file_holds(root: &Path, needle: &str) -> bool {
    fs::read_dir(history_of(root)).unwrap().any(|entry| {
        let bytes = fs::read(entry.unwrap().path()).unwrap();
        bytes
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
    })
}

#[tokio::test]
async fn passwords_reach_no_file() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;
    fixture.run("rows 1").await;

    fixture
        .run("rows 1; alter role a password 'hunter2secret'")
        .await;

    assert_eq!(fixture.texts().await, ["rows 1"]);
    assert!(!any_file_holds(root.path(), "hunter2secret"));
}

#[tokio::test]
async fn deleting_and_clearing_leave_no_text() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;
    fixture.run("rows 1 -- DELETEDMARK").await;
    fixture.run("rows 1 -- CLEAREDMARK").await;
    let doomed = fixture.entries().await[1].id;

    let request = fixture.id();
    let delete = Command::DeleteHistoryEntry {
        request,
        id: doomed,
    };
    fixture.harness.request(delete, request).await;
    assert!(!any_file_holds(root.path(), "DELETEDMARK"));
    assert!(any_file_holds(root.path(), "CLEAREDMARK"));

    let request = fixture.id();
    let clear = Command::ClearHistory { request };
    let events = fixture.harness.request(clear, request).await;

    assert_eq!(events, [Event::RequestCompleted { request }]);
    assert!(!any_file_holds(root.path(), "CLEAREDMARK"));
}

#[tokio::test]
async fn turning_it_off_deletes_and_stops_every_copy() {
    let root = tempfile::tempdir().unwrap();
    let mut first = Fixture::new(root.path()).await;
    let mut second = Fixture::new(root.path()).await;
    first.run("rows 1 -- OFFMARK").await;
    second.run("rows 2").await;
    second.entries().await;

    first.keep(false).await;
    second.run("rows 3").await;

    assert!(second.entries().await.is_empty());
    assert!(!any_file_holds(root.path(), "OFFMARK"));
    let config = fs::read_to_string(root.path().join("config.toml")).unwrap();
    assert!(config.contains("[history]\nkeep = false"), "{config}");

    first.keep(true).await;
    second.run("rows 4").await;
    assert_eq!(second.texts().await, ["rows 4"]);
}

#[tokio::test]
async fn an_unreadable_setting_keeps_the_last_value() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;
    let config = root.path().join("config.toml");
    let written = fs::read_to_string(&config).unwrap();

    fs::write(&config, format!("{written}\n[history]\nkeep = false\n")).unwrap();
    fixture.run("rows 1").await;
    fs::write(&config, "not = = toml").unwrap();
    fixture.run("rows 2").await;

    assert!(fixture.entries().await.is_empty());
}

#[tokio::test]
async fn a_locked_file_never_delays_a_run() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;
    fixture.run("rows 1").await;
    fixture.entries().await;
    let mut other = SqliteConnectOptions::new()
        .filename(history_of(root.path()).join("history.db"))
        .connect()
        .await
        .unwrap();
    let lock = other.begin_with("begin immediate").await.unwrap();

    // @NOTE: a run that waited for the lock would take the two seconds of the busy timeout.
    let started = Instant::now();
    for number in 2..7 {
        fixture.run(&format!("rows {number}")).await;
    }
    let elapsed = started.elapsed();

    assert!(elapsed < Duration::from_millis(1_500), "{elapsed:?}");
    let notice = fixture.page().await.notice;
    assert_eq!(notice, Some(HistoryNotice::NotSaved(HistoryProblem::Busy)));
    lock.rollback().await.unwrap();
}

#[tokio::test]
async fn runs_cancelled_by_quitting_are_written() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;
    let request = fixture.id();
    let command = execute(request, "sleep", ExecuteTarget::All);
    fixture.harness.send(command).await;
    while !matches!(
        fixture.harness.next_event().await,
        Event::ResultStarted { .. }
    ) {}

    fixture.harness.shut_down().await;

    let mut next = Fixture::new(root.path()).await;
    let outcome = next.entries().await.remove(0).outcome;
    assert_eq!(outcome, HistoryOutcome::Cancelled { statement: 1 });
}

#[tokio::test]
async fn no_event_or_command_prints_sql() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;
    fixture.run("fail 1 sensitive").await;
    let request = fixture.id();
    let command = Command::SearchHistory {
        request,
        query: HistoryQuery {
            text: "sensitive".to_owned(),
            ..HistoryQuery::default()
        },
    };
    let asked = format!("{command:?}");

    let answered = fixture.harness.request(command, request).await;

    let answered = format!("{answered:?}");
    assert!(answered.contains("sql_length"), "{answered}");
    assert!(!asked.contains("sensitive"), "{asked}");
    assert!(!answered.contains("sensitive"), "{answered}");
    assert!(!answered.contains("syntax error"), "{answered}");
}

#[tokio::test]
async fn without_a_directory_runs_work_and_searches_fail() {
    let root = tempfile::tempdir().unwrap();
    let harness = Harness::start(
        root.path().join("config.toml"),
        Arc::default(),
        Arc::new(ScriptedConnector::default()),
    )
    .await;
    let connection = save(&harness, None, settings("shop")).await;
    let open = Command::OpenTab {
        tab: TAB,
        connection,
    };
    harness.send(open).await;
    harness.connect(5, connection, PasswordSource::None).await;
    let request = RequestId(2);
    let events = harness
        .request(execute(request, "rows 1", ExecuteTarget::All), request)
        .await;
    assert!(matches!(
        events.last(),
        Some(Event::ExecutionFinished {
            status: ExecutionStatus::Completed,
            ..
        })
    ));

    let request = RequestId(3);
    let search = Command::SearchHistory {
        request,
        query: HistoryQuery::default(),
    };
    let events = harness.request(search, request).await;
    let missing = HistoryProblem::Storage(StorageProblem::NoDirectory);
    assert_eq!(
        failed_kind(events.last().unwrap()),
        ErrorKind::HistoryStorage(missing)
    );
    let request = RequestId(4);
    let off = Command::SetHistoryKeeping {
        request,
        enabled: false,
    };
    let events = harness.request(off, request).await;
    assert_eq!(events, [Event::RequestCompleted { request }]);
}

#[tokio::test]
async fn a_killed_process_keeps_what_had_ended() {
    let root = tempfile::tempdir().unwrap();
    let mut child = Process::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "service::history_file_tests::child_that_is_killed",
            "--ignored",
            "--nocapture",
        ])
        .env(CHILD_DIRECTORY, root.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let is_ready = lines.any(|line| line.unwrap().contains("recorded"));

    child.kill().unwrap();
    child.wait().unwrap();

    assert!(is_ready);
    let mut next = Fixture::new(root.path()).await;
    assert_eq!(next.texts().await, ["rows 1"]);
}

/// Run only by `a_killed_process_keeps_what_had_ended`, which kills it.
#[tokio::test]
#[ignore = "a helper process"]
async fn child_that_is_killed() {
    let Some(root) = std::env::var_os(CHILD_DIRECTORY) else {
        return;
    };
    let mut fixture = Fixture::new(Path::new(&root)).await;
    fixture.run("rows 1").await;
    // @NOTE: a page answers after the write that was queued before it.
    fixture.entries().await;
    println!("recorded");
    tokio::time::sleep(Duration::from_secs(60)).await;
}

/// The figure of docs/PROJECT.md 20.7; run with `--release -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "timed"]
async fn timed_runs_with_and_without_history() {
    let mut medians = Vec::new();
    for records in [false, true, false, true] {
        let root = tempfile::tempdir().unwrap();
        let mut fixture = Fixture::new(root.path()).await;
        if !records {
            fixture.keep(false).await;
        }
        let mut times = Vec::new();
        for number in 0..500 {
            let started = Instant::now();
            fixture.run(&format!("affect {number}")).await;
            times.push(started.elapsed());
        }
        times.sort();
        medians.push(times[250]);
        println!(
            "records {records}: median {:?}, p95 {:?}",
            times[250], times[475]
        );
    }
    let added = medians[3].saturating_sub(medians[2]);
    println!("recording adds {added:?}");
}
