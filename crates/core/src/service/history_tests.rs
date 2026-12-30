//! The history behind the running Core (docs/PROJECT.md Part 20), on temporary directories.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::test_support::{Harness, ScriptedConnector, failed_kind, settings};
use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, ErrorKind, Event, ExecuteTarget, ExecutionStatus,
    HistoryEntry, HistoryOutcome, HistoryPage, HistoryQuery, HistoryRows, LimitKey, Limits,
    PasswordSource, PasswordUpdate, RequestId, ServerKind, TabId,
};

pub(super) const TAB: TabId = TabId(1);

pub(super) struct Fixture {
    pub(super) harness: Harness,
    connection: ConnectionId,
    next: u64,
}

pub(super) fn history_of(root: &Path) -> PathBuf {
    root.join("history")
}

async fn core_over(root: &Path, connector: ScriptedConnector) -> Harness {
    let config = root.join("config.toml");
    Harness::start_recording(config, Arc::new(connector), history_of(root)).await
}

impl Fixture {
    pub(super) async fn new(root: &Path) -> Self {
        Self::with_settings(root, settings("shop")).await
    }

    pub(super) async fn with_settings(root: &Path, settings: ConnectionSettings) -> Self {
        let harness = core_over(root, ScriptedConnector::default()).await;
        let connection = match harness.initial.first() {
            Some(known) => known.id,
            None => save(&harness, None, settings).await,
        };
        let connected = harness.connect(2, connection, PasswordSource::None).await;
        assert!(matches!(connected, Event::RequestCompleted { .. }));
        harness
            .send(Command::OpenTab {
                tab: TAB,
                connection,
            })
            .await;
        Self {
            harness,
            connection,
            next: 100,
        }
    }

    pub(super) fn id(&mut self) -> RequestId {
        self.next += 1;
        RequestId(self.next)
    }

    pub(super) async fn execute(&mut self, script: &str, target: ExecuteTarget) -> Vec<Event> {
        let request = self.id();
        let command = execute(request, script, target);
        self.harness.request(command, request).await
    }

    pub(super) async fn run(&mut self, script: &str) -> Vec<Event> {
        self.execute(script, ExecuteTarget::All).await
    }

    pub(super) async fn page(&mut self) -> HistoryPage {
        let request = self.id();
        page(&self.harness, request).await
    }

    pub(super) async fn entries(&mut self) -> Vec<HistoryEntry> {
        self.page().await.entries
    }

    pub(super) async fn texts(&mut self) -> Vec<String> {
        let entries = self.entries().await;
        entries.iter().map(|entry| entry.sql.to_string()).collect()
    }

    pub(super) async fn keep(&mut self, enabled: bool) -> Vec<Event> {
        let request = self.id();
        let command = Command::SetHistoryKeeping { request, enabled };
        self.harness.request(command, request).await
    }
}

pub(super) fn execute(request: RequestId, script: &str, target: ExecuteTarget) -> Command {
    Command::Execute {
        parameters: dbased_commands::Parameters::AsWritten,
        request,
        tab: TAB,
        script: script.to_owned(),
        target,
        confirmed: false,
    }
}

