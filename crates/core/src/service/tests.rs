use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, ConnectionState, Endpoint, Environment, ErrorKind,
    Event, ExecuteTarget, ExecutionStatus, MetadataItem, MetadataItemKind, MetadataNode,
    PasswordSource, PasswordUpdate, RequestId, TabId, TlsMode, bridge,
};
use secrecy::{ExposeSecret, SecretString};

use super::test_support::{Harness, ScriptedConnector, failed_kind, settings, terminal_request};
use super::{
    ConnectionStore, Core, CoreDependencies, InMemorySecretStore, SecretStore, error_info,
};
use crate::{CoreError, DatabaseErrorInfo};

#[tokio::test]
async fn connections_round_trip_through_the_config_file() {
    let harness = Harness::new().await;
    assert!(harness.initial.is_empty());

    let first = harness.save(1, None, "first").await;
    let second = harness.save(2, None, "second").await;
    assert_eq!((first, second), (ConnectionId(1), ConnectionId(2)));
    harness.save(3, Some(first), "renamed").await;

    let path = harness.config_path.clone();
    let secrets = harness.secrets.clone();
    let connector = harness.connector.clone();
    // @NOTE: the first core must be gone before a second one reads the same file.
    let mut keep_alive = harness;
    let tempdir = keep_alive._directory.take();
    keep_alive.shut_down().await;

    let restarted = Harness::start(path, secrets, connector).await;
    let names: Vec<_> = restarted
        .initial
        .iter()
        .map(|summary| (summary.id, summary.settings.name.as_str()))
        .collect();
    assert_eq!(names, vec![(first, "renamed"), (second, "second")]);
    assert!(
        restarted
            .initial
            .iter()
            .all(|summary| summary.state == ConnectionState::Disconnected)
    );

    let events = restarted
        .request(
            Command::DeleteConnection {
                request: RequestId(10),
                id: first,
            },
            RequestId(10),
        )
        .await;
    assert!(matches!(
        &events[0],
        Event::ConnectionsChanged { connections, .. } if connections.len() == 1
    ));
    assert_eq!(
        events[1],
        Event::RequestCompleted {
            request: RequestId(10)
        }
    );
    let stored = ConnectionStore::new(restarted.config_path.clone())
        .load()
        .unwrap()
        .connections;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].id, second);
    drop(tempdir);
}

#[tokio::test]
async fn save_validates_and_rejects_unknown_ids() {
    let harness = Harness::new().await;
    let unknown = harness
        .request(
            Command::SaveConnection {
                request: RequestId(1),
                id: Some(ConnectionId(99)),
                settings: settings("x"),
                password: PasswordUpdate::Keep,
                ssh_secret: PasswordUpdate::Keep,
                folder: None,
            },
            RequestId(1),
        )
        .await;
    assert_eq!(failed_kind(&unknown[0]), ErrorKind::UnknownConnection);

    let mut nameless = settings("");
    nameless.name = "  ".to_owned();
    let invalid = harness
        .request(
            Command::SaveConnection {
                request: RequestId(2),
                id: None,
                settings: nameless,
                password: PasswordUpdate::Keep,
                ssh_secret: PasswordUpdate::Keep,
                folder: None,
            },
            RequestId(2),
        )
        .await;
    assert_eq!(failed_kind(&invalid[0]), ErrorKind::Configuration);
}

