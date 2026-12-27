#![allow(clippy::unwrap_used)]

use super::{FakeCore, contract::check_one_terminal};
use crate::{
    Command, ConnectionId, ConnectionState, ErrorKind, Event, FolderId, PasswordSource, RequestId,
    SettingValue, SettingsTable,
};

const REQUEST: RequestId = RequestId(9);

/// The folder names and the `(connection, folder)` pairs, in display order.
type Shape = (Vec<String>, Vec<(u64, Option<u64>)>);

fn shape(events: &[Event]) -> Shape {
    check_one_terminal(events, REQUEST).unwrap();
    let Some(Event::ConnectionsChanged {
        folders,
        connections,
    }) = events.first()
    else {
        panic!("no new lists: {events:?}");
    };
    let names = folders.iter().map(|folder| folder.name.clone()).collect();
    let placed = connections
        .iter()
        .map(|connection| (connection.id.0, connection.folder.map(|id| id.0)))
        .collect();
    (names, placed)
}

fn move_connection(id: u64, folder: Option<u64>, before: Option<u64>) -> Command {
    Command::MoveConnection {
        request: REQUEST,
        id: ConnectionId(id),
        folder: folder.map(FolderId),
        before: before.map(ConnectionId),
    }
}

fn save_folder(id: Option<u64>, name: &str) -> Command {
    Command::SaveFolder {
        request: REQUEST,
        id: id.map(FolderId),
        name: name.to_owned(),
    }
}

fn refused(events: &[Event], kind: ErrorKind) -> bool {
    matches!(events, [Event::RequestFailed { error, .. }] if error.kind == kind)
}

#[test]
fn a_folder_is_created_last_renamed_and_moved() {
    let mut core = FakeCore::with_folders();

    let (names, _) = shape(&core.handle(save_folder(None, " New ")));
    assert_eq!(names, ["Client A", "Client B", "New"]);
    let (names, _) = shape(&core.handle(save_folder(Some(3), "new")));
    assert_eq!(names, ["Client A", "Client B", "new"]);
    let events = core.handle(Command::MoveFolder {
        request: REQUEST,
        id: FolderId(3),
        before: Some(FolderId(1)),
    });
    assert_eq!(shape(&events).0, ["new", "Client A", "Client B"]);
}

#[test]
fn a_taken_or_invalid_name_and_unknown_ids_are_refused() {
    let mut core = FakeCore::with_folders();

    let commands = [
        save_folder(None, "client a"),
        save_folder(None, "  "),
        save_folder(None, &"x".repeat(61)),
        save_folder(Some(8), "other"),
        move_connection(3, Some(8), None),
        move_connection(3, None, Some(1)),
        move_connection(8, None, None),
    ];

    for command in commands {
        let events = core.handle(command);
        assert!(refused(&events, ErrorKind::Configuration), "{events:?}");
    }
}

#[test]
fn a_connection_moves_into_a_folder_and_before_a_sibling() {
    let mut core = FakeCore::with_folders();

    let (_, placed) = shape(&core.handle(move_connection(3, Some(1), Some(2))));

    assert_eq!(placed, [(1, Some(1)), (3, Some(1)), (2, Some(1))]);
}

#[test]
fn deleting_a_folder_keeps_its_connections_last_in_the_root_and_connected() {
    let mut core = FakeCore::with_folders();
    core.handle(Command::Connect {
        request: RequestId(1),
        id: ConnectionId(1),
        password: PasswordSource::Saved,
        ssh_secret: PasswordSource::Saved,
    });

    let events = core.handle(Command::DeleteFolder {
        request: REQUEST,
        id: FolderId(1),
    });

    assert_eq!(shape(&events).1, [(3, None), (1, None), (2, None)]);
    assert_eq!(core.connections[1].state, ConnectionState::Connected);
}

#[test]
fn settings_are_remembered_and_can_be_refused() {
    let save = |value: &str| Command::SaveSetting {
        request: REQUEST,
        table: SettingsTable::Appearance,
        key: "theme".to_owned(),
        value: SettingValue::Text(value.to_owned()),
    };
    let mut core = FakeCore::new();
    core.handle(save("light"));
    core.handle(save("dark"));

    assert_eq!(
        core.saved_settings(),
        [(
            SettingsTable::Appearance,
            "theme".to_owned(),
            SettingValue::Text("dark".to_owned())
        )]
    );
    let events = FakeCore::with_failing_settings().handle(save("dark"));
    assert!(refused(&events, ErrorKind::Storage));
}