pub(super) async fn save(
    harness: &Harness,
    id: Option<ConnectionId>,
    settings: ConnectionSettings,
) -> ConnectionId {
    let request = RequestId(1);
    let command = Command::SaveConnection {
        request,
        id,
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

pub(super) async fn page(harness: &Harness, request: RequestId) -> HistoryPage {
    let command = Command::SearchHistory {
        request,
        query: HistoryQuery::default(),
    };
    let events = harness.request(command, request).await;
    match events.into_iter().last() {
        Some(Event::HistoryLoaded { page, .. }) => page,
        other => panic!("expected a page, got {other:?}"),
    }
}

#[tokio::test]
async fn a_run_is_found_right_after_its_terminal_event() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;

    fixture.run("  rows 3  ").await;

    let entry = fixture.entries().await.remove(0);
    assert_eq!(&*entry.sql, "rows 3");
    assert_eq!(entry.rows, Some(HistoryRows::Returned(3)));
    assert_eq!(entry.outcome, HistoryOutcome::Completed);
    assert_eq!(entry.connection.id, fixture.connection);
    assert_eq!(entry.connection.name, "shop");
    assert_eq!(entry.database.as_deref(), Some("app"));
    assert_eq!(entry.statements, 1);
}

#[tokio::test]
async fn each_target_records_its_own_text_and_rows() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;
    let script = "rows 1; affect 7;\n";

    fixture
        .execute(script, ExecuteTarget::Current { cursor: 10 })
        .await;
    let selection = ExecuteTarget::Selection { start: 0, end: 8 };
    fixture.execute(script, selection).await;
    fixture.run(script).await;

    let found: Vec<(String, u32, Option<HistoryRows>)> = fixture
        .entries()
        .await
        .iter()
        .map(|entry| (entry.sql.to_string(), entry.statements, entry.rows))
        .collect();
    let expected = [
        ("rows 1; affect 7;".to_owned(), 2, None),
        ("rows 1;".to_owned(), 1, Some(HistoryRows::Returned(1))),
        ("affect 7".to_owned(), 1, Some(HistoryRows::Affected(7))),
    ];
    assert_eq!(found, expected);
}

#[tokio::test]
async fn failures_and_cancels_say_where_they_stopped() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;

    fixture.run("rows 1; fail 3; rows 2").await;
    fixture.run("rows 1; dead").await;
    let request = fixture.id();
    let command = execute(request, "sleep", ExecuteTarget::All);
    fixture.harness.send(command).await;
    while !matches!(
        fixture.harness.next_event().await,
        Event::ResultStarted { .. }
    ) {}
    let cancel = Command::Cancel { tab: TAB, request };
    fixture.harness.send(cancel).await;
    fixture.harness.until_terminal(request).await;

    let outcomes: Vec<HistoryOutcome> = fixture
        .entries()
        .await
        .into_iter()
        .map(|entry| entry.outcome)
        .collect();
    let [cancelled, aborted, failed] = &outcomes[..] else {
        panic!("three entries, got {outcomes:?}");
    };
    assert_eq!(*cancelled, HistoryOutcome::Cancelled { statement: 1 });
    assert!(matches!(
        aborted,
        HistoryOutcome::Failed { statement: 2, message } if message.contains("may or may not")
    ));
    let syntax = HistoryOutcome::Failed {
        statement: 2,
        message: "syntax error".to_owned(),
    };
    assert_eq!(*failed, syntax);
}

#[tokio::test]
async fn a_refused_run_is_not_recorded() {
    let root = tempfile::tempdir().unwrap();
    let mut careful = settings("shop");
    careful.confirm_writes = true;
    let mut fixture = Fixture::with_settings(root.path(), careful).await;

    let refused = fixture.run("delete from orders").await;
    let empty = fixture.run("   ").await;

    assert_eq!(
        failed_kind(refused.last().unwrap()),
        ErrorKind::WriteNotConfirmed
    );
    assert_eq!(failed_kind(empty.last().unwrap()), ErrorKind::EmptyScript);
    assert!(fixture.entries().await.is_empty());
}

#[tokio::test]
async fn a_run_cancelled_while_connecting_is_not_recorded() {
    let root = tempfile::tempdir().unwrap();
    let connector = ScriptedConnector {
        connect_delay: Duration::from_millis(300),
        ..ScriptedConnector::default()
    };
    let harness = core_over(root.path(), connector).await;
    let connection = save(&harness, None, settings("shop")).await;
    let open = Command::OpenTab {
        tab: TAB,
        connection,
    };
    harness.send(open).await;
    let connect = Command::Connect {
        request: RequestId(9),
        id: connection,
        password: PasswordSource::None,
        ssh_secret: PasswordSource::Saved,
    };
    harness.send(connect).await;
    let request = RequestId(2);
    harness
        .send(execute(request, "rows 1", ExecuteTarget::All))
        .await;
    harness.send(Command::Cancel { tab: TAB, request }).await;
    let events = harness.until_terminal(request).await;

    assert!(matches!(
        events.last(),
        Some(Event::ExecutionFinished {
            status: ExecutionStatus::Cancelled { .. },
            ..
        })
    ));
    assert!(page(&harness, RequestId(3)).await.entries.is_empty());
}

