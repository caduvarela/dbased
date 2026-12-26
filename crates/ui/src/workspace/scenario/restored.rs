//! The sessions the screenshot scenarios start from.

use dbased_commands::{
    ConnectionId, RestoredSession, SavedConnection, SavedEditor, SavedTab, SavedTabId, SavedText,
    SessionLayout, SessionNotice, StorageProblem,
};

use super::users_table;

pub(super) fn empty() -> RestoredSession {
    RestoredSession {
        saving: true,
        ..RestoredSession::default()
    }
}

pub(super) fn tabs() -> RestoredSession {
    // @NOTE: no connection of this name exists, so the second tab shows as unknown.
    let gone = SavedConnection {
        id: ConnectionId(1),
        name: "old-staging".to_string(),
    };
    let editor = |id: u64, connection| SavedEditor {
        id: SavedTabId(id),
        connection,
        number: id,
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
                SavedTab::Editor(editor(2, Some(gone))),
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

pub(super) fn table() -> RestoredSession {
    let connection = SavedConnection {
        id: ConnectionId(1),
        name: "Local Postgres".to_string(),
    };
    RestoredSession {
        layout: SessionLayout {
            tabs: vec![SavedTab::Browse {
                connection,
                table: users_table(),
            }],
            active: Some(0),
            ..SessionLayout::default()
        },
        ..empty()
    }
}

pub(super) fn not_saving() -> RestoredSession {
    RestoredSession {
        notices: vec![SessionNotice::NotSaving {
            problem: StorageProblem::PermissionDenied,
        }],
        ..empty()
    }
}
