#![cfg(feature = "integration")]

//! The Core service over a real MySQL server through the default connector.

mod support;

use dbased_commands::{
    Command, ConnectionSettings, CsvOptions, Endpoint, Event, ExecuteTarget, ExecutionStatus,
    ExportFormat, ExportStatus, MetadataItemKind, MetadataNode, PasswordSource, PasswordUpdate,
    RequestId, ResultId, ServerEndpoint, ServerKind, TabId, TlsMode, Value,
};
use secrecy::SecretString;
use support::mysql::{PASSWORD, TestDatabase};
use support::rig::Rig;

const TAB: TabId = TabId(1);

#[tokio::test]
async fn the_default_connector_serves_mysql_from_connect_to_disconnect() {
    let database = TestDatabase::create().await;
    database.create_numbers(100).await;
    database
        .setup(&["CREATE PROCEDURE list_numbers() SELECT n FROM nums ORDER BY n"])
        .await;
    let directory = tempfile::tempdir().unwrap();
    let rig = Rig::start().await;
    let settings = ConnectionSettings {
        name: "mysql".into(),
        endpoint: Endpoint::Server(ServerEndpoint {
            kind: ServerKind::MySql,
            host: "127.0.0.1".into(),
            port: database.server.port,
            user: "root".into(),
            database: database.name.clone(),
            tls: TlsMode::Require,
            ca_file: None,
            ssh: None,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
        read_only: false,
    };

    let saved = rig
        .request(
            Command::SaveConnection {
                request: RequestId(1),
                id: None,
                settings,
                password: PasswordUpdate::Keep,
                ssh_secret: PasswordUpdate::Keep,
                folder: None,
            },
            RequestId(1),
        )
        .await;
    let Some(Event::ConnectionSaved { id, .. }) = saved.last() else {
        panic!("the connection was not saved: {saved:?}");
    };
    let connection = *id;
    let connected = rig
        .request(
            Command::Connect {
                request: RequestId(2),
                id: connection,
                password: PasswordSource::Typed(SecretString::from(PASSWORD)),
                ssh_secret: PasswordSource::Saved,
            },
            RequestId(2),
        )
        .await;
    assert_eq!(
        connected.last(),
        Some(&Event::RequestCompleted {
            request: RequestId(2)
        })
    );

    let tables = rig
        .request(
            Command::LoadChildren {
                request: RequestId(3),
                connection,
                node: MetadataNode::Schema {
                    schema: database.name.clone(),
                },
            },
            RequestId(3),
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

    rig.send(Command::OpenTab {
        tab: TAB,
        connection,
    })
    .await;
    let executed = rig
        .request(
            Command::Execute {
                parameters: dbased_commands::Parameters::AsWritten,
                request: RequestId(4),
                tab: TAB,
                script: "SELECT n FROM nums ORDER BY n; SELECT 'second'".into(),
                target: ExecuteTarget::All,
                confirmed: false,
            },
            RequestId(4),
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
    rig.send(Command::FetchRows {
        result,
        start: 0,
        count: 10,
        whole: true,
    })
    .await;
    assert_eq!(
        rig.next_event().await,
        Event::RowsWindow {
            result,
            start: 0,
            rows: vec![vec![Value::Text("second".into())]],
            whole: true,
        }
    );

    let path = directory.path().join("nums.csv");
    let exported = rig
        .request(
            Command::Export {
                parameters: dbased_commands::Parameters::AsWritten,
                request: RequestId(5),
                connection,
                tab: None,
                sql: "SELECT n FROM nums ORDER BY n".into(),
                path: path.clone(),
                format: ExportFormat::Csv(CsvOptions::default()),
                confirmed: false,
            },
            RequestId(5),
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

    // @NOTE: a procedure that returns rows answers with more than one result.
    let path = directory.path().join("procedure.csv");
    let exported = rig
        .request(
            Command::Export {
                parameters: dbased_commands::Parameters::AsWritten,
                request: RequestId(7),
                connection,
                tab: None,
                sql: "CALL list_numbers()".into(),
                path: path.clone(),
                format: ExportFormat::Csv(CsvOptions::default()),
                confirmed: false,
            },
            RequestId(7),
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

    let called = rig
        .request(
            Command::Execute {
                parameters: dbased_commands::Parameters::AsWritten,
                request: RequestId(8),
                tab: TAB,
                script: "CALL list_numbers()".into(),
                target: ExecuteTarget::All,
                confirmed: false,
            },
            RequestId(8),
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

    let disconnected = rig
        .request(
            Command::Disconnect {
                request: RequestId(6),
                id: connection,
            },
            RequestId(6),
        )
        .await;
    assert_eq!(
        disconnected.last(),
        Some(&Event::RequestCompleted {
            request: RequestId(6)
        })
    );

    rig.close().await;
}
