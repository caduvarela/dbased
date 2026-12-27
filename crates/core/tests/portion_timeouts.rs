#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A pause never makes a statement fail or a transaction abort (docs/PROJECT.md 26.1): a
//! session with a time limit does not keep a statement open. And the drain that ends a pause
//! inside a transaction can be cancelled by hand. `server_timeouts.rs` shows the limits.

mod support;

use std::time::Duration;

use dbased_commands::{
    Command, CountTarget, CsvOptions, Event, ExecutionStatus, ExportFormat, ResultStatus,
    SessionState,
};
use support::portions::{
    BIG, PORTION, TAB, Tab, finished, first_result, mysql_tab, numbers_from, pause_ended,
    postgres_tab, replaced, states,
};

/// Long enough that no statement of a test reaches it.
const UNREACHED: &str = "60000";

async fn closes_at_the_portion(tab: &mut Tab, sql: &str) {
    let events = tab.run(sql).await;
    assert_eq!(
        finished(&events),
        [(ResultStatus::MoreRows, PORTION)],
        "{sql}"
    );
}

async fn stays_open(tab: &mut Tab) {
    let events = tab.run(BIG).await;
    assert_eq!(finished(&events), [(ResultStatus::Paused, PORTION)]);
}

/// With a limit set by hand in the tab, outside and inside a transaction.
async fn limited_by(tab: &mut Tab, set: &str, unset: &str, begin: &str) {
    stays_open(tab).await;
    tab.run(set).await;
    closes_at_the_portion(tab, BIG).await;
    tab.run(begin).await;
    tab.run("INSERT INTO kept VALUES (1)").await;
    let events = tab.run(BIG).await;
    assert_eq!(finished(&events), [(ResultStatus::MoreRows, PORTION)]);
    assert_eq!(tab.value("SELECT count(*) FROM kept").await, 1);
    let result = first_result(&events);
    let again = tab.more(result, None).await;
    assert!(replaced(&again), "{again:?}");
    assert_eq!(finished(&again), [(ResultStatus::MoreRows, 2 * PORTION)]);
    assert_eq!(tab.numbers(result, 0, 100).await, numbers_from(1, 100));
    tab.run("ROLLBACK").await;
    // Nothing is remembered: the next statement asks again.
    tab.run(unset).await;
    stays_open(tab).await;
}

#[tokio::test]
async fn postgres_with_a_timeout_does_not_keep_a_statement_open() {
    let (database, mut tab) = postgres_tab(120).await;
    let mut admin = database.connection().await;
    sqlx::raw_sql("CREATE TABLE kept (n int)")
        .execute(&mut admin)
        .await
        .unwrap();

    for name in ["statement_timeout", "transaction_timeout"] {
        let set = format!("SET {name} = {UNREACHED}");
        let unset = format!("SET {name} = 0");
        limited_by(&mut tab, &set, &unset, "BEGIN").await;
    }
    // Set for the transaction only, or by the statement itself.
    tab.run("BEGIN").await;
    tab.run("SET LOCAL statement_timeout = 60000").await;
    closes_at_the_portion(&mut tab, BIG).await;
    tab.run("COMMIT").await;
    stays_open(&mut tab).await;
    let by_itself = "SELECT n, set_config('statement_timeout', '0', false) FROM big";
    closes_at_the_portion(&mut tab, by_itself).await;
    // The question does not get in the way of the isolation level.
    tab.run("BEGIN").await;
    tab.run("SHOW search_path").await;
    tab.run("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        .await;
    tab.run("ROLLBACK").await;
    tab.rig.close().await;
}

#[tokio::test]
async fn mysql_with_a_time_limit_does_not_keep_a_statement_open() {
    let (database, mut tab) = mysql_tab(120).await;
    database.setup(&["CREATE TABLE kept (n int)"]).await;

    let set = format!("SET SESSION max_execution_time = {UNREACHED}");
    let unset = "SET SESSION max_execution_time = 0";
    limited_by(&mut tab, &set, unset, "START TRANSACTION").await;
    let hinted = format!("SELECT /*+ MAX_EXECUTION_TIME({UNREACHED}) */ n, filler FROM big");
    closes_at_the_portion(&mut tab, &hinted).await;
    tab.rig.close().await;
}

#[tokio::test]
async fn mysql_keeps_what_the_statement_before_left_to_ask_about() {
    let (database, mut tab) = mysql_tab(120).await;
    database.setup(&["CREATE TABLE kept (n int)"]).await;

    tab.run("INSERT INTO kept VALUES (1), (2), (3)").await;
    assert_eq!(tab.value("SELECT ROW_COUNT()").await, 3);
    tab.run("SELECT 1/0").await;
    let warnings = tab.run("SHOW WARNINGS").await;
    assert_eq!(finished(&warnings), [(ResultStatus::Completed, 1)]);
    tab.rig.close().await;
}

/// A pause whose drain takes minutes: after the first rows, each one sleeps.
async fn paused_in_a_transaction(tab: &mut Tab, begin: &str, slow: &str) {
    tab.run(begin).await;
    tab.run("INSERT INTO kept VALUES (1)").await;
    stays_open_on(tab, slow).await;
}

async fn stays_open_on(tab: &mut Tab, sql: &str) {
    let events = tab.run(sql).await;
    assert_eq!(finished(&events), [(ResultStatus::Paused, PORTION)]);
}

/// Sends a run that has to wait for the drain, then cancels it.
async fn cancel_the_waiting_run(tab: &mut Tab) -> Vec<Event> {
    let request = tab.rig.request_id();
    let script = "SELECT 1".to_owned();
    tab.rig
        .send(Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            tab: TAB,
            script,
            target: dbased_commands::ExecuteTarget::All,
            confirmed: true,
        })
        .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(tab.rig.link.events.is_empty(), "it waits for the drain");
    tab.rig.send(Command::Cancel { tab: TAB, request }).await;
    let events = tab.rig.until_terminal(request).await;
    assert!(
        matches!(
            events.last(),
            Some(Event::ExecutionFinished {
                status: ExecutionStatus::Cancelled { .. },
                ..
            })
        ),
        "{events:?}"
    );
    assert!(pause_ended(&events), "{events:?}");
    events
}

