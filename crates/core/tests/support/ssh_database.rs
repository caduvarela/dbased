//! A real database behind the SSH server of the test, and a Core that reaches it through it.

#![allow(clippy::unwrap_used, clippy::expect_used)]
// @NOTE: each test binary uses a different part of this module.
#![allow(dead_code)]

use std::sync::Arc;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, Endpoint, Event, ExecuteTarget, ExecutionStatus,
    RequestId, ServerEndpoint, ServerKind, SshLogin, TabId, TlsMode,
};
use sqlx::{Connection as _, MySqlConnection, PgConnection};

use super::certificates::{Database, PASSWORD as DATABASE_PASSWORD, Server};
use super::rig::Rig;
use super::ssh::server::{Rules, TestServer};
use super::ssh::{Isolated, save, trust_and_connect, tunnel_to};

pub fn settings(server: &Server, ssh_port: u16, host: &str, tls: TlsMode) -> ConnectionSettings {
    let (kind, user, database) = match server.database {
        Database::Postgres => (ServerKind::Postgres, "postgres", "postgres"),
        Database::MySql => (ServerKind::MySql, "root", "mysql"),
    };
    let endpoint = ServerEndpoint {
        kind,
        host: host.into(),
        port: server.port,
        user: user.into(),
        database: database.into(),
        tls,
        ca_file: None,
        ssh: Some(tunnel_to(ssh_port, SshLogin::Password)),
    };
    ConnectionSettings::new("tunnelled", Endpoint::Server(endpoint))
}

/// A connected, tunnelled connection and its Core.
pub struct Service {
    pub rig: Rig,
    pub ssh: TestServer,
    pub id: ConnectionId,
}

pub async fn open(server: &Server) -> Service {
    let ssh = TestServer::start(Rules::default()).await;
    let mut rig = Rig::start_with(Arc::new(Isolated::new())).await;
    let settings = settings(server, ssh.port, "127.0.0.1", TlsMode::Require);
    let id = save(&mut rig, settings, DATABASE_PASSWORD).await;
    trust_and_connect(&mut rig, id).await;
    Service { rig, ssh, id }
}

pub async fn open_tab(rig: &Rig, tab: TabId, connection: ConnectionId) {
    rig.send(Command::OpenTab { tab, connection }).await;
}

pub fn execute(request: RequestId, tab: TabId, script: &str) -> Command {
    Command::Execute {
        parameters: dbased_commands::Parameters::AsWritten,
        request,
        tab,
        script: script.into(),
        target: ExecuteTarget::All,
        confirmed: true,
    }
}

pub async fn run(rig: &mut Rig, tab: TabId, script: &str) -> Vec<Event> {
    rig.ask(|request| execute(request, tab, script)).await
}

pub fn finished(events: &[Event]) -> bool {
    matches!(
        events.last(),
        Some(Event::ExecutionFinished {
            status: ExecutionStatus::Completed,
            ..
        })
    )
}

/// A connection that does not go through the tunnel, to look behind the Core's back.
pub enum Admin {
    Postgres(PgConnection),
    MySql(MySqlConnection),
}

impl Admin {
    pub async fn open(server: &Server) -> Self {
        match server.database {
            Database::Postgres => {
                let options = sqlx::postgres::PgConnectOptions::new_without_pgpass()
                    .host("127.0.0.1")
                    .port(server.port)
                    .username("postgres")
                    .password(DATABASE_PASSWORD)
                    .database("postgres");
                Self::Postgres(PgConnection::connect_with(&options).await.unwrap())
            }
            Database::MySql => {
                let options = sqlx::mysql::MySqlConnectOptions::new()
                    .host("127.0.0.1")
                    .port(server.port)
                    .username("root")
                    .password(DATABASE_PASSWORD)
                    .database("mysql");
                Self::MySql(MySqlConnection::connect_with(&options).await.unwrap())
            }
        }
    }

    pub async fn run(&mut self, sql: &str) {
        let sql = sqlx::AssertSqlSafe(sql.to_owned());
        match self {
            Self::Postgres(connection) => {
                sqlx::raw_sql(sql).execute(connection).await.unwrap();
            }
            Self::MySql(connection) => {
                sqlx::raw_sql(sql).execute(connection).await.unwrap();
            }
        }
    }

    pub async fn count(&mut self, sql: &str) -> i64 {
        let sql = sqlx::AssertSqlSafe(sql.to_owned());
        match self {
            Self::Postgres(connection) => {
                sqlx::query_scalar(sql).fetch_one(connection).await.unwrap()
            }
            Self::MySql(connection) => sqlx::query_scalar(sql).fetch_one(connection).await.unwrap(),
        }
    }

    /// Waits until another session is running a statement that holds `marker`.
    pub async fn wait_for_running(&mut self, marker: &str) {
        let sql = match self {
            Self::Postgres(_) => format!(
                "SELECT count(*) FROM pg_stat_activity WHERE state = 'active' \
                 AND pid <> pg_backend_pid() AND query ILIKE '%{marker}%'"
            ),
            Self::MySql(_) => format!(
                "SELECT count(*) FROM information_schema.processlist WHERE id <> CONNECTION_ID() \
                 AND info LIKE '%{marker}%'"
            ),
        };
        while self.count(&sql).await == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
}