#[tokio::test]
async fn saved_passwords_drive_the_password_required_path() {
    let connector = ScriptedConnector {
        required_password: Some("hunter2"),
        ..ScriptedConnector::default()
    };
    let harness = Harness::with_connector(connector).await;
    let id = harness.save(1, None, "db").await;

    let missing = harness.connect(2, id, PasswordSource::Saved).await;
    assert_eq!(failed_kind(&missing), ErrorKind::PasswordRequired);
    assert_eq!(harness.connector.connects.load(Ordering::SeqCst), 0);

    let events = harness
        .request(
            Command::SaveConnection {
                request: RequestId(3),
                id: Some(id),
                settings: settings("db"),
                password: PasswordUpdate::Save(SecretString::from("hunter2")),
                ssh_secret: PasswordUpdate::Keep,
                folder: None,
            },
            RequestId(3),
        )
        .await;
    assert!(matches!(
        &events[0],
        Event::ConnectionsChanged { connections, .. } if connections[0].password_saved
    ));
    assert_eq!(
        harness.secrets.get(id).unwrap().unwrap().expose_secret(),
        "hunter2"
    );

    let connected = harness.connect(4, id, PasswordSource::Saved).await;
    assert_eq!(
        connected,
        Event::RequestCompleted {
            request: RequestId(4)
        }
    );

    harness
        .request(
            Command::Disconnect {
                request: RequestId(5),
                id,
            },
            RequestId(5),
        )
        .await;
    let wrong = harness
        .connect(6, id, PasswordSource::Typed(SecretString::from("nope")))
        .await;
    assert_eq!(failed_kind(&wrong), ErrorKind::Authentication);

    let forgotten = harness
        .request(
            Command::SaveConnection {
                request: RequestId(7),
                id: Some(id),
                settings: settings("db"),
                password: PasswordUpdate::Forget,
                ssh_secret: PasswordUpdate::Keep,
                folder: None,
            },
            RequestId(7),
        )
        .await;
    assert!(matches!(
        &forgotten[0],
        Event::ConnectionsChanged { connections, .. } if !connections[0].password_saved
    ));
    assert!(harness.secrets.get(id).unwrap().is_none());
}

#[tokio::test]
async fn connect_and_disconnect_report_state_and_close_the_driver() {
    let harness = Harness::new().await;
    let id = harness.save(1, None, "db").await;

    let events = harness
        .request(
            Command::Connect {
                request: RequestId(2),
                id,
                password: PasswordSource::None,
                ssh_secret: PasswordSource::Saved,
            },
            RequestId(2),
        )
        .await;
    assert_eq!(
        events,
        vec![
            Event::ConnectionStateChanged {
                id,
                state: ConnectionState::Connecting
            },
            Event::ConnectionStateChanged {
                id,
                state: ConnectionState::Connected
            },
            Event::RequestCompleted {
                request: RequestId(2)
            },
        ]
    );
    assert_eq!(harness.connector.closes.load(Ordering::SeqCst), 0);

    let events = harness
        .request(
            Command::Disconnect {
                request: RequestId(3),
                id,
            },
            RequestId(3),
        )
        .await;
    assert_eq!(
        events,
        vec![
            Event::ConnectionStateChanged {
                id,
                state: ConnectionState::Disconnected
            },
            Event::RequestCompleted {
                request: RequestId(3)
            },
        ]
    );
    assert_eq!(harness.connector.closes.load(Ordering::SeqCst), 1);

    // Disconnecting an already disconnected connection still ends the request.
    let again = harness
        .request(
            Command::Disconnect {
                request: RequestId(4),
                id,
            },
            RequestId(4),
        )
        .await;
    assert_eq!(
        again,
        vec![Event::RequestCompleted {
            request: RequestId(4)
        }]
    );
}

#[tokio::test]
async fn test_connection_uses_a_throwaway_driver_and_closes_it() {
    let harness = Harness::new().await;
    let events = harness
        .request(
            Command::TestConnection {
                request: RequestId(1),
                id: None,
                settings: settings("unsaved"),
                password: PasswordSource::None,
                ssh_secret: PasswordSource::Saved,
            },
            RequestId(1),
        )
        .await;
    assert_eq!(
        events,
        vec![Event::RequestCompleted {
            request: RequestId(1)
        }]
    );
    assert_eq!(harness.connector.connects.load(Ordering::SeqCst), 1);
    assert_eq!(harness.connector.closes.load(Ordering::SeqCst), 1);

    let events = harness
        .request(
            Command::TestConnection {
                request: RequestId(2),
                id: None,
                settings: settings("unsaved"),
                password: PasswordSource::Saved,
                ssh_secret: PasswordSource::Saved,
            },
            RequestId(2),
        )
        .await;
    assert_eq!(failed_kind(&events[0]), ErrorKind::PasswordRequired);
}

