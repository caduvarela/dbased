//! A tab of a Core that loads results in small portions, and tables too big to read ahead.
use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, Endpoint, Event, ExecuteTarget, ExecutionStatus,
    LimitKey, PasswordSource, PasswordUpdate, ResultId, ResultStatus, ServerEndpoint, ServerKind,
    SessionState, TabId, TlsMode, Value,
};
use secrecy::SecretString;
use sqlx::Connection as _;

use super::rig::Rig;
use super::{PASSWORD, mysql};

pub const TAB: TabId = TabId(1);
pub const PORTION: u64 = 50;
/// Far more bytes than the sockets between client and server hold, so an unread result stays
/// open on the server.
pub const BIG_ROWS: u64 = 40_000;

pub struct Tab {
    pub rig: Rig,
    pub connection: ConnectionId,
}

/// What one `ResultFinished` said.
pub type Finished = (ResultStatus, u64);

pub fn finished(events: &[Event]) -> Vec<Finished> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::ResultFinished { outcome, .. } => Some((outcome.status, outcome.rows_received)),
            _ => None,
        })
        .collect()
}

pub fn replaced(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::RowsReplaced { .. }))
}

pub fn pause_ended(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::PauseEnded { .. }))
}

pub fn states(events: &[Event]) -> Vec<SessionState> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::SessionStateChanged { state, .. } => Some(*state),
            _ => None,
        })
        .collect()
}

pub fn first_result(events: &[Event]) -> ResultId {
    events
        .iter()
        .find_map(|event| match event {
            Event::ResultStarted { result, .. } => Some(*result),
            _ => None,
        })
        .expect("a result started")
}

impl Tab {
    pub async fn open(settings: ConnectionSettings, password: Option<&str>, pause: u64) -> Self {
        let mut rig = Rig::start().await;
        let changes = vec![
            (LimitKey::RowsPerQuery, PORTION),
            (LimitKey::PauseSeconds, pause),
        ];
        rig.ask(|request| Command::SetLimits { request, changes })
            .await;
        let connection = rig.save(settings, PasswordUpdate::Keep).await;
        let password = password.map_or(PasswordSource::Saved, |typed| {
            PasswordSource::Typed(SecretString::from(typed))
        });
        rig.ask(|request| Command::Connect {
            request,
            id: connection,
            password,
            ssh_secret: PasswordSource::Saved,
        })
        .await;
        rig.send(Command::OpenTab {
            tab: TAB,
            connection,
        })
        .await;
        Self { rig, connection }
    }

    pub async fn run(&mut self, script: &str) -> Vec<Event> {
        let script = script.to_owned();
        let events = self
            .rig
            .ask(|request| Command::Execute {
                parameters: dbased_commands::Parameters::AsWritten,
                request,
                tab: TAB,
                script,
                target: ExecuteTarget::All,
                confirmed: true,
            })
            .await;
        let done = matches!(
            events.last(),
            Some(Event::ExecutionFinished {
                status: ExecutionStatus::Completed,
                ..
            })
        );
        assert!(done, "{events:?}");
        events
    }

    pub async fn more(&mut self, result: ResultId, rows: Option<u64>) -> Vec<Event> {
        let events = self
            .rig
            .ask(|request| Command::LoadMore {
                request,
                tab: TAB,
                result,
                rows,
            })
            .await;
        let done = matches!(events.last(), Some(Event::RequestCompleted { .. }));
        assert!(done, "{events:?}");
        events
    }

    /// The first column of the rows `start..start + count`.
    pub async fn numbers(&self, result: ResultId, start: u64, count: u32) -> Vec<i64> {
        self.rig
            .send(Command::FetchRows {
                result,
                start,
                count,
                whole: true,
            })
            .await;
        let events = self
            .rig
            .until(|event| matches!(event, Event::RowsWindow { .. }))
            .await;
        let Some(Event::RowsWindow { rows, .. }) = events.last() else {
            panic!("no window: {events:?}");
        };
        rows.iter()
            .map(|row| match row[0] {
                Value::Int(number) => number,
                ref other => panic!("not a number: {other:?}"),
            })
            .collect()
    }

    /// The first value of a one-row statement.
    pub async fn value(&mut self, sql: &str) -> i64 {
        let events = self.run(sql).await;
        self.numbers(first_result(&events), 0, 1).await[0]
    }

    pub async fn until_pause_ends(&self) -> Vec<Event> {
        self.rig
            .until(|event| matches!(event, Event::PauseEnded { .. }))
            .await
    }

    pub async fn disconnect(&mut self) -> Vec<Event> {
        let id = self.connection;
        self.rig
            .ask(|request| Command::Disconnect { request, id })
            .await
    }

    pub async fn close_tab(&mut self) -> Vec<Event> {
        self.rig.send(Command::CloseTab { tab: TAB }).await;
        self.rig
            .until(|event| matches!(event, Event::TabClosed { .. }))
            .await
    }
}

pub fn numbers_from(first: i64, count: i64) -> Vec<i64> {
    (first..first + count).collect()
}

pub fn server_settings(
    kind: ServerKind,
    port: u16,
    user: &str,
    database: &str,
) -> ConnectionSettings {
    ConnectionSettings {
        name: "portions".into(),
        endpoint: Endpoint::Server(ServerEndpoint {
            kind,
            host: "127.0.0.1".into(),
            port,
            user: user.into(),
            database: database.into(),
            tls: match kind {
                ServerKind::MySql => TlsMode::Require,
                ServerKind::Postgres => TlsMode::Disable,
            },
            ca_file: None,
            ssh: None,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
        read_only: false,
    }
}

pub async fn postgres_tab(pause: u64) -> (super::TestDatabase, Tab) {
    let database = postgres_with_big().await;
    let tab = postgres_tab_at(&database, database.server.port, pause).await;
    (database, tab)
}

/// A tab that reaches the server through `port`.
pub async fn postgres_tab_at(database: &super::TestDatabase, port: u16, pause: u64) -> Tab {
    let settings = server_settings(ServerKind::Postgres, port, "postgres", &database.name);
    Tab::open(settings, Some(PASSWORD), pause).await
}

pub async fn postgres_with_big() -> super::TestDatabase {
    let database = super::TestDatabase::create().await;
    let mut admin = database.connection().await;
    sqlx::raw_sql(
        "CREATE TABLE big AS SELECT g AS n, repeat('x', 1000) AS filler \
         FROM generate_series(1, 40000) g",
    )
    .execute(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();
    database
}

pub async fn mysql_tab(pause: u64) -> (mysql::TestDatabase, Tab) {
    let database = mysql_with_big().await;
    let tab = mysql_tab_at(&database, database.server.port, pause).await;
    (database, tab)
}

/// A tab that reaches the server through `port`.
pub async fn mysql_tab_at(database: &mysql::TestDatabase, port: u16, pause: u64) -> Tab {
    let settings = server_settings(ServerKind::MySql, port, "root", &database.name);
    Tab::open(settings, Some(mysql::PASSWORD), pause).await
}

pub async fn mysql_with_big() -> mysql::TestDatabase {
    let database = mysql::TestDatabase::create().await;
    database.create_numbers(40_000).await;
    database
        .setup(&[
            "CREATE TABLE big (n INT NOT NULL PRIMARY KEY, filler VARCHAR(1000) NOT NULL)",
            "INSERT INTO big SELECT n, REPEAT('x', 1000) FROM nums",
        ])
        .await;
    database
}

pub const BIG: &str = "SELECT n, filler FROM big ORDER BY n";
