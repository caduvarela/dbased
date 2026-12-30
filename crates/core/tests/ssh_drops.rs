#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A tunnel cut in front of real Postgres and MySQL: idle, in a transaction, during a run,
//! during a commit and while paused (docs/PROJECT.md 28.6 and Part 27).

#[allow(dead_code)]
#[path = "support/certificates.rs"]
mod certificates;
#[allow(dead_code)]
#[path = "support/rig.rs"]
mod rig;
#[path = "support/ssh.rs"]
mod ssh;
#[path = "support/ssh_database.rs"]
mod ssh_database;

use std::sync::Arc;

use certificates::{DATABASES, Database, PASSWORD, Server, server};
use dbased_commands::{
    Command, ConnectionId, ConnectionState, CountTarget, ErrorKind, Event, MetadataNode,
    Parameters, TabId, TlsMode, TransactionEnd, TransactionMode,
};
use rig::Rig;
use ssh::server::{Rules, TestServer};
use ssh::{Isolated, Network, Wire, save, set_keepalive, trust_and_connect};
use ssh_database::{Admin, execute, finished, open_tab, run, settings};

const TAB: TabId = TabId(1);
/// Three unanswered questions, one a second: a silent drop is noticed in about four.
const KEEPALIVE_SECONDS: u64 = 1;

struct Cut {
    rig: Rig,
    ssh: TestServer,
    wire: Wire,
    id: ConnectionId,
    database: Arc<Server>,
    admin: Admin,
}

/// A connected tab in smart transaction mode, over a wire, with an empty table of its own.
async fn start(kind: Database, table: &str) -> Cut {
    let database = server(kind);
    // @NOTE: only turns TLS on; no test here depends on which certificate is shown.
    drop(database.show("good").await);
    let mut admin = Admin::open(&database).await;
    admin.run(&format!("DROP TABLE IF EXISTS {table}")).await;
    admin.run(&format!("CREATE TABLE {table} (id int)")).await;
    let ssh = TestServer::start(Rules::default()).await;
    let wire = Wire::start(ssh.port).await;
    let mut rig = Rig::start_with(Arc::new(Isolated::new())).await;
    set_keepalive(&mut rig, KEEPALIVE_SECONDS).await;
    let settings = settings(&database, wire.port, "127.0.0.1", TlsMode::Require);
    let id = save(&mut rig, settings, PASSWORD).await;
    trust_and_connect(&mut rig, id).await;
    open_tab(&rig, TAB, id).await;
    rig.send(Command::SetTransactionMode {
        tab: TAB,
        mode: Some(TransactionMode::Smart),
    })
    .await;
    Cut {
        rig,
        ssh,
        wire,
        id,
        database,
        admin,
    }
}

fn is_loss(event: &Event) -> bool {
    matches!(event, Event::Error { error } if matches!(error.kind, ErrorKind::SshLost(_)))
}

/// Reads until the loss was said and `done` was seen, in either order.
async fn until_lost_and(rig: &Rig, done: impl Fn(&Event) -> bool) -> Vec<Event> {
    let mut seen: Vec<Event> = Vec::new();
    while !(seen.iter().any(is_loss) && seen.iter().any(&done)) {
        seen.push(rig.next_event().await);
    }
    seen
}

fn assert_told_once(events: &[Event], id: ConnectionId) {
    assert_eq!(events.iter().filter(|event| is_loss(event)).count(), 1);
    assert!(events.contains(&Event::ConnectionStateChanged {
        id,
        state: ConnectionState::Disconnected,
    }));
}

fn changes_lost(event: &Event) -> bool {
    matches!(event, Event::ChangesLost { .. })
}

