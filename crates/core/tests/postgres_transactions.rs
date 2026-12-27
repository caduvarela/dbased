#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Transaction modes against a real Postgres (docs/PROJECT.md Part 27).

mod support;

use dbased_commands::{ErrorKind, Event, ServerKind, TransactionMode};
use sqlx::PgConnection;
use support::portions::{BIG, PORTION, Tab, first_result, server_settings};
use support::transactions::{
    cancel_while_running, commit, done, execute, lost, refused, roll_back, said, set_mode,
};
use support::{PASSWORD, TestDatabase, proxy};

async fn open(mode: TransactionMode) -> (TestDatabase, Tab, PgConnection, proxy::Sent) {
    let database = TestDatabase::create().await;
    let mut watcher = database.connection().await;
    sqlx::raw_sql(
        "CREATE TABLE kept (n int); \
         CREATE TABLE parent (id int PRIMARY KEY); \
         CREATE TABLE child (id int REFERENCES parent DEFERRABLE INITIALLY DEFERRED); \
         CREATE TABLE big AS SELECT g AS n, repeat('x', 1000) AS filler \
         FROM generate_series(1, 40000) g",
    )
    .execute(&mut watcher)
    .await
    .unwrap();
    let (port, sent) = proxy::postgres(database.server.port).await;
    let mut settings = server_settings(ServerKind::Postgres, port, "postgres", &database.name);
    settings.transaction_mode = mode;
    let tab = Tab::open(settings, Some(PASSWORD), 120).await;
    (database, tab, watcher, sent)
}

/// What another session sees.
async fn rows(watcher: &mut PgConnection) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM kept")
        .fetch_one(watcher)
        .await
        .unwrap()
}

fn control(sent: &[String]) -> Vec<&str> {
    sent.iter()
        .map(String::as_str)
        .filter(|sql| matches!(*sql, "BEGIN" | "COMMIT" | "ROLLBACK"))
        .collect()
}

#[tokio::test]
async fn off_sends_what_was_typed_and_nothing_else() {
    let (_database, mut tab, mut watcher, sent) = open(TransactionMode::Off).await;
    execute(&mut tab, "SELECT 1").await;
    sent.take();

    let events = execute(&mut tab, "INSERT INTO kept VALUES (1); SELECT n FROM kept").await;

    assert!(done(&events));
    assert_eq!(said(&events), None);
    assert_eq!(rows(&mut watcher).await, 1);
    let sent = sent.take();
    assert!(control(&sent).is_empty(), "{sent:?}");
    // @NOTE: what running these sends without any mode: the statements, the question about
    // time limits, and the driver describing the columns.
    let starts = [
        "INSERT",
        "SHOW statement_timeout",
        "SELECT n",
        "SELECT\nattrelid",
        "SELECT n",
    ];
    assert_eq!(sent.len(), starts.len(), "{sent:?}");
    for (sql, start) in sent.iter().zip(starts) {
        assert!(sql.starts_with(start), "{sent:?}");
    }
}

#[tokio::test]
async fn smart_leaves_reads_alone_and_holds_writes_until_committed() {
    let (_database, mut tab, mut watcher, sent) = open(TransactionMode::Smart).await;

    let read = execute(&mut tab, "SELECT 1").await;
    assert_eq!(said(&read), None);
    sent.take();
    let written = execute(&mut tab, "INSERT INTO kept VALUES (1); SELECT n FROM kept").await;

    assert_eq!(said(&written), Some(Some((1, false))));
    assert_eq!(rows(&mut watcher).await, 0);
    assert_eq!(control(&sent.take()), ["BEGIN"]);
    let committed = commit(&mut tab).await;
    assert!(done(&committed), "{committed:?}");
    assert_eq!(said(&committed), Some(None));
    assert_eq!(rows(&mut watcher).await, 1);

    execute(&mut tab, "CREATE TABLE made (n int)").await;
    let undone = roll_back(&mut tab).await;
    assert!(done(&undone), "{undone:?}");
    let made = sqlx::query("SELECT 1 FROM made")
        .execute(&mut watcher)
        .await;
    assert!(made.is_err());
    assert_eq!(
        refused(&commit(&mut tab).await),
        Some(ErrorKind::NoTransaction)
    );
}

#[tokio::test]
async fn manual_opens_for_a_read_and_a_tab_can_override_the_connection() {
    let (_database, mut tab, _watcher, sent) = open(TransactionMode::Manual).await;

    let read = execute(&mut tab, "SELECT 1").await;
    assert_eq!(said(&read), Some(Some((1, false))));
    roll_back(&mut tab).await;
    set_mode(&tab, TransactionMode::Off).await;
    sent.take();
    let read = execute(&mut tab, "SELECT 1").await;

    assert_eq!(said(&read), None);
    assert!(control(&sent.take()).is_empty());
}

#[tokio::test]
async fn a_typed_begin_is_reported_in_every_mode() {
    let (_database, mut tab, mut watcher, _sent) = open(TransactionMode::Off).await;

    let opened = execute(&mut tab, "BEGIN; INSERT INTO kept VALUES (1)").await;

    assert_eq!(said(&opened), Some(Some((1, false))));
    assert!(done(&commit(&mut tab).await));
    assert_eq!(rows(&mut watcher).await, 1);
}