#[tokio::test]
async fn metadata_requests_walk_the_tree() {
    let harness = Harness::new().await;
    let id = harness.save(1, None, "db").await;

    let before = harness
        .request(
            Command::LoadChildren {
                request: RequestId(2),
                connection: id,
                node: MetadataNode::Connection,
            },
            RequestId(2),
        )
        .await;
    assert_eq!(failed_kind(&before[0]), ErrorKind::Connection);

    harness.connect(3, id, PasswordSource::None).await;
    let schema_items: Vec<MetadataItem> = ["public", "sales"]
        .into_iter()
        .map(|name| MetadataItem {
            kind: MetadataItemKind::Schema,
            name: name.to_owned(),
        })
        .collect();

    let schemas = harness
        .request(
            Command::LoadChildren {
                request: RequestId(4),
                connection: id,
                node: MetadataNode::Connection,
            },
            RequestId(4),
        )
        .await;
    assert_eq!(
        schemas[0],
        Event::ChildrenLoaded {
            request: RequestId(4),
            connection: id,
            node: MetadataNode::Connection,
            items: schema_items,
            limits: Vec::new()
        }
    );

    let node = MetadataNode::Schema {
        schema: "sales".into(),
    };
    let tables = harness
        .request(
            Command::LoadChildren {
                request: RequestId(5),
                connection: id,
                node: node.clone(),
            },
            RequestId(5),
        )
        .await;
    let expected = vec![
        MetadataItem {
            kind: MetadataItemKind::Table,
            name: "orders".into(),
        },
        MetadataItem {
            kind: MetadataItemKind::View,
            name: "recent_orders".into(),
        },
    ];
    assert!(matches!(
        &tables[0],
        Event::ChildrenLoaded { items, node: reply, .. } if *items == expected && *reply == node
    ));

    let columns = harness
        .request(
            Command::LoadChildren {
                request: RequestId(6),
                connection: id,
                node: MetadataNode::Table {
                    schema: "sales".into(),
                    name: "orders".into(),
                },
            },
            RequestId(6),
        )
        .await;
    assert!(matches!(
        &columns[0],
        Event::ChildrenLoaded { items, .. } if items == &vec![MetadataItem {
            kind: MetadataItemKind::Column { type_name: "bigint".into(), nullable: false },
            name: "id".into(),
        }]
    ));

    let failed = harness
        .request(
            Command::LoadChildren {
                request: RequestId(7),
                connection: id,
                node: MetadataNode::Schema {
                    schema: "broken".into(),
                },
            },
            RequestId(7),
        )
        .await;
    match &failed[0] {
        Event::RequestFailed { error, .. } => {
            assert_eq!(error.kind, ErrorKind::Database);
            assert_eq!(error.database.as_ref().unwrap().sqlstate, "42501");
        }
        other => panic!("expected RequestFailed, got {other:?}"),
    }
}

#[tokio::test]
async fn routine_nodes_split_functions_from_procedures() {
    let harness = Harness::new().await;
    let id = harness.save(1, None, "db").await;
    harness.connect(2, id, PasswordSource::None).await;
    let function = |arguments: &str| MetadataItem {
        kind: MetadataItemKind::Function {
            arguments: arguments.into(),
            return_type: "numeric".into(),
        },
        name: "total".into(),
    };
    let procedure = MetadataItem {
        kind: MetadataItemKind::Procedure {
            arguments: "before date".into(),
        },
        name: "archive".into(),
    };
    let cases = [
        (
            3,
            MetadataNode::Functions {
                schema: "sales".into(),
            },
            vec![
                function("order_id bigint"),
                function("order_id bigint, currency text"),
            ],
        ),
        (
            4,
            MetadataNode::Procedures {
                schema: "sales".into(),
            },
            vec![procedure],
        ),
    ];

    for (request, node, expected) in cases {
        let events = harness
            .request(
                Command::LoadChildren {
                    request: RequestId(request),
                    connection: id,
                    node: node.clone(),
                },
                RequestId(request),
            )
            .await;
        assert_eq!(
            events[0],
            Event::ChildrenLoaded {
                request: RequestId(request),
                connection: id,
                node,
                items: expected,
                limits: Vec::new()
            }
        );
    }
}

#[tokio::test]
async fn execute_on_an_unknown_tab_ends_the_request() {
    let harness = Harness::new().await;
    let events = harness
        .request(
            Command::Execute {
                parameters: dbased_commands::Parameters::AsWritten,
                request: RequestId(1),
                tab: TabId(1),
                script: "select 1".into(),
                target: ExecuteTarget::All,
                confirmed: false,
            },
            RequestId(1),
        )
        .await;
    assert_eq!(failed_kind(&events[0]), ErrorKind::UnknownTab);
}

