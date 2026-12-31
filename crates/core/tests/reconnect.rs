#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Connections found dead: what runs again, what does not, and what is said (docs/PROJECT.md
//! Part 31).

mod support;

use std::time::Duration;

use dbased_commands::{
    BrowseId, Command, CsvOptions, ErrorKind, Event, ExecuteTarget, ExecutionStatus, ExportFormat,
    ExportStatus, MetadataNode, Parameters, TableName, TransactionMode,
};
use support::footprint::{Footprint, Watcher};
use support::network::Network;
use support::portions::{BIG, TAB, first_result, replaced};
use support::restart::Restartable;
use support::subject::{KINDS, Kind, Subject};
use support::transactions::{done, execute, lost, refused, set_mode};

/// Longer than a session is trusted without asking (`tab/upkeep.rs`).
const UNUSED: Duration = Duration::from_secs(6);
const LONG_PAUSE: u64 = 600;

fn notices(events: &[Event]) -> usize {
    let is_notice = |event: &&Event| matches!(event, Event::SessionReplaced { .. });
    events.iter().filter(is_notice).count()
}

fn aborted(events: &[Event]) -> Option<ErrorKind> {
    match events.last() {
        Some(Event::ExecutionFinished {
            status: ExecutionStatus::Aborted { error, .. },
            ..
        }) => Some(error.kind.clone()),
        _ => None,
    }
}

async fn kill_and_wait(subject: &mut Subject) {
    subject.watcher.kill_all().await;
    tokio::time::sleep(UNUSED).await;
}

/// A write on a session found dead: done once, on a new one, and said once.
async fn assert_replaced(subject: &mut Subject) {
    let before = subject.targets().await;
    let events = subject.tab.run("INSERT INTO target VALUES (1)").await;
    assert_eq!(notices(&events), 1, "{:?}: {events:?}", subject.kind);
    assert_eq!(subject.targets().await, before + 1);
    let events = subject.tab.run("SELECT 1").await;
    assert_eq!(notices(&events), 0);
}

#[tokio::test]
async fn a_session_ended_by_the_administrator_is_replaced_and_the_statement_runs_once() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        subject.tab.run("SELECT 1").await;
        kill_and_wait(&mut subject).await;
        assert_replaced(&mut subject).await;
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
async fn a_session_cut_or_silenced_by_the_network_is_replaced() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        subject.tab.run("SELECT 1").await;
        subject.network.cut();
        tokio::time::sleep(UNUSED).await;
        assert_replaced(&mut subject).await;

        subject.network.silence();
        tokio::time::sleep(UNUSED).await;
        assert_replaced(&mut subject).await;
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
async fn a_session_mysql_closed_for_being_idle_is_replaced() {
    let mut subject = Kind::MySql.open(LONG_PAUSE).await;
    subject.tab.run("SET SESSION wait_timeout = 2").await;
    tokio::time::sleep(UNUSED).await;

    let events = subject.tab.run("SELECT 1").await;

    assert_eq!(notices(&events), 1, "{events:?}");
    subject.tab.rig.close().await;
}

#[tokio::test]
async fn a_lost_transaction_is_told_and_nothing_runs_over_it() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        set_mode(&subject.tab, TransactionMode::Smart).await;
        subject.tab.run("INSERT INTO target VALUES (1)").await;
        kill_and_wait(&mut subject).await;

        let events = execute(&mut subject.tab, "INSERT INTO target VALUES (2)").await;

        assert_eq!(refused(&events), Some(ErrorKind::TransactionLost));
        assert_eq!(lost(&events), Some(1), "{kind:?}: {events:?}");
        assert_eq!(notices(&events), 0);
        assert_eq!(subject.targets().await, 0);
        assert!(done(&execute(&mut subject.tab, "SELECT 1").await));
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
async fn a_write_is_not_moved_to_another_schema() {
    let mut subject = Kind::Postgres.open(LONG_PAUSE).await;
    let other = "CREATE SCHEMA other; CREATE TABLE other.target (n INT)";
    subject.watcher.admin(other).await.unwrap();
    subject.tab.run("SET search_path = other").await;
    kill_and_wait(&mut subject).await;

    let write = "INSERT INTO target VALUES (1)";
    let events = execute(&mut subject.tab, write).await;

    assert_eq!(refused(&events), Some(ErrorKind::SessionSettingsLost));
    assert_eq!(subject.targets().await, 0);
    subject.tab.run(write).await;
    assert_eq!(subject.targets().await, 1);
    subject.tab.rig.close().await;
}

/// Sends `script` and waits until the server runs it.
async fn start(subject: &mut Subject, script: &str) -> dbased_commands::RequestId {
    let request = subject.tab.rig.request_id();
    let command = Command::Execute {
        parameters: Parameters::AsWritten,
        request,
        tab: TAB,
        script: script.to_owned(),
        target: ExecuteTarget::All,
        confirmed: true,
    };
    subject.tab.rig.send(command).await;
    let running = |found: Footprint| found.active == 1;
    subject.watcher.until(UNUSED, running).await;
    request
}

