//! Folders, order, environments and settings as the UI asks for them (docs/PROJECT.md 16, 17).

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, Environment, EnvironmentColor, ErrorKind, Event,
    FolderId, PasswordSource, PasswordUpdate, RequestId, SettingValue, SettingsTable,
};

use super::test_support::{Harness, failed_kind, settings};

const REQUEST: RequestId = RequestId(90);

fn save_folder(id: Option<u64>, name: &str) -> Command {
    Command::SaveFolder {
        request: REQUEST,
        id: id.map(FolderId),
        name: name.to_owned(),
    }
}

/// The folder names and the `(connection, folder)` pairs of the lists that answer `command`.
async fn lists(harness: &Harness, command: Command) -> (Vec<String>, Vec<(u64, Option<u64>)>) {
    let events = harness.request(command, REQUEST).await;
    let [
        Event::ConnectionsChanged {
            folders,
            connections,
        },
        Event::RequestCompleted { .. },
    ] = events.as_slice()
    else {
        panic!("expected the new lists, got {events:?}");
    };
    let names = folders.iter().map(|folder| folder.name.clone()).collect();
    let placed = connections
        .iter()
        .map(|connection| (connection.id.0, connection.folder.map(|id| id.0)))
        .collect();
    (names, placed)
}

#[tokio::test]
async fn folders_and_moves_are_answered_with_both_lists_and_survive_a_restart() {
    let mut harness = Harness::new().await;
    for (request, name) in [(1, "a"), (2, "b")] {
        harness.save(request, None, name).await;
    }

    lists(&harness, save_folder(None, "One")).await;
    lists(&harness, save_folder(None, "Two")).await;
    lists(
        &harness,
        Command::MoveFolder {
            request: REQUEST,
            id: FolderId(2),
            before: Some(FolderId(1)),
        },
    )
    .await;
    let moved = lists(
        &harness,
        Command::MoveConnection {
            request: REQUEST,
            id: ConnectionId(2),
            folder: Some(FolderId(1)),
            before: None,
        },
    )
    .await;

    assert_eq!(moved.0, ["Two", "One"]);
    assert_eq!(moved.1, [(2, Some(1)), (1, None)]);
    let path = harness.config_path.clone();
    let secrets = harness.secrets.clone();
    let connector = harness.connector.clone();
    let directory = harness._directory.take();
    harness.shut_down().await;
    let restarted = Harness::start(path, secrets, connector).await;
    let restored: Vec<(u64, Option<u64>)> = restarted
        .initial
        .iter()
        .map(|connection| (connection.id.0, connection.folder.map(|id| id.0)))
        .collect();
    assert_eq!(restored, moved.1);

    let deleted = lists(
        &restarted,
        Command::DeleteFolder {
            request: REQUEST,
            id: FolderId(1),
        },
    )
    .await;
    assert_eq!(deleted.1, [(1, None), (2, None)]);
    drop(directory);
}

#[tokio::test]
async fn a_refused_folder_change_changes_nothing() {
    let harness = Harness::new().await;
    lists(&harness, save_folder(None, "One")).await;

    for command in [save_folder(None, "one"), save_folder(Some(7), "x")] {
        let events = harness.request(command, REQUEST).await;
        assert_eq!(failed_kind(&events[0]), ErrorKind::Configuration);
    }
    std::fs::write(&harness.config_path, "not [toml").unwrap();
    let events = harness.request(save_folder(None, "Two"), REQUEST).await;

    assert_eq!(failed_kind(&events[0]), ErrorKind::Storage);
    let text = std::fs::read_to_string(&harness.config_path).unwrap();
    assert_eq!(text, "not [toml");
}

#[tokio::test]
async fn a_new_connection_can_be_saved_into_a_folder() {
    let harness = Harness::new().await;
    lists(&harness, save_folder(None, "One")).await;

    let events = harness
        .request(
            Command::SaveConnection {
                request: REQUEST,
                id: None,
                settings: settings("inside"),
                password: PasswordUpdate::Keep,
                ssh_secret: PasswordUpdate::Keep,
                folder: Some(FolderId(1)),
            },
            REQUEST,
        )
        .await;

    let Some(Event::ConnectionsChanged { connections, .. }) = events.first() else {
        panic!("{events:?}");
    };
    assert_eq!(connections[0].folder, Some(FolderId(1)));
}

async fn save_environment(harness: &Harness, id: u64, name: &str) -> Vec<Event> {
    let settings = ConnectionSettings {
        environment: Some(Environment::Custom {
            name: name.to_owned(),
            color: EnvironmentColor::Teal,
        }),
        ..settings("db")
    };
    harness
        .request(
            Command::SaveConnection {
                request: REQUEST,
                id: Some(ConnectionId(id)),
                settings,
                password: PasswordUpdate::Keep,
                ssh_secret: PasswordUpdate::Keep,
                folder: None,
            },
            REQUEST,
        )
        .await
}

#[tokio::test]
async fn an_empty_or_too_long_environment_name_is_refused() {
    let harness = Harness::new().await;
    harness.save(1, None, "db").await;

    for name in [" ", "a name much too long to fit"] {
        let events = save_environment(&harness, 1, name).await;
        assert_eq!(failed_kind(&events[0]), ErrorKind::Configuration);
    }
    save_environment(&harness, 1, " QA ").await;

    let text = std::fs::read_to_string(&harness.config_path).unwrap();
    assert!(text.contains("name = \"QA\", color = \"teal\""), "{text}");
}

#[tokio::test]
async fn a_new_connection_never_gets_the_id_of_a_deleted_one() {
    let harness = Harness::new().await;
    let first = harness.save(1, None, "a").await;
    harness
        .request(
            Command::DeleteConnection {
                request: REQUEST,
                id: first,
            },
            REQUEST,
        )
        .await;

    let second = harness.save(2, None, "b").await;

    assert_ne!(first, second);
    harness.connect(3, second, PasswordSource::None).await;
}

#[tokio::test]
async fn a_setting_is_written_and_the_old_theme_moves_at_startup() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    std::fs::write(directory.path().join("theme"), "system").unwrap();
    let harness = Harness::start(path.clone(), Default::default(), Default::default()).await;

    let events = harness
        .request(
            Command::SaveSetting {
                request: REQUEST,
                table: SettingsTable::Appearance,
                key: "editor_font_size".to_owned(),
                value: SettingValue::Integer(15),
            },
            REQUEST,
        )
        .await;

    assert!(matches!(events[0], Event::RequestCompleted { .. }));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("theme = \"system\""), "{text}");
    assert!(text.contains("editor_font_size = 15"), "{text}");
    assert!(!directory.path().join("theme").exists());
}
