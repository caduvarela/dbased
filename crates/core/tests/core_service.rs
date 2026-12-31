#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, Endpoint, ErrorKind, Event, MetadataItem,
    MetadataItemKind, MetadataNode, PasswordSource, PasswordUpdate, RequestId, ServerEndpoint,
    ServerKind, TlsMode,
};
use secrecy::SecretString;
use support::rig::Rig;
use support::{PASSWORD, TestDatabase};

struct Service {
    rig: Rig,
}

impl Service {
    async fn start() -> Self {
        Self {
            rig: Rig::start().await,
        }
    }

    /// Sends a command and returns the terminal event of its request.
    async fn request(&self, command: Command, request: u64) -> Event {
        let mut events = self.rig.request(command, RequestId(request)).await;
        events
            .pop()
            .expect("the request ends with its terminal event")
    }

    async fn save(&self, database: &TestDatabase, user: &str) -> ConnectionId {
        let settings = ConnectionSettings {
            name: "integration".into(),
            endpoint: Endpoint::Server(ServerEndpoint {
                kind: ServerKind::Postgres,
                host: "127.0.0.1".into(),
                port: database.server.port,
                user: user.into(),
                database: database.name.clone(),
                tls: TlsMode::Disable,
                ca_file: None,
                ssh: None,
            }),
            environment: None,
            confirm_writes: false,
            transaction_mode: Default::default(),
            read_only: false,
        };
        let event = self
            .request(
                Command::SaveConnection {
                    request: RequestId(1),
                    id: None,
                    settings,
                    password: PasswordUpdate::Keep,
                    ssh_secret: PasswordUpdate::Keep,
                    folder: None,
                },
                1,
            )
            .await;
        match event {
            Event::ConnectionSaved { id, .. } => id,
            other => panic!("expected ConnectionSaved, got {other:?}"),
        }
    }

    async fn children(
        &self,
        request: u64,
        id: ConnectionId,
        node: MetadataNode,
    ) -> Vec<MetadataItem> {
        let event = self
            .request(
                Command::LoadChildren {
                    request: RequestId(request),
                    connection: id,
                    node,
                },
                request,
            )
            .await;
        match event {
            Event::ChildrenLoaded { items, .. } => items,
            other => panic!("expected ChildrenLoaded, got {other:?}"),
        }
    }

    async fn stop(self) {
        self.rig.close().await;
    }
}

fn typed_password() -> PasswordSource {
    PasswordSource::Typed(SecretString::from(PASSWORD))
}

async fn backends_in(database: &TestDatabase) -> i64 {
    let mut admin = database.admin().await;
    sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE datname = $1")
        .bind(&database.name)
        .fetch_one(&mut admin)
        .await
        .unwrap()
}