#[tokio::test]
async fn a_statement_that_was_sent_never_runs_again_by_itself() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        // @NOTE: read as well as write: whoever reads may be calling a function that writes.
        let write = match kind {
            Kind::Postgres => "INSERT INTO target SELECT 1 FROM pg_sleep(30)",
            Kind::MySql => "INSERT INTO target SELECT SLEEP(30)",
        };
        for script in [write.to_owned(), kind.sleep(30)] {
            let request = start(&mut subject, &script).await;
            subject.network.cut();
            let events = subject.tab.rig.until_terminal(request).await;

            assert_eq!(
                aborted(&events),
                Some(ErrorKind::LostWhileRunning),
                "{kind:?}: {events:?}"
            );
            assert_eq!(notices(&events), 0);
            tokio::time::sleep(Duration::from_secs(1)).await;
            // @NOTE: the server may still be at the one that was sent; ending it leaves none.
            assert!(subject.watcher.look().await.active <= 1);
            subject.watcher.kill_all().await;
            let quiet = |found: Footprint| found.active == 0;
            subject.watcher.until(UNUSED, quiet).await;
            // @NOTE: MySQL ends the sleep early and saves the row: "may have finished" is true.
            assert!(subject.targets().await <= 1);
        }
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
async fn browsing_metadata_and_counts_find_a_new_connection_by_themselves() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        let (connection, schema) = (subject.tab.connection, subject.schema.clone());
        subject.tab.rig.open_ok(1, connection, &schema, "big").await;
        for silent in [false, true] {
            match silent {
                true => subject.network.silence(),
                false => subject.watcher.kill_all().await,
            }
            subject.tab.rig.more_ok(1).await;
            let count = support::count::statement(connection, None, "SELECT * FROM big");
            assert_eq!(subject.tab.rig.count(count).await, 40_000);
            let node = MetadataNode::Schema {
                schema: schema.clone(),
            };
            let events = subject
                .tab
                .rig
                .ask(|request| Command::LoadChildren {
                    request,
                    connection,
                    node,
                })
                .await;
            assert!(
                matches!(events.last(), Some(Event::ChildrenLoaded { .. })),
                "{kind:?} {silent}: {events:?}"
            );
        }
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
async fn a_held_browse_export_runs_and_a_waiting_read_can_be_cancelled() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        let (connection, schema) = (subject.tab.connection, subject.schema.clone());
        subject.tab.rig.open_ok(1, connection, &schema, "big").await;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("big.csv");

        subject.network.silence();
        let events = subject
            .tab
            .rig
            .ask(|request| Command::ExportBrowse {
                request,
                browse: BrowseId(1),
                path: path.clone(),
                format: ExportFormat::Csv(CsvOptions::default()),
            })
            .await;
        assert!(
            matches!(
                events.last(),
                Some(Event::ExportFinished {
                    status: ExportStatus::Completed,
                    ..
                })
            ),
            "{kind:?}: {events:?}"
        );

        subject.network.silence();
        let request = subject.tab.rig.request_id();
        let table = TableName {
            schema,
            name: "big".into(),
        };
        subject
            .tab
            .rig
            .send(Command::OpenBrowse {
                request,
                browse: BrowseId(2),
                connection,
                table,
                filter: None,
            })
            .await;
        subject
            .tab
            .rig
            .send(Command::CancelBrowse { request })
            .await;
        let events = subject.tab.rig.until_terminal(request).await;
        let cancelled = matches!(
            events.last(),
            Some(Event::RequestFailed { error, .. }) if error.kind == ErrorKind::BrowseCancelled
        );
        assert!(cancelled, "{kind:?}: {events:?}");
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
// @NOTE: far more rows than had reached this side when the connection was lost.
async fn load_more_after_a_lost_pause_reads_the_result_again() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        let result = first_result(&subject.tab.run(BIG).await);
        kill_and_wait(&mut subject).await;

        let events = subject.tab.more(result, Some(30_000)).await;

        assert!(replaced(&events), "{kind:?}: {events:?}");
        assert_eq!(subject.tab.numbers(result, 50, 2).await, [51, 52]);
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
async fn a_restarted_server_is_used_again_without_connecting_by_hand() {
    for kind in KINDS {
        let server = Restartable::start(kind).await;
        let mut watcher = Watcher::at(kind, server.port().await, "").await;
        watcher.admin("CREATE DATABASE work").await.unwrap();
        let mut watcher = Watcher::at(kind, server.port().await, "work").await;
        let table = "CREATE TABLE target (n INT)";
        watcher.admin(table).await.unwrap();
        let network = Network::to(server.port().await).await;
        let mut tab = kind.join(network.port, "work").await;
        tab.run("SELECT 1").await;

        server.restart().await;
        network.lead_to(server.port().await);
        let mut watcher = Watcher::at(kind, server.port().await, "work").await;
        tokio::time::sleep(UNUSED).await;
        let events = tab.run("INSERT INTO target VALUES (1)").await;

        assert_eq!(notices(&events), 1, "{kind:?}: {events:?}");
        assert_eq!(watcher.count("SELECT COUNT(*) FROM target").await, 1);
        tab.rig.close().await;
        server.remove().await;
    }
}

/// Asked without a statement, so what the next one may ask about is still there.
#[tokio::test]
async fn asking_whether_the_session_lives_leaves_row_count_and_warnings() {
    let mut subject = Kind::MySql.open(LONG_PAUSE).await;
    subject
        .tab
        .run("INSERT INTO target VALUES (1), (2), (3)")
        .await;
    tokio::time::sleep(UNUSED).await;
    assert_eq!(subject.tab.value("SELECT ROW_COUNT()").await, 3);

    subject.tab.run("DROP TABLE IF EXISTS not_there").await;
    tokio::time::sleep(UNUSED).await;
    assert_eq!(subject.tab.value("SELECT @@warning_count").await, 1);
    subject.tab.rig.close().await;
}