const POSTGRES_SLOW: &str = "SELECT n, filler FROM big \
    WHERE CASE WHEN n > 2000 THEN pg_sleep(0.05) IS NOT NULL ELSE true END";

#[tokio::test]
async fn postgres_cancels_by_hand_the_drain_another_run_waits_for() {
    let (database, mut tab) = postgres_tab(120).await;
    let mut admin = database.connection().await;
    sqlx::raw_sql("CREATE TABLE kept (n int)")
        .execute(&mut admin)
        .await
        .unwrap();
    paused_in_a_transaction(&mut tab, "BEGIN", POSTGRES_SLOW).await;

    let events = cancel_the_waiting_run(&mut tab).await;

    // A cancel by hand aborts the transaction, and the session stays.
    assert!(
        states(&events).contains(&SessionState::TransactionAborted),
        "{events:?}"
    );
    tab.run("ROLLBACK").await;
    assert_eq!(tab.value("SELECT count(*) FROM kept").await, 0);
    tab.rig.close().await;
}

#[tokio::test]
async fn postgres_cancels_by_hand_the_drain_the_time_limit_started() {
    let (database, mut tab) = postgres_tab(5).await;
    let mut admin = database.connection().await;
    sqlx::raw_sql("CREATE TABLE kept (n int)")
        .execute(&mut admin)
        .await
        .unwrap();
    paused_in_a_transaction(&mut tab, "BEGIN", POSTGRES_SLOW).await;
    tokio::time::sleep(Duration::from_secs(7)).await;

    let events = cancel_the_waiting_run(&mut tab).await;

    assert!(
        states(&events).contains(&SessionState::TransactionAborted),
        "{events:?}"
    );
    tab.run("ROLLBACK").await;
    tab.rig.close().await;
}

#[tokio::test]
async fn mysql_cancels_by_hand_a_drain_and_keeps_the_transaction() {
    let (database, mut tab) = mysql_tab(120).await;
    database.setup(&["CREATE TABLE kept (n int)"]).await;
    let slow = "SELECT n, filler FROM big WHERE n <= 2000 OR SLEEP(0.05) = 0";
    paused_in_a_transaction(&mut tab, "START TRANSACTION", slow).await;

    cancel_the_waiting_run(&mut tab).await;

    assert_eq!(tab.value("SELECT count(*) FROM kept").await, 1);
    tab.run("COMMIT").await;
    tab.rig.close().await;
}

/// A count and an export of a tab wait for the drain of its paused result; their cancel is
/// the hand that cancels it.
#[tokio::test]
async fn postgres_cancels_the_drain_a_count_or_an_export_waits_for() {
    let (database, mut tab) = postgres_tab(120).await;
    let mut admin = database.connection().await;
    sqlx::raw_sql("CREATE TABLE kept (n int)")
        .execute(&mut admin)
        .await
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    for export in [false, true] {
        paused_in_a_transaction(&mut tab, "BEGIN", POSTGRES_SLOW).await;
        let request = tab.rig.request_id();
        let connection = tab.connection;
        let sql = "SELECT 1".to_owned();
        let (ask, stop) = if export {
            let ask = Command::Export {
                parameters: dbased_commands::Parameters::AsWritten,
                request,
                connection,
                tab: Some(TAB),
                sql,
                path: folder.path().join("out.csv"),
                format: ExportFormat::Csv(CsvOptions::default()),
                confirmed: true,
            };
            (ask, Command::CancelExport { request })
        } else {
            let target = CountTarget::Statement {
                parameters: dbased_commands::Parameters::AsWritten,
                connection,
                tab: Some(TAB),
                sql,
            };
            let ask = Command::CountRows { request, target };
            (ask, Command::CancelCount { request })
        };

        tab.rig.send(ask).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(tab.rig.link.events.is_empty(), "it waits for the drain");
        tab.rig.send(stop).await;
        // @NOTE: the drain would take minutes, so ending here shows that it was cancelled.
        let events = tab
            .rig
            .until(|event| matches!(event, Event::SessionStateChanged { .. }))
            .await;

        assert!(
            states(&events).contains(&SessionState::TransactionAborted),
            "{events:?}"
        );
        tab.run("ROLLBACK").await;
    }
    tab.rig.close().await;
}