#[tokio::test]
async fn every_request_ends_with_exactly_one_terminal_event() {
    let harness = Harness::new().await;
    let id = harness.save(1, None, "db").await;
    let commands = vec![
        Command::Connect {
            request: RequestId(2),
            id,
            password: PasswordSource::None,
            ssh_secret: PasswordSource::Saved,
        },
        Command::Connect {
            request: RequestId(3),
            id: ConnectionId(77),
            password: PasswordSource::None,
            ssh_secret: PasswordSource::Saved,
        },
        Command::LoadChildren {
            request: RequestId(4),
            connection: id,
            node: MetadataNode::Connection,
        },
        Command::TestConnection {
            request: RequestId(5),
            id: Some(id),
            settings: settings("db"),
            password: PasswordSource::Saved,
            ssh_secret: PasswordSource::Saved,
        },
        Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request: RequestId(6),
            tab: TabId(1),
            script: "select 1".into(),
            target: ExecuteTarget::All,
            confirmed: false,
        },
        Command::Disconnect {
            request: RequestId(7),
            id,
        },
        Command::DeleteConnection {
            request: RequestId(8),
            id: ConnectionId(77),
        },
        Command::DeleteConnection {
            request: RequestId(9),
            id,
        },
    ];
    let expected = commands.len() as u64;
    for command in commands {
        harness.send(command).await;
    }
    let remaining = harness.shut_down().await;

    let mut terminals: HashMap<RequestId, usize> = HashMap::new();
    for event in &remaining {
        if let Some(request) = terminal_request(event) {
            *terminals.entry(request).or_default() += 1;
        }
    }
    for request in 2..2 + expected {
        assert_eq!(
            terminals.get(&RequestId(request)),
            Some(&1),
            "request {request} needs exactly one terminal event, got {remaining:?}"
        );
    }
}

#[tokio::test]
async fn closing_the_command_channel_closes_every_driver() {
    let harness = Harness::new().await;
    let first = harness.save(1, None, "one").await;
    let second = harness.save(2, None, "two").await;
    harness.connect(3, first, PasswordSource::None).await;
    harness.connect(4, second, PasswordSource::None).await;
    let connector = harness.connector.clone();
    assert_eq!(connector.closes.load(Ordering::SeqCst), 0);

    harness.shut_down().await;
    assert_eq!(connector.closes.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_connect_still_running_at_shutdown_is_closed_not_leaked() {
    let harness = Harness::new().await;
    let id = harness.save(1, None, "db").await;
    harness
        .send(Command::Connect {
            request: RequestId(2),
            id,
            password: PasswordSource::None,
            ssh_secret: PasswordSource::Saved,
        })
        .await;
    let connector = harness.connector.clone();
    harness.shut_down().await;
    let connects = connector.connects.load(Ordering::SeqCst);
    assert_eq!(connector.closes.load(Ordering::SeqCst), connects);
}

#[tokio::test]
async fn an_unreadable_config_is_reported_and_never_overwritten() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    std::fs::write(&path, "this is = not [valid toml").unwrap();

    let (ui, link) = bridge(256, 1024);
    let core = Core::new(CoreDependencies {
        connection_store: ConnectionStore::new(path.clone()),
        secret_store: Arc::new(InMemorySecretStore::default()),
        connector: Arc::new(ScriptedConnector::default()),
        session_store: None,
        history_directory: None,
        opened_directory: None,
        limits: Default::default(),
    });
    let core = tokio::spawn(core.run(link));
    let first = ui.events.recv().await.unwrap();
    assert!(matches!(first, Event::Error { error } if error.kind == ErrorKind::Storage));
    let second = ui.events.recv().await.unwrap();
    assert!(
        matches!(second, Event::ConnectionsChanged { connections, .. } if connections.is_empty())
    );

    ui.commands
        .send(Command::SaveConnection {
            request: RequestId(1),
            id: None,
            settings: settings("x"),
            password: PasswordUpdate::Keep,
            ssh_secret: PasswordUpdate::Keep,
            folder: None,
        })
        .await
        .unwrap();
    let reply = ui.events.recv().await.unwrap();
    assert_eq!(failed_kind(&reply), ErrorKind::Storage);
    drop(ui.commands);
    core.await.unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "this is = not [valid toml"
    );
}

