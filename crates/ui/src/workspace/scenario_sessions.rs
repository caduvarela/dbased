//! The sessions the screenshot scenarios start from, also built in tests so that what a
//! screenshot must show is checked.

use dbased_commands::{
    ConnectionId, FolderId, RestoredSession, SavedConnection, SavedEditor, SavedTab, SavedTabId,
    SavedText, SessionLayout, SessionNotice, StorageProblem, TableName,
};

/// A start, and whether the Core behind it refuses to save.
pub struct ScenarioSession {
    pub restored: RestoredSession,
    pub saving_fails: bool,
}

pub fn saving_nothing() -> ScenarioSession {
    ScenarioSession {
        restored: not_saving(),
        saving_fails: true,
    }
}

pub fn empty() -> RestoredSession {
    RestoredSession {
        saving: true,
        ..RestoredSession::default()
    }
}

pub fn tabs() -> RestoredSession {
    tabs_bound_to("Local Postgres")
}

/// Restored on connections with environments and folders, the empty folder closed.
pub fn production() -> RestoredSession {
    let mut restored = tabs();
    restored.layout.closed_folders = vec![FolderId(2)];
    restored.notices = Vec::new();
    restored
}

/// No connection of this name exists, so the active tab cannot be bound.
pub fn unknown_connection() -> RestoredSession {
    tabs_bound_to("old-staging")
}

fn tabs_bound_to(name: &str) -> RestoredSession {
    let connection = SavedConnection {
        id: ConnectionId(1),
        name: name.to_string(),
    };
    let editor = |id: u64, connection| SavedEditor {
        parameters: Vec::new(),
        asks_parameters: true,
        id: SavedTabId(id),
        connection,
        number: id,
        name: None,
        file: None,
        file_stamp: None,
        anchor: 0,
        cursor: 0,
        scroll: (0.0, 0.0),
    };
    let text = |id: u64, text: &str| SavedText {
        tab: SavedTabId(id),
        text: text.into(),
    };
    RestoredSession {
        layout: SessionLayout {
            tabs: vec![
                SavedTab::Editor(editor(1, None)),
                SavedTab::Editor(editor(2, Some(connection))),
            ],
            active: Some(1),
            ..SessionLayout::default()
        },
        texts: vec![
            text(1, "select 1"),
            text(2, "-- kept from the last session\nselect * from orders;"),
        ],
        notices: vec![SessionNotice::Recovered { tab: SavedTabId(1) }],
        saving: true,
    }
}

pub fn table() -> RestoredSession {
    let connection = SavedConnection {
        id: ConnectionId(1),
        name: "Local Postgres".to_string(),
    };
    RestoredSession {
        layout: SessionLayout {
            tabs: vec![SavedTab::Browse {
                connection,
                table: TableName {
                    schema: "public".to_string(),
                    name: "users".to_string(),
                },
            }],
            active: Some(0),
            ..SessionLayout::default()
        },
        ..empty()
    }
}

fn not_saving() -> RestoredSession {
    RestoredSession {
        notices: vec![SessionNotice::NotSaving {
            problem: StorageProblem::DiskFull,
        }],
        ..empty()
    }
}
