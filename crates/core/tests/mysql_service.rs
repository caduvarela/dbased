#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The Core service over a real MySQL server through the default connector.

mod support;

use std::sync::Arc;
use std::time::Duration;

use dbased_commands::{
    Command, ConnectionSettings, CsvOptions, Endpoint, Event, ExecuteTarget, ExecutionStatus,
    ExportStatus, MetadataItemKind, MetadataNode, PasswordSource, PasswordUpdate, RequestId,
    ResultId, ServerEndpoint, ServerKind, TabId, TlsMode, UiLink, Value, bridge,
};
use dbased_core::{ConnectionStore, Core, CoreDependencies, DefaultConnector, InMemorySecretStore};
use secrecy::SecretString;
use support::mysql::{PASSWORD, TestDatabase};

const TAB: TabId = TabId(1);

async fn next_event(link: &UiLink) -> Event {
    tokio::time::timeout(Duration::from_secs(60), link.events.recv())
        .await
        .expect("an event arrives in time")
        .expect("the event channel is open")
}

/// Sends a command and returns the events up to the terminal one of `request`.
async fn request(link: &UiLink, command: Command, request: u64) -> Vec<Event> {
    link.commands.send(command).await.unwrap();
    let mut seen = Vec::new();
    loop {
        let event = next_event(link).await;
        let done = match &event {
            Event::ConnectionSaved { request: found, .. }
            | Event::RequestCompleted { request: found }
            | Event::RequestFailed { request: found, .. }
            | Event::ChildrenLoaded { request: found, .. }
            | Event::ExecutionFinished { request: found, .. }
            | Event::ExportFinished { request: found, .. } => found.0 == request,
            _ => false,
        };
        seen.push(event);
        if done {
            return seen;
        }
    }
}

#[tokio::test]
async fn the_default_connector_serves_mysql_from_connect_to_disconnect() {
    let database = TestDatabase::create().await;
    database.create_numbers(100).await;
    database
        .setup(&["CREATE PROCEDURE list_numbers() SELECT n FROM nums ORDER BY n"])
        .await;
    let directory = tempfile::tempdir().unwrap();
    let (link, core_link) = bridge(256, 1024);
    let core = Core::new(CoreDependencies {
        connection_store: ConnectionStore::new(directory.path().join("config.toml")),
        secret_store: Arc::new(InMemorySecretStore::default()),
        connector: Arc::new(DefaultConnector),
    });
    let core = tokio::spawn(core.run(core_link));
    let settings = ConnectionSettings {
        name: "mysql".into(),
        endpoint: Endpoint::Server(ServerEndpoint {
            kind: ServerKind::MySql,
            host: "127.0.0.1".into(),
            port: database.server.port,
            user: "root".into(),
            database: database.name.clone(),
            tls: TlsMode::Require,
        }),
    };

    let saved = request(
        &link,
        Command::SaveConnection {
            request: RequestId(1),
            id: None,
            settings,
            password: PasswordUpdate::Keep,
        },
        1,
    )
    .await;
    let Some(Event::ConnectionSaved { id, .. }) = saved.last() else {
        panic!("the connection was not saved: {saved:?}");
    };
    let connection = *id;
    let connected = request(
        &link,
        Command::Connect {
            request: RequestId(2),
            id: connection,
            password: PasswordSource::Typed(SecretString::from(PASSWORD)),
        },
        2,
    )
    .await;
    assert_eq!(
        connected.last(),
        Some(&Event::RequestCompleted {
            request: RequestId(2)
        })
    );

    let tables = request(
        &link,
        Command::LoadChildren {
            request: RequestId(3),
            connection,
            node: MetadataNode::Schema {
                schema: database.name.clone(),
            },
        },
        3,
    )
    .await;
    let Some(Event::ChildrenLoaded { items, .. }) = tables.last() else {
        panic!("expected the tables: {tables:?}");
    };
    assert!(
        items
            .iter()
            .any(|item| item.kind == MetadataItemKind::Table && item.name == "nums")
    );

    link.commands
        .send(Command::OpenTab {
            tab: TAB,
            connection,
        })
        .await
        .unwrap();
    let executed = request(
        &link,
        Command::Execute {
            request: RequestId(4),
            tab: TAB,
            script: "SELECT n FROM nums ORDER BY n; SELECT 'second'".into(),
            target: ExecuteTarget::All,
        },
        4,
    )
    .await;
    assert_eq!(
        executed.last(),
        Some(&Event::ExecutionFinished {
            request: RequestId(4),
            status: ExecutionStatus::Completed,
        })
    );
    let result = ResultId {
        request: RequestId(4),
        statement: 1,
    };
    link.commands
        .send(Command::FetchRows {
            result,
            start: 0,
            count: 10,
        })
        .await
        .unwrap();
    assert_eq!(
        next_event(&link).await,
        Event::RowsWindow {
            result,
            start: 0,
            rows: vec![vec![Value::Text("second".into())]],
        }
    );

    let path = directory.path().join("nums.csv");
    let exported = request(
        &link,
        Command::ExportCsv {
            request: RequestId(5),
            connection,
            sql: "SELECT n FROM nums ORDER BY n".into(),
            path: path.clone(),
            options: CsvOptions::default(),
        },
        5,
    )
    .await;
    assert!(matches!(
        exported.last(),
        Some(Event::ExportFinished {
            status: ExportStatus::Completed,
            rows_written: 100,
            ..
        })
    ));
    assert_eq!(std::fs::read_to_string(path).unwrap().lines().count(), 101);

    // A procedure that returns rows answers with more than one result.
    let path = directory.path().join("procedure.csv");
    let exported = request(
        &link,
        Command::ExportCsv {
            request: RequestId(7),
            connection,
            sql: "CALL list_numbers()".into(),
            path: path.clone(),
            options: CsvOptions::default(),
        },
        7,
    )
    .await;
    assert!(
        matches!(
            exported.last(),
            Some(Event::ExportFinished {
                status: ExportStatus::Completed,
                rows_written: 100,
                ..
            })
        ),
        "{exported:?}"
    );
    assert_eq!(std::fs::read_to_string(path).unwrap().lines().count(), 101);

    let called = request(
        &link,
        Command::Execute {
            request: RequestId(8),
            tab: TAB,
            script: "CALL list_numbers()".into(),
            target: ExecuteTarget::All,
        },
        8,
    )
    .await;
    assert!(
        !called
            .iter()
            .any(|event| matches!(event, Event::Error { .. })),
        "{called:?}"
    );
    assert_eq!(
        called.last(),
        Some(&Event::ExecutionFinished {
            request: RequestId(8),
            status: ExecutionStatus::Completed,
        })
    );

    let disconnected = request(
        &link,
        Command::Disconnect {
            request: RequestId(6),
            id: connection,
        },
        6,
    )
    .await;
    assert_eq!(
        disconnected.last(),
        Some(&Event::RequestCompleted {
            request: RequestId(6)
        })
    );

    drop(link.commands);
    tokio::time::timeout(Duration::from_secs(30), core)
        .await
        .expect("the core stops")
        .unwrap();
}
