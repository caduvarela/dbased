//! Everything a connection does at once over its one tunnel, whatever serves it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use dbased_commands::{
    Command, ConnectionId, CountTarget, CsvOptions, Event, ExecutionStatus, ExportFormat,
    ExportStatus, MetadataNode, ResultStatus, TabId,
};

use super::certificates::{Database, Server};
use super::rig::Rig;
use super::ssh::completed;
use super::ssh_database::{Admin, execute, open_tab, run};

const PAUSED: TabId = TabId(1);
const CANCELLED: TabId = TabId(2);

/// Statements for each server: many rows, a long sleep with the word that finds it.
fn statements(kind: Database) -> (&'static str, &'static str, &'static str) {
    match kind {
        Database::Postgres => (
            "SELECT * FROM generate_series(1, 200000)",
            "SELECT pg_sleep(600)",
            "pg_sleep",
        ),
        Database::MySql => (
            "SELECT a.ORDINAL_POSITION FROM information_schema.columns a, \
             information_schema.columns b LIMIT 200000",
            "SELECT SLEEP(600)",
            "SLEEP(600)",
        ),
    }
}

/// Metadata, a paused result, an export, a count and a cancel, then a disconnect.
pub async fn everything(rig: &mut Rig, id: ConnectionId, database: &Server) {
    let kind = database.database;
    if kind == Database::MySql {
        let mut admin = Admin::open(database).await;
        // @NOTE: the system's own databases are not listed.
        admin.run("CREATE DATABASE IF NOT EXISTS shop").await;
    }
    let (many, sleep, marker) = statements(kind);

    let children = rig
        .ask(|request| Command::LoadChildren {
            request,
            connection: id,
            node: MetadataNode::Connection,
        })
        .await;
    assert!(
        matches!(children.last(), Some(Event::ChildrenLoaded { items, .. }) if !items.is_empty()),
        "{kind:?}: {children:?}"
    );

    open_tab(rig, PAUSED, id).await;
    open_tab(rig, CANCELLED, id).await;
    rig.send(Command::SetPortionRows {
        tab: PAUSED,
        rows: Some(100),
    })
    .await;
    let paused = run(rig, PAUSED, many).await;
    assert!(
        paused.iter().any(
            |event| matches!(event, Event::ResultFinished { outcome, .. }
                if outcome.status == ResultStatus::Paused)
        ),
        "{kind:?}: {paused:?}"
    );

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("rows.csv");
    let exported = rig
        .ask(|request| Command::Export {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            connection: id,
            tab: None,
            sql: many.into(),
            path: path.clone(),
            format: ExportFormat::Csv(CsvOptions::default()),
            confirmed: true,
        })
        .await;
    assert!(
        matches!(exported.last(), Some(Event::ExportFinished { status, rows_written, .. })
                if *status == ExportStatus::Completed && *rows_written == 200_000),
        "{kind:?}: {:?}",
        exported.last()
    );

    let counted = rig
        .ask(|request| Command::CountRows {
            request,
            target: CountTarget::Statement {
                parameters: dbased_commands::Parameters::AsWritten,
                connection: id,
                tab: None,
                sql: many.into(),
            },
        })
        .await;
    assert!(
        matches!(counted.last(), Some(Event::RowsCounted { .. })),
        "{kind:?}: {counted:?}"
    );

    let request = rig.request_id();
    rig.send(execute(request, CANCELLED, sleep)).await;
    Admin::open(database).await.wait_for_running(marker).await;
    rig.send(Command::Cancel {
        tab: CANCELLED,
        request,
    })
    .await;
    let cancelled = rig.until_terminal(request).await;
    assert!(
        matches!(
            cancelled.last(),
            Some(Event::ExecutionFinished {
                status: ExecutionStatus::Cancelled { .. },
                ..
            })
        ),
        "{kind:?}: {cancelled:?}"
    );
    let disconnected = rig.ask(|request| Command::Disconnect { request, id }).await;
    assert!(completed(&disconnected), "{kind:?}: {disconnected:?}");
}
