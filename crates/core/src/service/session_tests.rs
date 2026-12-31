//! The session task behind the dispatcher (docs/PROJECT.md 18).

use std::path::Path;
use std::sync::Arc;

use dbased_commands::{
    Command, ErrorKind, Event, RequestId, SavedEditor, SavedTab, SavedTabId, SavedText,
    SessionLayout, StorageProblem, UiLink, bridge,
};
use tokio::task::JoinHandle;

use super::test_support::{ScriptedConnector, failed_kind};
use super::{ConnectionStore, Core, CoreDependencies, InMemorySecretStore};
use crate::session::{self, SessionStore};

fn start(config: &Path, session_store: Option<SessionStore>) -> (UiLink, JoinHandle<()>) {
    let (ui, link) = bridge(64, 64);
    let core = Core::new(CoreDependencies {
        connection_store: ConnectionStore::new(config.join("config.toml")),
        secret_store: Arc::new(InMemorySecretStore::default()),
        connector: Arc::new(ScriptedConnector::default()),
        session_store,
        history_directory: None,
        opened_directory: None,
        limits: Default::default(),
    });
    (ui, tokio::spawn(core.run(link)))
}

fn save(request: u64, text: &str) -> Command {
    let editor = SavedEditor {
        parameters: Vec::new(),
        asks_parameters: true,
        id: SavedTabId(1),
        connection: None,
        number: 1,
        name: None,
        file: None,
        file_stamp: None,
        anchor: 0,
        cursor: 0,
        scroll: (0.0, 0.0),
    };
    Command::SaveSession {
        request: RequestId(request),
        layout: Box::new(SessionLayout {
            tabs: vec![SavedTab::Editor(editor)],
            ..SessionLayout::default()
        }),
        texts: vec![SavedText {
            tab: SavedTabId(1),
            text: text.into(),
        }],
    }
}

#[tokio::test]
async fn saves_sent_right_before_quitting_are_written_in_order() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("session");
    let (store, _) = session::open(&root, true);
    let (ui, core) = start(directory.path(), Some(store));

    for (request, text) in [(1, "select 1"), (2, "select 2")] {
        ui.commands.send(save(request, text)).await.unwrap();
    }
    drop(ui.commands);
    core.await.unwrap();

    let (_store, restored) = session::open(&root, true);
    assert_eq!(restored.texts.len(), 1);
    assert_eq!(&*restored.texts[0].text, "select 2");
}

#[tokio::test]
async fn a_core_without_a_session_store_refuses_to_save() {
    let directory = tempfile::tempdir().unwrap();
    let (ui, core) = start(directory.path(), None);
    let listed = ui.events.recv().await.unwrap();
    assert!(matches!(listed, Event::ConnectionsChanged { .. }));

    ui.commands.send(save(1, "select 1")).await.unwrap();
    let answer = ui.events.recv().await.unwrap();

    assert_eq!(
        failed_kind(&answer),
        ErrorKind::SessionStorage(StorageProblem::NoDirectory)
    );
    drop(ui.commands);
    core.await.unwrap();
}