#[tokio::test]
async fn connects_lists_schemas_and_tables_and_disconnect_closes_the_pool() {
    let database = TestDatabase::create().await;
    let mut owner = connect_to(&database).await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        "CREATE TABLE people (id bigint NOT NULL, nickname text); \
         CREATE VIEW everyone AS SELECT id FROM people",
    ))
    .execute(&mut owner)
    .await
    .unwrap();
    sqlx::Connection::close(owner).await.unwrap();

    let service = Service::start().await;
    let id = service.save(&database, "postgres").await;

    let connected = service
        .request(
            Command::Connect {
                request: RequestId(2),
                id,
                password: typed_password(),
                ssh_secret: PasswordSource::Saved,
            },
            2,
        )
        .await;
    assert_eq!(
        connected,
        Event::RequestCompleted {
            request: RequestId(2)
        }
    );

    let schemas = service.children(3, id, MetadataNode::Connection).await;
    assert!(
        schemas
            .iter()
            .any(|item| item.kind == MetadataItemKind::Schema && item.name == "public")
    );

    let tables = service
        .children(
            4,
            id,
            MetadataNode::Schema {
                schema: "public".into(),
            },
        )
        .await;
    assert_eq!(
        tables,
        vec![
            MetadataItem {
                kind: MetadataItemKind::Table,
                name: "people".into()
            },
            MetadataItem {
                kind: MetadataItemKind::View,
                name: "everyone".into()
            },
        ]
    );

    let columns = service
        .children(
            5,
            id,
            MetadataNode::Table {
                schema: "public".into(),
                name: "people".into(),
            },
        )
        .await;
    assert_eq!(
        columns,
        vec![
            MetadataItem {
                kind: MetadataItemKind::Column {
                    type_name: "bigint".into(),
                    nullable: false
                },
                name: "id".into()
            },
            MetadataItem {
                kind: MetadataItemKind::Column {
                    type_name: "text".into(),
                    nullable: true
                },
                name: "nickname".into()
            },
        ]
    );
    assert!(
        backends_in(&database).await > 0,
        "the pool holds a connection"
    );

    let disconnected = service
        .request(
            Command::Disconnect {
                request: RequestId(6),
                id,
            },
            6,
        )
        .await;
    assert_eq!(
        disconnected,
        Event::RequestCompleted {
            request: RequestId(6)
        }
    );
    assert_eq!(backends_in(&database).await, 0, "the pool is closed");
    service.stop().await;
}

#[tokio::test]
async fn a_wrong_password_ends_the_request_with_authentication() {
    let database = TestDatabase::create().await;
    let service = Service::start().await;
    let id = service.save(&database, "postgres").await;

    let event = service
        .request(
            Command::Connect {
                request: RequestId(2),
                id,
                password: PasswordSource::Typed(SecretString::from("definitely-wrong")),
                ssh_secret: PasswordSource::Saved,
            },
            2,
        )
        .await;
    match event {
        Event::RequestFailed { error, .. } => assert_eq!(error.kind, ErrorKind::Authentication),
        other => panic!("expected RequestFailed, got {other:?}"),
    }
    service.stop().await;
}

#[tokio::test]
async fn shutdown_closes_the_pool_of_a_connected_connection() {
    let database = TestDatabase::create().await;
    let service = Service::start().await;
    let id = service.save(&database, "postgres").await;
    service
        .request(
            Command::Connect {
                request: RequestId(2),
                id,
                password: typed_password(),
                ssh_secret: PasswordSource::Saved,
            },
            2,
        )
        .await;
    service.children(3, id, MetadataNode::Connection).await;
    assert!(backends_in(&database).await > 0);

    service.stop().await;
    assert_eq!(backends_in(&database).await, 0);
}

#[tokio::test]
async fn test_connection_succeeds_and_leaves_nothing_open() {
    let database = TestDatabase::create().await;
    let service = Service::start().await;
    let settings = ConnectionSettings {
        name: "probe".into(),
        endpoint: Endpoint::Server(ServerEndpoint {
            kind: ServerKind::Postgres,
            host: "127.0.0.1".into(),
            port: database.server.port,
            user: "postgres".into(),
            database: database.name.clone(),
            tls: TlsMode::Disable,
            ca_file: None,
            ssh: None,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
        read_only: false,
    };
    let event = service
        .request(
            Command::TestConnection {
                request: RequestId(1),
                id: None,
                settings,
                password: typed_password(),
                ssh_secret: PasswordSource::Saved,
            },
            1,
        )
        .await;
    assert_eq!(
        event,
        Event::RequestCompleted {
            request: RequestId(1)
        }
    );
    assert_eq!(backends_in(&database).await, 0);
    service.stop().await;
}

async fn connect_to(database: &TestDatabase) -> sqlx::PgConnection {
    use sqlx::ConnectOptions;
    sqlx::postgres::PgConnectOptions::new_without_pgpass()
        .host("127.0.0.1")
        .port(database.server.port)
        .username("postgres")
        .password(PASSWORD)
        .database(&database.name)
        .ssl_mode(sqlx::postgres::PgSslMode::Disable)
        .connect()
        .await
        .unwrap()
}