#[test]
fn the_store_keeps_other_tables_and_leaves_no_temp_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nested").join("config.toml");
    let store = ConnectionStore::new(path.clone());
    assert!(store.load().unwrap().connections.is_empty());

    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "[editor]\nfont_size = 14\n").unwrap();
    let change = super::ConnectionChange {
        id: None,
        settings: settings("kept"),
        password_saved: true,
        ssh_secret_saved: false,
        folder: None,
        highest_known_id: 2,
    };
    let (id, snapshot) = store.save_connection(&change, |_| Ok(())).unwrap();

    assert_eq!(id, ConnectionId(3));
    assert_eq!(store.load().unwrap(), snapshot);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("font_size = 14"), "{text}");
    assert!(!text.contains("password ="), "{text}");
    let mut leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    leftovers.sort();
    assert_eq!(leftovers, ["config.lock", "config.toml"]);
}

#[test]
fn every_core_error_maps_to_its_error_kind() {
    use crate::CloseReason;
    let cases: Vec<(CoreError, ErrorKind)> = vec![
        (CoreError::Connection("x".into()), ErrorKind::Connection),
        (
            CoreError::Authentication("x".into()),
            ErrorKind::Authentication,
        ),
        (CoreError::Tls("x".into()), ErrorKind::Tls),
        (CoreError::TlsUnsupported, ErrorKind::TlsUnsupported),
        (CoreError::Timeout("x"), ErrorKind::Timeout),
        (
            CoreError::ConnectTimeout(15),
            ErrorKind::ConnectTimeout { seconds: 15 },
        ),
        (
            CoreError::Configuration("x".into()),
            ErrorKind::Configuration,
        ),
        (
            CoreError::Database(DatabaseErrorInfo {
                sqlstate: "42P01".into(),
                message: "no such table".into(),
                detail: Some("detail".into()),
                hint: Some("hint".into()),
                position: Some(8),
            }),
            ErrorKind::Database,
        ),
        (CoreError::Protocol("x".into()), ErrorKind::Protocol),
        (
            CoreError::SessionClosed(CloseReason::ConnectionError),
            ErrorKind::SessionClosed,
        ),
        (CoreError::CancelFailed("x".into()), ErrorKind::CancelFailed),
        (CoreError::NotImplemented("x"), ErrorKind::NotImplemented),
        (CoreError::Unsupported("x"), ErrorKind::Unsupported),
        (CoreError::PasswordRequired, ErrorKind::PasswordRequired),
        (CoreError::UnknownConnection, ErrorKind::UnknownConnection),
        (CoreError::UnknownTab, ErrorKind::UnknownTab),
        (CoreError::TabBusy, ErrorKind::TabBusy),
        (CoreError::EmptyScript, ErrorKind::EmptyScript),
        (CoreError::WriteNotConfirmed, ErrorKind::WriteNotConfirmed),
        (CoreError::UnknownBrowse, ErrorKind::UnknownBrowse),
        (CoreError::BrowseBusy, ErrorKind::BrowseBusy),
        (CoreError::InvalidChange("x"), ErrorKind::InvalidChange),
        (CoreError::Storage("x".into()), ErrorKind::Storage),
        (CoreError::SecretStore("x".into()), ErrorKind::SecretStore),
        (CoreError::Internal("x".into()), ErrorKind::Internal),
    ];
    for (error, kind) in cases {
        let info = error_info(&error);
        assert_eq!(info.kind, kind, "{error:?}");
        assert_eq!(info.message, error.to_string());
        assert_eq!(info.database.is_some(), kind == ErrorKind::Database);
    }

    let info = error_info(&CoreError::Database(DatabaseErrorInfo {
        sqlstate: "42P01".into(),
        message: "no such table".into(),
        detail: Some("detail".into()),
        hint: Some("hint".into()),
        position: Some(8),
    }));
    let database = info.database.unwrap();
    assert_eq!(database.sqlstate, "42P01");
    assert_eq!(database.position, Some(8));
    assert_eq!(database.hint.as_deref(), Some("hint"));
}

