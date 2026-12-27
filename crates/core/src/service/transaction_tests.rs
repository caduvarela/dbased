//! A tab's transaction through the Core, over scripted sessions (docs/PROJECT.md Part 27).

use std::sync::Arc;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, ErrorKind, Event, ExecuteTarget, PasswordSource,
    PasswordUpdate, RequestId, TabId, TransactionEnd, TransactionMode,
};
use secrecy::SecretString;

use super::scripted_session::SessionLog;
use super::test_support::{Harness, ScriptedConnector, failed_kind, settings};
use crate::TransactionControl;

const TAB: TabId = TabId(1);

struct Fixture {
    harness: Harness,
    log: Arc<SessionLog>,
    next_request: u64,
}

impl Fixture {
    async fn new(mode: TransactionMode) -> Self {
        let connector = ScriptedConnector::default();
        let log = connector.sessions.clone();
        let harness = Harness::with_connector(connector).await;
        let connection = save(&harness, mode).await;
        let password = PasswordSource::Typed(SecretString::from("secret"));
        harness.connect(2, connection, password).await;
        harness
            .send(Command::OpenTab {
                tab: TAB,
                connection,
            })
            .await;
        Self {
            harness,
            log,
            next_request: 10,
        }
    }

    async fn ask(&mut self, build: impl FnOnce(RequestId) -> Command) -> Vec<Event> {
        self.next_request += 1;
        let request = RequestId(self.next_request);
        self.harness.request(build(request), request).await
    }

    async fn run(&mut self, script: &str) -> Vec<Event> {
        let script = script.to_owned();
        self.ask(|request| Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            tab: TAB,
            script,
            target: ExecuteTarget::All,
            confirmed: true,
        })
        .await
    }

    async fn end(&mut self, end: TransactionEnd) -> Vec<Event> {
        self.ask(|request| Command::EndTransaction {
            request,
            tab: TAB,
            end,
        })
        .await
    }

    fn controls(&self) -> Vec<TransactionControl> {
        self.log.controls.lock().unwrap().clone()
    }
}

async fn save(harness: &Harness, mode: TransactionMode) -> ConnectionId {
    let settings = ConnectionSettings {
        transaction_mode: mode,
        ..settings("local")
    };
    let request = RequestId(1);
    let command = Command::SaveConnection {
        request,
        id: None,
        settings,
        password: PasswordUpdate::Keep,
        ssh_secret: PasswordUpdate::Keep,
        folder: None,
    };
    match harness.request(command, request).await.last() {
        Some(Event::ConnectionSaved { id, .. }) => *id,
        other => panic!("expected ConnectionSaved, got {other:?}"),
    }
}

fn waiting(events: &[Event]) -> Option<Option<u32>> {
    events.iter().rev().find_map(|event| match event {
        Event::TransactionChanged { transaction, .. } => {
            Some(transaction.map(|open| open.statements))
        }
        _ => None,
    })
}

#[tokio::test]
async fn off_never_asks_the_session_to_control_anything() {
    let mut fixture = Fixture::new(TransactionMode::Off).await;

    let events = fixture.run("update t; select 1").await;

    assert_eq!(waiting(&events), None);
    assert!(fixture.controls().is_empty());
}

#[tokio::test]
async fn smart_begins_once_and_counts_only_the_writes() {
    let mut fixture = Fixture::new(TransactionMode::Smart).await;

    let events = fixture.run("select 1; update t; select 1; delete t").await;

    assert_eq!(waiting(&events), Some(Some(2)), "{events:?}");
    assert_eq!(fixture.controls(), [TransactionControl::Begin]);
    let executed = fixture.log.executed.lock().unwrap().len();
    assert_eq!(executed, 4, "BEGIN is not shown as a statement");
}

#[tokio::test]
async fn a_refused_commit_keeps_the_count() {
    let mut fixture = Fixture::new(TransactionMode::Smart).await;
    fixture.run("update refuse_commit").await;

    let events = fixture.end(TransactionEnd::Commit).await;

    let answer = events.last().unwrap();
    assert_eq!(failed_kind(answer), ErrorKind::Database);
    assert_eq!(waiting(&events), None);
    let after = fixture.run("update t").await;
    assert_eq!(waiting(&after), Some(Some(2)));
}

#[tokio::test]
async fn a_session_lost_during_the_commit_is_unknown_not_lost() {
    let mut fixture = Fixture::new(TransactionMode::Smart).await;
    fixture.run("update lose_commit").await;

    let events = fixture.end(TransactionEnd::Commit).await;

    let answer = events.last().unwrap();
    assert_eq!(failed_kind(answer), ErrorKind::CommitUnknown);
    assert_eq!(waiting(&events), Some(None));
    let lost = events
        .iter()
        .any(|event| matches!(event, Event::ChangesLost { .. }));
    assert!(!lost, "{events:?}");
}

#[tokio::test]
async fn a_tab_that_ends_nothing_by_itself_reports_what_closing_discards() {
    let mut fixture = Fixture::new(TransactionMode::Manual).await;
    fixture.run("select 1").await;

    fixture.harness.send(Command::CloseTab { tab: TAB }).await;

    loop {
        match fixture.harness.next_event().await {
            Event::ChangesLost { statements, .. } => {
                assert_eq!(statements, 1);
                break;
            }
            Event::TabClosed { .. } => panic!("closed without saying what was lost"),
            _ => {}
        }
    }
    assert_eq!(fixture.controls(), [TransactionControl::Begin]);
}

#[tokio::test]
async fn each_tab_override_wins_over_the_connection() {
    let mut fixture = Fixture::new(TransactionMode::Manual).await;
    let mode = Some(TransactionMode::Off);
    fixture
        .harness
        .send(Command::SetTransactionMode { tab: TAB, mode })
        .await;

    fixture.run("update t").await;

    assert!(fixture.controls().is_empty());
}