#[tokio::test]
async fn a_mysql_use_names_the_database_of_the_next_runs() {
    let root = tempfile::tempdir().unwrap();
    let mut mysql = settings("shop");
    if let dbased_commands::Endpoint::Server(server) = &mut mysql.endpoint {
        server.kind = ServerKind::MySql;
    }
    let mut fixture = Fixture::with_settings(root.path(), mysql).await;

    fixture.run("use sales").await;
    fixture.run("rows 1").await;

    let databases: Vec<Option<String>> = fixture
        .entries()
        .await
        .into_iter()
        .map(|entry| entry.database)
        .collect();
    assert_eq!(databases, [Some("sales".into()), Some("app".into())]);
}

#[tokio::test]
async fn a_rename_takes_the_entries_along() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;
    fixture.run("rows 1").await;

    save(
        &fixture.harness,
        Some(fixture.connection),
        settings("shop-prod"),
    )
    .await;

    assert_eq!(fixture.entries().await[0].connection.name, "shop-prod");
}

async fn run_numbered(fixture: &mut Fixture, count: usize) {
    for number in 1..=count {
        fixture.run(&format!("rows {number}")).await;
        // @NOTE: runs that find the queue full are dropped by design, so let it empty.
        if number % 20 == 0 {
            fixture.page().await;
        }
    }
}

async fn set_limit(fixture: &mut Fixture, key: LimitKey, value: u64) {
    let request = fixture.id();
    let command = Command::SetLimits {
        request,
        changes: vec![(key, value)],
    };
    let events = fixture.harness.request(command, request).await;
    assert!(matches!(
        events.last(),
        Some(Event::RequestCompleted { .. })
    ));
}

#[tokio::test]
async fn a_lower_history_limit_deletes_the_older_entries_at_once() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;
    run_numbered(&mut fixture, 102).await;

    set_limit(&mut fixture, LimitKey::HistoryEntries, 100).await;

    let texts = fixture.texts().await;
    assert_eq!(texts.first().map(String::as_str), Some("rows 102"));
    let page = fixture.page().await;
    assert_eq!(page.entries.len(), 100);
    assert!(page.next.is_none(), "the two oldest are gone");
}

#[tokio::test]
async fn the_longest_text_kept_follows_the_limit() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;
    let long = format!("rows 1 -- {}", "x".repeat(2_000));

    set_limit(&mut fixture, LimitKey::HistoryEntryKb, 1).await;
    fixture.run(&long).await;
    assert!(fixture.entries().await.is_empty());

    set_limit(&mut fixture, LimitKey::HistoryEntryKb, 4).await;
    fixture.run(&long).await;
    assert_eq!(fixture.entries().await.len(), 1);
}

#[tokio::test]
async fn the_entries_a_lower_limit_would_delete_are_counted_without_deleting() {
    let root = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(root.path()).await;
    run_numbered(&mut fixture, 103).await;
    let lower = Limits::default().with(LimitKey::HistoryEntries, 100);

    for (limits, expected) in [(Limits::default(), 0), (lower, 3)] {
        let request = fixture.id();
        let command = Command::CountHistoryOverLimits { request, limits };
        let events = fixture.harness.request(command, request).await;

        match events.last() {
            Some(Event::HistoryOverLimits { entries, .. }) => assert_eq!(*entries, expected),
            other => panic!("expected a count, got {other:?}"),
        }
    }
    assert!(fixture.page().await.next.is_some(), "nothing was deleted");
}