#[tokio::test]
async fn a_script_failing_in_the_middle_leaves_an_aborted_transaction_to_roll_back() {
    let (_database, mut tab, mut watcher, _sent) = open(TransactionMode::Smart).await;

    let events = execute(
        &mut tab,
        "INSERT INTO kept VALUES (1); SELECT 1/0; INSERT INTO kept VALUES (2)",
    )
    .await;

    assert_eq!(said(&events), Some(Some((1, true))));
    assert_eq!(
        refused(&commit(&mut tab).await),
        Some(ErrorKind::TransactionAborted)
    );
    assert!(done(&roll_back(&mut tab).await));
    assert_eq!(rows(&mut watcher).await, 0);
}

#[tokio::test]
async fn a_commit_the_database_refuses_says_why_and_that_it_rolled_back() {
    let (_database, mut tab, _watcher, _sent) = open(TransactionMode::Smart).await;
    execute(&mut tab, "INSERT INTO child VALUES (7)").await;

    let events = commit(&mut tab).await;

    assert_eq!(refused(&events), Some(ErrorKind::CommitRolledBack));
    let Some(Event::RequestFailed { error, .. }) = events.last() else {
        panic!("{events:?}");
    };
    assert!(error.database.is_some(), "{error:?}");
    assert_eq!(said(&events), Some(None));
    assert_eq!(lost(&events), None);
}

#[tokio::test]
async fn what_cannot_run_inside_runs_outside_only_with_nothing_open() {
    let (_database, mut tab, _watcher, _sent) = open(TransactionMode::Manual).await;

    let alone = execute(&mut tab, "VACUUM kept").await;
    assert!(done(&alone), "{alone:?}");
    assert_eq!(said(&alone), None);

    let after = execute(&mut tab, "INSERT INTO kept VALUES (1); VACUUM kept").await;
    assert!(!done(&after));
    assert_eq!(said(&after), Some(Some((1, true))));
}

#[tokio::test]
async fn cancelling_inside_a_transaction_aborts_it_and_keeps_it_open() {
    let (_database, mut tab, mut watcher, _sent) = open(TransactionMode::Smart).await;
    execute(&mut tab, "INSERT INTO kept VALUES (1)").await;

    let events =
        cancel_while_running(&mut tab, "DELETE FROM kept WHERE pg_sleep(60) IS NULL").await;

    assert_eq!(said(&events), Some(Some((1, true))), "{events:?}");
    assert!(done(&roll_back(&mut tab).await));
    assert_eq!(rows(&mut watcher).await, 0);
}

async fn kill(watcher: &mut PgConnection) {
    sqlx::query(
        "SELECT pg_terminate_backend(pid, 5000) FROM pg_stat_activity \
         WHERE datname = current_database() AND pid <> pg_backend_pid()",
    )
    .execute(watcher)
    .await
    .unwrap();
}

#[tokio::test]
async fn a_lost_connection_says_the_changes_are_lost() {
    let (_database, mut tab, mut watcher, _sent) = open(TransactionMode::Smart).await;
    execute(&mut tab, "INSERT INTO kept VALUES (1)").await;
    kill(&mut watcher).await;

    let events = commit(&mut tab).await;

    assert_eq!(refused(&events), Some(ErrorKind::TransactionLost));
    assert_eq!(lost(&events), Some(1));
    assert_eq!(said(&events), Some(None));
    assert_eq!(rows(&mut watcher).await, 0);
}

#[tokio::test]
async fn closing_or_disconnecting_saves_only_what_was_committed_first() {
    for close in [true, false] {
        for keep in [true, false] {
            let (_database, mut tab, mut watcher, _sent) = open(TransactionMode::Smart).await;
            execute(&mut tab, "INSERT INTO kept VALUES (1)").await;
            if keep {
                assert!(done(&commit(&mut tab).await));
            }

            let events = if close {
                tab.close_tab().await
            } else {
                tab.disconnect().await
            };

            assert_eq!(lost(&events), (!keep).then_some(1), "{events:?}");
            assert_eq!(rows(&mut watcher).await, i64::from(keep));
        }
    }
}

#[tokio::test]
async fn a_paused_result_is_drained_before_the_commit() {
    let (_database, mut tab, mut watcher, sent) = open(TransactionMode::Smart).await;
    let events = execute(&mut tab, &format!("INSERT INTO kept VALUES (1); {BIG}")).await;
    assert_eq!(said(&events), Some(Some((1, false))));
    let result = events
        .iter()
        .filter_map(|event| match event {
            Event::ResultStarted { result, .. } => Some(*result),
            _ => None,
        })
        .next_back()
        .unwrap();
    assert_ne!(result, first_result(&events));
    sent.take();

    let committed = commit(&mut tab).await;

    assert!(done(&committed), "{committed:?}");
    assert!(support::portions::pause_ended(&committed));
    assert_eq!(control(&sent.take()), ["COMMIT"]);
    assert_eq!(rows(&mut watcher).await, 1);
    assert_eq!(tab.numbers(result, PORTION - 1, 1).await, [PORTION as i64]);
}