/// The next run connects again by itself, once, and runs only what it is given.
async fn assert_reconnects(cut: &mut Cut, table: &str, rows: i64) {
    cut.wire.set(Network::Works);
    let events = run(&mut cut.rig, TAB, &format!("SELECT * FROM {table}")).await;
    assert!(finished(&events), "{events:?}");
    let connects = events
        .iter()
        .filter(|event| {
            matches!(event, Event::ConnectionStateChanged { state, .. }
                if *state == ConnectionState::Connecting)
        })
        .count();
    assert_eq!(connects, 1, "{events:?}");
    let count = format!("SELECT count(*) FROM {table}");
    assert_eq!(cut.admin.count(&count).await, rows);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_silent_drop_while_idle_loses_the_transaction_and_reconnects_at_the_next_run() {
    for kind in DATABASES {
        let mut cut = start(kind, "drop_idle").await;
        let events = run(&mut cut.rig, TAB, "INSERT INTO drop_idle VALUES (1)").await;
        assert!(finished(&events), "{kind:?}: {events:?}");

        cut.wire.set(Network::Silent);
        let events = until_lost_and(&cut.rig, changes_lost).await;

        assert_told_once(&events, cut.id);
        assert_reconnects(&mut cut, "drop_idle", 0).await;
        cut.rig.close().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drop_during_a_run_fails_it_and_nothing_runs_again() {
    for kind in DATABASES {
        let mut cut = start(kind, "drop_run").await;
        let (sleep, marker) = match kind {
            Database::Postgres => ("SELECT pg_sleep(20)", "pg_sleep(20)"),
            Database::MySql => ("SELECT SLEEP(20)", "SLEEP(20)"),
        };
        let request = cut.rig.request_id();
        let script = format!("INSERT INTO drop_run VALUES (1); {sleep}");
        cut.rig.send(execute(request, TAB, &script)).await;
        cut.admin.wait_for_running(marker).await;

        cut.wire.cut().await;
        let ended = |event: &Event| matches!(event, Event::ExecutionFinished { .. });
        let mut events = until_lost_and(&cut.rig, ended).await;
        if !events.iter().any(changes_lost) {
            events.extend(cut.rig.until(changes_lost).await);
        }

        assert_told_once(&events, cut.id);
        assert!(!finished_at_all(&events), "{kind:?}: {events:?}");
        // @NOTE: the result says why, not what the driver saw of a closed socket.
        let failures: Vec<&str> = events
            .iter()
            .filter_map(|event| match event {
                Event::ResultFinished { outcome, .. } => outcome.error.as_ref(),
                _ => None,
            })
            .map(|error| error.message.as_str())
            .collect();
        assert!(
            failures
                .iter()
                .all(|message| message.contains("the SSH connection was lost")),
            "{kind:?}: {failures:?}"
        );
        assert_reconnects(&mut cut, "drop_run", 0).await;
        cut.rig.close().await;
    }
}

fn finished_at_all(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| finished(std::slice::from_ref(event)))
}

/// Makes the next commit of `table` wait, and returns the word that finds it running.
async fn slow_commit(admin: &mut Admin, kind: Database, table: &str) -> &'static str {
    match kind {
        Database::Postgres => {
            admin
                .run(
                    "CREATE OR REPLACE FUNCTION slow_commit() RETURNS trigger LANGUAGE plpgsql \
                     AS $$ BEGIN PERFORM pg_sleep(20); RETURN NULL; END $$",
                )
                .await;
            admin
                .run(&format!(
                    "CREATE CONSTRAINT TRIGGER slow AFTER INSERT ON {table} \
                     DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION slow_commit()"
                ))
                .await;
            "COMMIT"
        }
        // @NOTE: a global read lock holds every commit back until it is released.
        Database::MySql => "COMMIT",
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drop_during_a_commit_is_told_as_unknown() {
    for kind in DATABASES {
        let mut cut = start(kind, "drop_commit").await;
        let marker = slow_commit(&mut cut.admin, kind, "drop_commit").await;
        let events = run(&mut cut.rig, TAB, "INSERT INTO drop_commit VALUES (1)").await;
        assert!(finished(&events), "{kind:?}: {events:?}");
        let mut lock = Admin::open(&cut.database).await;
        if kind == Database::MySql {
            lock.run("FLUSH TABLES WITH READ LOCK").await;
        }
        let request = cut.rig.request_id();
        cut.rig
            .send(Command::EndTransaction {
                request,
                tab: TAB,
                end: TransactionEnd::Commit,
            })
            .await;
        cut.admin.wait_for_running(marker).await;

        cut.wire.cut().await;
        let failed = |event: &Event| matches!(event, Event::RequestFailed { .. });
        let events = until_lost_and(&cut.rig, failed).await;

        assert_told_once(&events, cut.id);
        let unknown = events.iter().any(|event| {
            matches!(event, Event::RequestFailed { error, .. }
                if error.kind == ErrorKind::CommitUnknown)
        });
        assert!(unknown, "{kind:?}: {events:?}");
        if kind == Database::MySql {
            lock.run("UNLOCK TABLES").await;
        }
        cut.wire.set(Network::Works);
        // @NOTE: whether it was saved is the server's business; it must not be sent again.
        let again = run(&mut cut.rig, TAB, "SELECT 1").await;
        assert!(finished(&again), "{kind:?}: {again:?}");
        let saved = cut.admin.count("SELECT count(*) FROM drop_commit").await;
        assert!(saved <= 1, "{kind:?}: {saved}");
        cut.rig.close().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_commit_right_after_a_silent_drop_says_the_changes_are_lost() {
    for kind in DATABASES {
        let mut cut = start(kind, "drop_late").await;
        let events = run(&mut cut.rig, TAB, "INSERT INTO drop_late VALUES (1)").await;
        assert!(finished(&events), "{kind:?}: {events:?}");

        cut.wire.set(Network::Silent);
        let request = cut.rig.request_id();
        cut.rig
            .send(Command::EndTransaction {
                request,
                tab: TAB,
                end: TransactionEnd::Commit,
            })
            .await;
        let failed = |event: &Event| matches!(event, Event::RequestFailed { .. });
        let events = until_lost_and(&cut.rig, failed).await;

        let lost = events.iter().any(|event| {
            matches!(event, Event::RequestFailed { error, .. }
                if error.kind == ErrorKind::TransactionLost)
        });
        assert!(lost, "{kind:?}: {events:?}");
        assert!(events.iter().any(changes_lost), "{kind:?}: {events:?}");
        assert_reconnects(&mut cut, "drop_late", 0).await;
        cut.rig.close().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drop_while_paused_is_told_once_and_a_changed_key_is_refused_at_the_reconnect() {
    for kind in DATABASES {
        let mut cut = start(kind, "drop_paused").await;
        cut.rig
            .send(Command::SetPortionRows {
                tab: TAB,
                rows: Some(10),
            })
            .await;
        let many = "SELECT a.table_name FROM information_schema.columns a \
                    CROSS JOIN information_schema.columns b";
        let events = run(&mut cut.rig, TAB, many).await;
        assert!(finished(&events), "{kind:?}: {events:?}");

        cut.wire.cut().await;
        let released = |event: &Event| {
            matches!(event, Event::SessionStateChanged { state, .. }
                if *state == dbased_commands::SessionState::NotOpen)
        };
        let events = until_lost_and(&cut.rig, released).await;
        assert_told_once(&events, cut.id);

        cut.ssh.rules.lock().unwrap().host_keys = vec![ssh::key(2)];
        let attempts = cut.ssh.attempts().len();
        let refused = run(&mut cut.rig, TAB, "SELECT 1").await;
        assert!(
            matches!(refused.last(), Some(Event::RequestFailed { error, .. })
                if error.kind == ErrorKind::SshHostKeyChanged),
            "{kind:?}: {refused:?}"
        );
        assert_eq!(cut.ssh.attempts().len(), attempts, "a secret was sent");
        cut.rig.close().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_click_after_a_drop_reconnects_once_and_is_served() {
    for kind in DATABASES {
        let mut cut = start(kind, "drop_click").await;
        cut.wire.set(Network::Silent);
        let gone = |event: &Event| {
            matches!(event, Event::ConnectionStateChanged { state, .. }
                if *state == ConnectionState::Disconnected)
        };
        let events = until_lost_and(&cut.rig, gone).await;
        assert_told_once(&events, cut.id);
        cut.wire.set(Network::Works);

        let connection = cut.id;
        let mut events = cut
            .rig
            .ask(|request| Command::LoadChildren {
                request,
                connection,
                node: MetadataNode::Connection,
            })
            .await;
        assert!(
            matches!(events.last(), Some(Event::ChildrenLoaded { .. })),
            "{kind:?}: {events:?}"
        );
        let target = CountTarget::Statement {
            parameters: Parameters::AsWritten,
            connection,
            tab: None,
            sql: "SELECT * FROM drop_click".into(),
        };
        let count = cut
            .rig
            .ask(|request| Command::CountRows { request, target })
            .await;
        assert!(
            matches!(count.last(), Some(Event::RowsCounted { .. })),
            "{kind:?}: {count:?}"
        );
        events.extend(count);
        let connects = events.iter().filter(|event| {
            matches!(event, Event::ConnectionStateChanged { state, .. }
                if *state == ConnectionState::Connecting)
        });
        assert_eq!(connects.count(), 1);
        cut.rig.close().await;
    }
}
