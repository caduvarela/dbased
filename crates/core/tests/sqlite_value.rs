#![allow(clippy::unwrap_used, clippy::expect_used)]

//! `FetchValue` and `SaveValue` over a real SQLite file (docs/PROJECT.md 23.8). No container is
//! needed.

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use dbased_commands::{
    Command, ConnectionSettings, Endpoint, ErrorKind, Event, ExecuteTarget, FileEndpoint,
    PasswordSource, PasswordUpdate, ResultId, SaveSource, SaveTarget, TabId, Value,
};
use support::rig::Rig;
use tempfile::TempDir;

const TAB: TabId = TabId(1);

struct Fixture {
    rig: Rig,
    result: ResultId,
    directory: TempDir,
}

impl Fixture {
    /// A result with one row: text with a 4-byte character, a blob, NULL and a large text.
    async fn start() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("database.db");
        std::fs::File::create(&database).unwrap();
        let mut rig = Rig::start().await;
        let settings = ConnectionSettings {
            name: "sqlite".into(),
            endpoint: Endpoint::File(FileEndpoint {
                path: database,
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
        let script = "SELECT 'ab😀cd', x'000102ff', NULL, printf('%.*c', 5000, 'x')";
        let events = rig
            .ask(|request| Command::Execute {
                parameters: dbased_commands::Parameters::AsWritten,
                request,
                tab: TAB,
                script: script.to_string(),
                target: ExecuteTarget::All,
                confirmed: false,
            })
            .await;
        let result = events.iter().find_map(|event| match event {
            Event::ResultFinished { result, .. } => Some(*result),
            _ => None,
        });
        Self {
            rig,
            result: result.expect("a finished result"),
            directory,
        }
    }

    async fn fetch(&mut self, column: u32, limit: u64) -> Event {
        let result = self.result;
        let events = self
            .rig
            .ask(|request| Command::FetchValue {
                request,
                result,
                row: 0,
                column,
                limit,
            })
            .await;
        events.into_iter().last().unwrap()
    }

    async fn save(&mut self, source: SaveSource, path: PathBuf) -> Event {
        let events = self
            .rig
            .ask(|request| Command::SaveValue {
                request,
                source,
                target: SaveTarget::File(path),
            })
            .await;
        events.into_iter().last().unwrap()
    }

    fn cell(&self, column: u32) -> SaveSource {
        SaveSource::Cell {
            result: self.result,
            row: 0,
            column,
        }
    }
}

fn failed_as(event: &Event) -> ErrorKind {
    match event {
        Event::RequestFailed { error, .. } => error.kind.clone(),
        other => panic!("expected RequestFailed, got {other:?}"),
    }
}

#[tokio::test]
async fn a_value_is_cut_between_characters_and_says_its_size() {
    let mut fixture = Fixture::start().await;

    let Event::ValueLoaded { part, .. } = fixture.fetch(0, 4).await else {
        panic!("expected ValueLoaded");
    };

    assert_eq!(part.value, Value::Text("ab".to_string()));
    assert_eq!(part.total_bytes, 8);
    fixture.rig.close().await;
}

#[tokio::test]
async fn a_window_that_is_not_whole_is_cut_by_the_cell_limit() {
    let fixture = Fixture::start().await;

    for (whole, length) in [(false, 2_052), (true, 5_000)] {
        fixture
            .rig
            .send(Command::FetchRows {
                result: fixture.result,
                start: 0,
                count: 1,
                whole,
            })
            .await;
        let events = fixture
            .rig
            .until(|event| matches!(event, Event::RowsWindow { .. }))
            .await;
        let Some(Event::RowsWindow { rows, .. }) = events.last() else {
            panic!("expected RowsWindow");
        };
        assert!(matches!(&rows[0][3], Value::Text(text) if text.len() == length));
    }
    fixture.rig.close().await;
}

#[tokio::test]
async fn saving_writes_the_stored_bytes_over_a_file() {
    let mut fixture = Fixture::start().await;
    let path = fixture.directory.path().join("value.bin");
    std::fs::write(&path, "older and longer content").unwrap();

    let source = fixture.cell(1);
    let saved = fixture.save(source, path.clone()).await;

    assert!(
        matches!(saved, Event::ValueSaved { bytes: 4, .. }),
        "{saved:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), [0, 1, 2, 255]);
    let decoded = SaveSource::Bytes(Arc::from(&b"decoded"[..]));
    fixture.save(decoded, path.clone()).await;
    assert_eq!(std::fs::read(&path).unwrap(), b"decoded");
    fixture.rig.close().await;
}

#[tokio::test]
async fn what_cannot_be_read_or_written_is_refused() {
    let mut fixture = Fixture::start().await;
    let path = fixture.directory.path().join("value.bin");

    let null = fixture.cell(2);
    let refused = fixture.save(null, path.clone()).await;
    assert_eq!(failed_as(&refused), ErrorKind::InvalidSelection);
    assert!(!path.exists());
    assert_eq!(
        failed_as(&fixture.fetch(9, 10).await),
        ErrorKind::InvalidSelection
    );

    let source = fixture.cell(1);
    let absent = fixture.directory.path().join("absent").join("value.bin");
    assert_eq!(
        failed_as(&fixture.save(source, absent).await),
        ErrorKind::Storage
    );

    let result = fixture.result;
    fixture.rig.send(Command::ReleaseResult { result }).await;
    assert_eq!(
        failed_as(&fixture.fetch(0, 10).await),
        ErrorKind::UnknownResult
    );
    fixture.rig.close().await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_read_only_directory_keeps_what_it_had() {
    use std::os::unix::fs::PermissionsExt as _;

    let mut fixture = Fixture::start().await;
    let locked = fixture.directory.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).unwrap();
    let path = locked.join("value.bin");

    // @NOTE: root writes anywhere, so there is nothing to see as root.
    let writable = std::fs::write(locked.join("probe"), "").is_ok();
    if !writable {
        let source = fixture.cell(1);
        assert_eq!(
            failed_as(&fixture.save(source, path.clone()).await),
            ErrorKind::Storage
        );
        assert!(!path.exists());
    }
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
    fixture.rig.close().await;
}