#[tokio::test]
async fn a_connect_finishing_during_shutdown_still_ends_its_request() {
    let connector = ScriptedConnector {
        connect_delay: Duration::from_millis(200),
        ..ScriptedConnector::default()
    };
    let harness = Harness::with_connector(connector).await;
    let id = harness.save(1, None, "db").await;
    harness
        .send(Command::Connect {
            request: RequestId(2),
            id,
            password: PasswordSource::None,
            ssh_secret: PasswordSource::Saved,
        })
        .await;
    let remaining = harness.shut_down().await;
    let terminals: Vec<_> = remaining
        .iter()
        .filter(|event| terminal_request(event) == Some(RequestId(2)))
        .collect();
    assert_eq!(terminals.len(), 1, "{remaining:?}");
    assert_eq!(failed_kind(terminals[0]), ErrorKind::Connection);
}

/// Reads events until every request in `requests` has its terminal event.
async fn terminals_of(harness: &Harness, requests: &[u64]) -> HashMap<RequestId, Event> {
    let mut found = HashMap::new();
    while found.len() < requests.len() {
        let event = harness.next_event().await;
        if let Some(request) = terminal_request(&event)
            && requests.contains(&request.0)
        {
            assert!(found.insert(request, event).is_none(), "two terminals");
        }
    }
    found
}

