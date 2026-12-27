#![allow(clippy::unwrap_used)]

//! Limits changed while the Core runs take effect on the next action (docs/PROJECT.md
//! Part 24), over a real SQLite file. No container is needed.

mod support;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, CopyFormat, CopyOutcome, CopySelection, Endpoint,
    Event, ExecuteTarget, FileEndpoint, LimitKey, PasswordSource, PasswordUpdate, RequestId,
    ResultId, ResultStatus, TabId, TableName,
};
use support::rig::Rig;
use tempfile::TempDir;

const TAB: TabId = TabId(1);
const ROWS: u64 = 1_500;

struct Service {
    rig: Rig,
    connection: ConnectionId,
    _directory: TempDir,
}

impl Service {
    /// A connected database whose table `numbers` holds `ROWS` rows.
    async fn start() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("database.db");
        std::fs::File::create(&path).unwrap();
        let mut rig = Rig::start().await;
        let settings = ConnectionSettings {
            name: "sqlite".into(),
            endpoint: Endpoint::File(FileEndpoint {
                path,
                read_only: false,
            }),
            environment: None,
            confirm_writes: false,
            transaction_mode: Default::default(),
        };
        let connection = rig.save(settings, PasswordUpdate::Keep).await;
        rig.ask(|request| Command::Connect {
            request,
            id: connection,
            password: PasswordSource::Saved,
            ssh_secret: PasswordSource::Saved,
        })
        .await;
        rig.send(Command::OpenTab {
            tab: TAB,
            connection,
        })
        .await;
        let mut service = Self {
            rig,
            connection,
            _directory: directory,
        };
        let script = format!(
            "CREATE TABLE numbers (n INTEGER PRIMARY KEY); \
             WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c LIMIT {ROWS}) \
             INSERT INTO numbers SELECT x FROM c"
        );
        service.run(&script).await;
        // @NOTE: these tests look at whole results, not at the first portion of one.
        service.set(LimitKey::RowsPerQuery, 100_000).await;
        service
    }

    async fn set(&mut self, key: LimitKey, value: u64) {
        let events = self
            .rig
            .ask(|request| Command::SetLimits {
                request,
                changes: vec![(key, value)],
            })
            .await;
        assert!(
            matches!(events.last(), Some(Event::RequestCompleted { .. })),
            "{events:?}"
        );
    }

    async fn run(&mut self, script: &str) -> (RequestId, Vec<Event>) {
        let request = self.rig.request_id();
        let command = Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            tab: TAB,
            script: script.to_owned(),
            target: ExecuteTarget::All,
            confirmed: false,
        };
        (request, self.rig.request(command, request).await)
    }

    async fn select_all(&mut self) -> (ResultId, ResultStatus, u64) {
        let (request, events) = self.run("SELECT n FROM numbers").await;
        let outcome = events
            .iter()
            .find_map(|event| match event {
                Event::ResultFinished { outcome, .. } => Some(outcome),
                _ => None,
            })
            .unwrap();
        let result = ResultId {
            request,
            statement: 0,
        };
        (result, outcome.status, outcome.rows_received)
    }
}

#[tokio::test]
async fn the_row_cap_is_the_one_in_force_when_a_run_starts() {
    let mut service = Service::start().await;

    let (_, status, rows) = service.select_all().await;
    assert_eq!((status, rows), (ResultStatus::Completed, ROWS));

    service.set(LimitKey::MaxRows, 1_000).await;
    let (_, status, rows) = service.select_all().await;
    assert_eq!((status, rows), (ResultStatus::Truncated, 1_000));

    service.set(LimitKey::MaxRows, 2_000).await;
    let (_, status, rows) = service.select_all().await;
    assert_eq!((status, rows), (ResultStatus::Completed, ROWS));
    service.rig.close().await;
}

#[tokio::test]
async fn a_table_opens_with_the_portion_in_force() {
    let mut service = Service::start().await;

    for (value, loaded) in [(None, 200), (Some(50), 50), (Some(400), 400)] {
        if let Some(value) = value {
            service.set(LimitKey::RowsPerLoad, value).await;
        }
        let connection = service.connection;
        let browse = dbased_commands::BrowseId(loaded);
        let events = service
            .rig
            .ask(|request| Command::OpenBrowse {
                request,
                browse,
                connection,
                table: TableName {
                    schema: "main".into(),
                    name: "numbers".into(),
                },
            })
            .await;
        match events.last() {
            Some(Event::BrowseOpened { rows, .. }) => assert_eq!(rows.count, loaded),
            other => panic!("expected BrowseOpened, got {other:?}"),
        }
    }
    service.rig.close().await;
}

#[tokio::test]
async fn the_copy_limit_is_read_at_each_copy() {
    let mut service = Service::start().await;
    let (request, _) = service
        .run("SELECT printf('%.*c', 2000, 'x') FROM numbers")
        .await;
    let result = ResultId {
        request,
        statement: 0,
    };

    for (megabytes, refused) in [(1, true), (10, false)] {
        service.set(LimitKey::CopyMb, megabytes).await;
        let events = service
            .rig
            .ask(|request| Command::CopyRows {
                request,
                result,
                selection: CopySelection {
                    rows: std::iter::once(0..ROWS).collect(),
                    columns: vec![0],
                    staged: Vec::new(),
                },
                format: CopyFormat::Text,
            })
            .await;
        match events.last() {
            Some(Event::RowsCopied { outcome, .. }) => assert_eq!(
                matches!(outcome, CopyOutcome::TooLarge { limit: 1_048_576 }),
                refused
            ),
            other => panic!("expected RowsCopied, got {other:?}"),
        }
    }
    service.rig.close().await;
}