#[tokio::test]
async fn a_second_connect_joins_the_running_attempt_and_shares_its_result() {
    let connector = ScriptedConnector {
        connect_delay: Duration::from_millis(200),
        ..ScriptedConnector::default()
    };
    let harness = Harness::with_connector(connector).await;
    let id = harness.save(1, None, "db").await;
    for request in [2, 3] {
        harness
            .send(Command::Connect {
                request: RequestId(request),
                id,
                password: PasswordSource::None,
                ssh_secret: PasswordSource::Saved,
            })
            .await;
    }
    let terminals = terminals_of(&harness, &[2, 3]).await;
    assert!(
        terminals
            .values()
            .all(|event| matches!(event, Event::RequestCompleted { .. }))
    );
    assert_eq!(harness.connector.connects.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_second_connect_joining_a_failing_attempt_gets_the_same_error() {
    let connector = ScriptedConnector {
        connect_delay: Duration::from_millis(200),
        required_password: Some("another"),
        ..ScriptedConnector::default()
    };
    let harness = Harness::with_connector(connector).await;
    let id = harness.save(1, None, "db").await;
    for request in [2, 3] {
        harness
            .send(Command::Connect {
                request: RequestId(request),
                id,
                password: PasswordSource::None,
                ssh_secret: PasswordSource::Saved,
            })
            .await;
    }
    let terminals = terminals_of(&harness, &[2, 3]).await;
    for event in terminals.values() {
        assert_eq!(failed_kind(event), ErrorKind::Authentication);
    }
}

#[tokio::test]
async fn a_connect_task_that_panics_fails_the_connect_like_a_connect_error() {
    let connector = ScriptedConnector {
        panic_on_connect: true,
        ..ScriptedConnector::default()
    };
    let harness = Harness::with_connector(connector).await;
    let id = harness.save(1, None, "db").await;
    let events = harness
        .request(
            Command::Connect {
                request: RequestId(2),
                id,
                password: PasswordSource::None,
                ssh_secret: PasswordSource::Saved,
            },
            RequestId(2),
        )
        .await;
    assert_eq!(failed_kind(events.last().unwrap()), ErrorKind::Internal);
    assert!(events.iter().any(|event| matches!(
        event,
        Event::ConnectionStateChanged {
            state: ConnectionState::Disconnected,
            ..
        }
    )));
    // The state is resolved, so another attempt is accepted (and fails the same way).
    let events = harness
        .request(
            Command::Connect {
                request: RequestId(3),
                id,
                password: PasswordSource::None,
                ssh_secret: PasswordSource::Saved,
            },
            RequestId(3),
        )
        .await;
    assert_eq!(failed_kind(events.last().unwrap()), ErrorKind::Internal);
}

#[tokio::test]
async fn a_close_task_that_panics_still_completes_the_disconnect() {
    let connector = ScriptedConnector {
        panic_on_close: true,
        ..ScriptedConnector::default()
    };
    let harness = Harness::with_connector(connector).await;
    let id = harness.save(1, None, "db").await;
    harness.connect(2, id, PasswordSource::None).await;
    let events = harness
        .request(
            Command::Disconnect {
                request: RequestId(3),
                id,
            },
            RequestId(3),
        )
        .await;
    assert!(matches!(
        events.last(),
        Some(Event::RequestCompleted { .. })
    ));
}

async fn save_with_tls(harness: &Harness, request: u64, id: ConnectionId, tls: TlsMode) {
    let mut changed = settings("db");
    if let Endpoint::Server(server) = &mut changed.endpoint {
        server.tls = tls;
    }
    harness
        .send(Command::SaveConnection {
            request: RequestId(request),
            id: Some(id),
            settings: changed,
            password: PasswordUpdate::Keep,
            ssh_secret: PasswordUpdate::Keep,
            folder: None,
        })
        .await;
}

#[tokio::test]
async fn changing_the_tls_mode_closes_the_open_connection() {
    let harness = Harness::new().await;
    let id = harness.save(1, None, "db").await;
    harness.connect(2, id, PasswordSource::None).await;

    save_with_tls(&harness, 3, id, TlsMode::Require).await;
    let events = harness.until_terminal(RequestId(3)).await;

    assert!(
        events.contains(&Event::ConnectionStateChanged {
            id,
            state: ConnectionState::Disconnected,
        }),
        "{events:?}"
    );
}

#[tokio::test]
async fn a_tls_only_save_keeps_the_environment_and_closes_the_driver() {
    let harness = Harness::new().await;
    let mut marked = settings("db");
    marked.environment = Some(Environment::Production);
    marked.confirm_writes = true;
    let id = ConnectionId(1);
    let save = |request: u64, id: Option<ConnectionId>, settings: ConnectionSettings| {
        Command::SaveConnection {
            request: RequestId(request),
            id,
            settings,
            password: PasswordUpdate::Keep,
            ssh_secret: PasswordUpdate::Keep,
            folder: None,
        }
    };
    harness
        .request(save(1, None, marked.clone()), RequestId(1))
        .await;
    harness.connect(2, id, PasswordSource::None).await;
    let mut encrypted = marked;
    if let Endpoint::Server(server) = &mut encrypted.endpoint {
        server.tls = TlsMode::Require;
    }

    let events = harness
        .request(save(3, Some(id), encrypted.clone()), RequestId(3))
        .await;

    assert_eq!(harness.connector.closes.load(Ordering::SeqCst), 1);
    let listed = events.iter().find_map(|event| match event {
        Event::ConnectionsChanged { connections, .. } => connections.first(),
        _ => None,
    });
    assert_eq!(listed.map(|summary| &summary.settings), Some(&encrypted));
}

#[tokio::test]
async fn a_tls_change_while_connecting_refuses_the_attempt() {
    let connector = ScriptedConnector {
        connect_delay: Duration::from_millis(500),
        ..ScriptedConnector::default()
    };
    let harness = Harness::with_connector(connector).await;
    let id = harness.save(1, None, "db").await;
    harness
        .send(Command::Connect {
            request: RequestId(2),
            id,
            password: PasswordSource::None,
            ssh_secret: PasswordSource::Saved,
        })
        .await;

    save_with_tls(&harness, 3, id, TlsMode::Require).await;
    let events = harness.until_terminal(RequestId(2)).await;

    assert_eq!(
        events.last().map(failed_kind),
        Some(ErrorKind::Connection),
        "{events:?}"
    );
    assert_eq!(harness.connector.closes.load(Ordering::SeqCst), 1);
}

/// Far longer than the harness waits for an event, so only abandoning it ends it.
const NEVER: Duration = Duration::from_secs(3_600);

#[tokio::test]
async fn disconnect_abandons_a_pending_connect() {
    let connector = ScriptedConnector {
        connect_delay: NEVER,
        ..ScriptedConnector::default()
    };
    let harness = Harness::with_connector(connector).await;
    let id = harness.save(1, None, "db").await;
    harness
        .send(Command::Connect {
            request: RequestId(2),
            id,
            password: PasswordSource::None,
            ssh_secret: PasswordSource::Saved,
        })
        .await;

    harness
        .send(Command::Disconnect {
            request: RequestId(3),
            id,
        })
        .await;
    let attempt = harness.until_terminal(RequestId(2)).await;
    let disconnect = harness.until_terminal(RequestId(3)).await;

    assert_eq!(
        attempt.last().map(failed_kind),
        Some(ErrorKind::Connection),
        "{attempt:?}"
    );
    assert_eq!(
        disconnect.last(),
        Some(&Event::RequestCompleted {
            request: RequestId(3)
        })
    );
}

#[tokio::test]
async fn cancelling_an_execute_abandons_the_session_it_is_opening() {
    let connector = ScriptedConnector {
        session_delay: NEVER,
        ..ScriptedConnector::default()
    };
    let harness = Harness::with_connector(connector).await;
    let id = harness.save(1, None, "db").await;
    harness.connect(2, id, PasswordSource::None).await;
    let tab = TabId(1);
    harness
        .send(Command::OpenTab {
            tab,
            connection: id,
        })
        .await;
    harness
        .send(Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request: RequestId(3),
            tab,
            script: "select 1".into(),
            target: ExecuteTarget::All,
            confirmed: false,
        })
        .await;
    while harness.connector.sessions.opens.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    harness
        .send(Command::Cancel {
            tab,
            request: RequestId(3),
        })
        .await;
    let events = harness.until_terminal(RequestId(3)).await;

    assert!(
        matches!(
            events.last(),
            Some(Event::ExecutionFinished {
                status: ExecutionStatus::Cancelled { .. },
                ..
            })
        ),
        "{events:?}"
    );
}

#[tokio::test]
async fn a_leftover_keychain_entry_is_never_sent() {
    let harness = Harness::new().await;
    let id = harness.save(1, None, "db").await;
    let leftover = SecretString::from("leftover");
    harness.secrets.set(id, &leftover).unwrap();

    let connected = harness.connect(2, id, PasswordSource::Saved).await;
    let tested = harness
        .request(
            Command::TestConnection {
                request: RequestId(3),
                id: Some(id),
                settings: settings("db"),
                password: PasswordSource::Saved,
                ssh_secret: PasswordSource::Saved,
            },
            RequestId(3),
        )
        .await;

    assert_eq!(failed_kind(&connected), ErrorKind::PasswordRequired);
    assert_eq!(
        tested.last().map(failed_kind),
        Some(ErrorKind::PasswordRequired)
    );
    assert_eq!(harness.connector.connects.load(Ordering::SeqCst), 0);
}

struct LockedSecretStore;

impl SecretStore for LockedSecretStore {
    fn get(&self, _id: ConnectionId) -> Result<Option<SecretString>, CoreError> {
        Err(CoreError::SecretStore("the keychain is locked".into()))
    }

    fn set(&self, _id: ConnectionId, _password: &SecretString) -> Result<(), CoreError> {
        Ok(())
    }

    fn delete(&self, _id: ConnectionId) -> Result<(), CoreError> {
        Ok(())
    }

    fn get_ssh(&self, id: ConnectionId) -> Result<Option<SecretString>, CoreError> {
        self.get(id)
    }

    fn set_ssh(&self, _id: ConnectionId, _secret: &SecretString) -> Result<(), CoreError> {
        Ok(())
    }

    fn delete_ssh(&self, _id: ConnectionId) -> Result<(), CoreError> {
        Ok(())
    }
}

#[tokio::test]
async fn a_locked_keychain_asks_for_the_password_and_says_why() {
    let directory = tempfile::tempdir().unwrap();
    let harness = Harness::start_over(
        directory.path().join("config.toml"),
        Arc::new(InMemorySecretStore::default()),
        Arc::new(LockedSecretStore),
        Arc::new(ScriptedConnector::default()),
        1024,
    )
    .await;
    let id = harness.save(1, None, "db").await;
    harness
        .request(
            Command::SaveConnection {
                request: RequestId(2),
                id: Some(id),
                settings: settings("db"),
                password: PasswordUpdate::Save(SecretString::from("secret")),
                ssh_secret: PasswordUpdate::Keep,
                folder: None,
            },
            RequestId(2),
        )
        .await;

    let events = harness
        .request(
            Command::Connect {
                request: RequestId(3),
                id,
                password: PasswordSource::Saved,
                ssh_secret: PasswordSource::Saved,
            },
            RequestId(3),
        )
        .await;

    assert_eq!(
        events.last().map(failed_kind),
        Some(ErrorKind::PasswordRequired)
    );
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::Error { error } if error.kind == ErrorKind::SecretStore
        )),
        "{events:?}"
    );
}
