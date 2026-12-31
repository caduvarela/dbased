//! The harness the service tests share: a scripted driver and connector, and a running Core.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_channel::{Receiver, Sender};
use async_trait::async_trait;
use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, ConnectionSummary, DetailObject, DetailSection,
    Details, Endpoint, ErrorKind, Event, ObjectNames, PasswordSource, PasswordUpdate, RequestId,
    ServerEndpoint, ServerKind, TlsMode, bridge,
};
use futures_util::future::BoxFuture;
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::scripted_session::{ScriptedSession, SessionLog};
use super::{
    ConnectOptions, ConnectionStore, Core, CoreDependencies, DriverConnector, InMemorySecretStore,
    SecretStore,
};
use crate::ssh::SshError;
use crate::{
    Column, CoreError, DatabaseErrorInfo, Driver, Routine, RoutineKind, Schema, Session, TableRef,
    ViewRef,
};

const EVENT_TIMEOUT: Duration = Duration::from_secs(5);

/// What the scripted driver answers to `object_names`.
#[derive(Debug, Clone, Default)]
pub(super) struct ScriptedNames {
    pub(super) fail: bool,
    pub(super) answer: ObjectNames,
    pub(super) limits_asked: Arc<Mutex<Vec<usize>>>,
}

struct ScriptedDriver {
    names: ScriptedNames,
    details: Option<Details>,
    panic_on_close: bool,
    closes: Arc<AtomicUsize>,
    sessions: Arc<SessionLog>,
    session_delay: Duration,
    tunnel: Option<watch::Receiver<bool>>,
}

#[async_trait]
impl Driver for ScriptedDriver {
    fn lost(&self) -> Option<CoreError> {
        let down = self.tunnel.as_ref().is_some_and(|tunnel| *tunnel.borrow());
        down.then(|| SshError::Lost(dbased_commands::NetworkCause::Closed).into())
    }

    fn loss(&self) -> Option<BoxFuture<'static, ()>> {
        let mut tunnel = self.tunnel.clone()?;
        Some(Box::pin(async move {
            tunnel.wait_for(|down| *down).await.map(drop).ok();
        }))
    }

    async fn open_session(&self) -> Result<Box<dyn Session>, CoreError> {
        self.sessions.opens.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(self.session_delay).await;
        self.sessions.order.lock().unwrap().push("session_open");
        Ok(Box::new(ScriptedSession {
            log: self.sessions.clone(),
        }))
    }

    async fn open_export_session(&self) -> Result<Box<dyn Session>, CoreError> {
        self.sessions.exports.fetch_add(1, Ordering::SeqCst);
        self.open_session().await
    }

    async fn list_schemas(&self) -> Result<Vec<Schema>, CoreError> {
        Ok(vec![
            Schema {
                name: "public".into(),
            },
            Schema {
                name: "sales".into(),
            },
        ])
    }

    async fn list_tables(&self, schema: &str) -> Result<Vec<TableRef>, CoreError> {
        if schema == "broken" {
            return Err(CoreError::Database(DatabaseErrorInfo {
                sqlstate: "42501".into(),
                message: "permission denied".into(),
                detail: None,
                hint: None,
                position: None,
            }));
        }
        Ok(vec![TableRef {
            schema: schema.into(),
            name: "orders".into(),
        }])
    }

    async fn list_columns(&self, _table: &TableRef) -> Result<Vec<Column>, CoreError> {
        Ok(vec![Column {
            name: "id".into(),
            data_type: "bigint".into(),
            nullable: false,
        }])
    }

    async fn list_views(&self, schema: &str) -> Result<Vec<ViewRef>, CoreError> {
        Ok(vec![ViewRef {
            schema: schema.into(),
            name: "recent_orders".into(),
        }])
    }

    async fn list_routines(&self, schema: &str) -> Result<Vec<Routine>, CoreError> {
        let routine = |name: &str, arguments: &str, kind: RoutineKind| Routine {
            schema: schema.into(),
            name: name.into(),
            arguments: arguments.into(),
            kind,
        };
        let function = || RoutineKind::Function {
            return_type: "numeric".into(),
        };
        Ok(vec![
            routine("archive", "before date", RoutineKind::Procedure),
            routine("total", "order_id bigint", function()),
            routine("total", "order_id bigint, currency text", function()),
        ])
    }

    async fn object_names(&self, limit: usize) -> Result<ObjectNames, CoreError> {
        self.names.limits_asked.lock().unwrap().push(limit);
        if self.names.fail {
            return Err(CoreError::Connection("the catalog is gone".into()));
        }
        Ok(self.names.answer.clone())
    }

    async fn details(
        &self,
        _object: &DetailObject,
        _section: DetailSection,
    ) -> Result<Details, CoreError> {
        match &self.details {
            Some(details) => Ok(details.clone()),
            None => Err(CoreError::NotImplemented("details")),
        }
    }

    async fn close(&self) {
        assert!(!self.panic_on_close, "scripted panic on driver close");
        self.sessions.order.lock().unwrap().push("driver_close");
        self.closes.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub(super) struct ScriptedConnector {
    pub(super) connects: AtomicUsize,
    pub(super) closes: Arc<AtomicUsize>,
    pub(super) sessions: Arc<SessionLog>,
    pub(super) required_password: Option<&'static str>,
    pub(super) refuse: AtomicBool,
    pub(super) connect_delay: Duration,
    pub(super) session_delay: Duration,
    pub(super) panic_on_connect: bool,
    pub(super) panic_on_close: bool,
    pub(super) names: ScriptedNames,
    /// `None` leaves the driver without details, like one that has not implemented them.
    pub(super) details: Option<Details>,
    /// One entry per connect: how long it was given.
    pub(super) timeouts_given: Mutex<Vec<Duration>>,
    pub(super) options_given: Mutex<Vec<ConnectOptions>>,
    /// Set by a test to drop the "tunnel" of every driver given out.
    pub(super) tunnel: Option<watch::Sender<bool>>,
    /// One entry per connect: whether a password came with it.
    pub(super) passwords_given: Mutex<Vec<bool>>,
}

#[async_trait]
impl DriverConnector for ScriptedConnector {
    async fn connect(
        &self,
        _settings: &ConnectionSettings,
        password: Option<SecretString>,
        options: ConnectOptions,
    ) -> Result<Arc<dyn Driver>, CoreError> {
        self.passwords_given
            .lock()
            .unwrap()
            .push(password.is_some());
        self.timeouts_given.lock().unwrap().push(options.timeout);
        self.options_given.lock().unwrap().push(options);
        self.connects.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(self.connect_delay).await;
        assert!(!self.panic_on_connect, "scripted panic on connect");
        if self.refuse.load(Ordering::SeqCst) {
            return Err(CoreError::Connection("refused".into()));
        }
        if let Some(required) = self.required_password
            && password.as_ref().map(ExposeSecret::expose_secret) != Some(required)
        {
            return Err(CoreError::Authentication("wrong password".into()));
        }
        Ok(Arc::new(ScriptedDriver {
            names: self.names.clone(),
            details: self.details.clone(),
            panic_on_close: self.panic_on_close,
            closes: self.closes.clone(),
            sessions: self.sessions.clone(),
            session_delay: self.session_delay,
            tunnel: self.tunnel.as_ref().map(watch::Sender::subscribe),
        }))
    }
}

pub(super) struct Harness {
    pub(super) commands: Sender<Command>,
    pub(super) events: Receiver<Event>,
    core: JoinHandle<()>,
    pub(super) config_path: PathBuf,
    pub(super) secrets: Arc<InMemorySecretStore>,
    pub(super) connector: Arc<ScriptedConnector>,
    pub(super) initial: Vec<ConnectionSummary>,
    pub(super) _directory: Option<tempfile::TempDir>,
}

impl Harness {
    pub(super) async fn new() -> Self {
        Self::with_connector(ScriptedConnector::default()).await
    }

    pub(super) async fn with_connector(connector: ScriptedConnector) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("dbased").join("config.toml");
        let mut harness = Self::start(
            path,
            Arc::new(InMemorySecretStore::default()),
            Arc::new(connector),
        )
        .await;
        harness._directory = Some(directory);
        harness
    }

    pub(super) async fn start(
        config_path: PathBuf,
        secrets: Arc<InMemorySecretStore>,
        connector: Arc<ScriptedConnector>,
    ) -> Self {
        Self::start_sized(config_path, secrets, connector, 1024).await
    }

    pub(super) async fn start_sized(
        config_path: PathBuf,
        secrets: Arc<InMemorySecretStore>,
        connector: Arc<ScriptedConnector>,
        event_capacity: usize,
    ) -> Self {
        let secret_store = secrets.clone();
        Self::start_over(
            config_path,
            secrets,
            secret_store,
            connector,
            event_capacity,
        )
        .await
    }

    /// Like `start_sized`, with the Core reading and writing `secret_store` instead.
    pub(super) async fn start_over(
        config_path: PathBuf,
        secrets: Arc<InMemorySecretStore>,
        secret_store: Arc<dyn SecretStore>,
        connector: Arc<ScriptedConnector>,
        event_capacity: usize,
    ) -> Self {
        Self::launch(
            config_path,
            secrets,
            secret_store,
            connector,
            event_capacity,
            None,
        )
        .await
    }

    /// A Core that records into `history_directory`.
    pub(super) async fn start_recording(
        config_path: PathBuf,
        connector: Arc<ScriptedConnector>,
        history_directory: PathBuf,
    ) -> Self {
        let secrets = Arc::new(InMemorySecretStore::default());
        let history = Some(history_directory);
        Self::launch(
            config_path,
            secrets.clone(),
            secrets,
            connector,
            1024,
            history,
        )
        .await
    }

    async fn launch(
        config_path: PathBuf,
        secrets: Arc<InMemorySecretStore>,
        secret_store: Arc<dyn SecretStore>,
        connector: Arc<ScriptedConnector>,
        event_capacity: usize,
        history_directory: Option<PathBuf>,
    ) -> Self {
        let (ui, link) = bridge(256, event_capacity);
        let core = Core::new(CoreDependencies {
            connection_store: ConnectionStore::new(config_path.clone()),
            secret_store,
            connector: connector.clone(),
            session_store: None,
            history_directory,
            opened_directory: None,
            limits: Default::default(),
        });
        let core = tokio::spawn(core.run(link));
        let mut harness = Self {
            commands: ui.commands,
            events: ui.events,
            core,
            config_path,
            secrets,
            connector,
            initial: Vec::new(),
            _directory: None,
        };
        let Event::ConnectionsChanged { connections, .. } = harness.next_event().await else {
            panic!("the first event is the loaded connection list");
        };
        harness.initial = connections;
        harness
    }

    pub(super) async fn next_event(&self) -> Event {
        tokio::time::timeout(EVENT_TIMEOUT, self.events.recv())
            .await
            .expect("an event arrives in time")
            .expect("the event channel is open")
    }

    pub(super) async fn send(&self, command: Command) {
        self.commands.send(command).await.unwrap();
    }

    /// Events up to and including the terminal event of `request`.
    pub(super) async fn until_terminal(&self, request: RequestId) -> Vec<Event> {
        let mut seen = Vec::new();
        loop {
            let event = self.next_event().await;
            let done = terminal_request(&event) == Some(request);
            seen.push(event);
            if done {
                return seen;
            }
        }
    }

    pub(super) async fn request(&self, command: Command, request: RequestId) -> Vec<Event> {
        self.send(command).await;
        self.until_terminal(request).await
    }

    pub(super) async fn save(
        &self,
        request: u64,
        id: Option<ConnectionId>,
        name: &str,
    ) -> ConnectionId {
        let events = self
            .request(
                Command::SaveConnection {
                    request: RequestId(request),
                    id,
                    settings: settings(name),
                    password: PasswordUpdate::Keep,
                    ssh_secret: PasswordUpdate::Keep,
                    folder: None,
                },
                RequestId(request),
            )
            .await;
        match events.last() {
            Some(Event::ConnectionSaved { id, .. }) => *id,
            other => panic!("expected ConnectionSaved, got {other:?}"),
        }
    }

    pub(super) async fn connect(
        &self,
        request: u64,
        id: ConnectionId,
        password: PasswordSource,
    ) -> Event {
        let events = self
            .request(
                Command::Connect {
                    request: RequestId(request),
                    id,
                    password,
                    ssh_secret: PasswordSource::Saved,
                },
                RequestId(request),
            )
            .await;
        events.into_iter().last().unwrap()
    }

    /// Drops the command sender and waits for `Core::run` to return.
    pub(super) async fn shut_down(self) -> Vec<Event> {
        drop(self.commands);
        tokio::time::timeout(EVENT_TIMEOUT, self.core)
            .await
            .expect("the core stops after the channel closes")
            .unwrap();
        let mut rest = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            rest.push(event);
        }
        rest
    }
}

pub(super) fn settings(name: &str) -> ConnectionSettings {
    ConnectionSettings {
        name: name.to_owned(),
        endpoint: Endpoint::Server(ServerEndpoint {
            kind: ServerKind::Postgres,
            host: "localhost".to_owned(),
            port: 5432,
            user: "app".to_owned(),
            database: "app".to_owned(),
            tls: TlsMode::Disable,
            ca_file: None,
            ssh: None,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
        read_only: false,
    }
}

pub(super) fn terminal_request(event: &Event) -> Option<RequestId> {
    match event {
        Event::ConnectionSaved { request, .. }
        | Event::RequestCompleted { request }
        | Event::RequestFailed { request, .. }
        | Event::ChildrenLoaded { request, .. }
        | Event::ObjectNamesLoaded { request, .. }
        | Event::ColumnsLoaded { request, .. }
        | Event::DetailsLoaded { request, .. }
        | Event::HistoryLoaded { request, .. }
        | Event::SourceTableLoaded { request, .. }
        | Event::HistoryOverLimits { request, .. }
        | Event::ExecutionFinished { request, .. }
        | Event::ExportFinished { request, .. }
        | Event::RowsCopied { request, .. }
        | Event::RowsCounted { request, .. }
        | Event::ConnectionsFileRead { request, .. }
        | Event::ConnectionsImported { request, .. } => Some(*request),
        _ => None,
    }
}

pub(super) fn failed_kind(event: &Event) -> ErrorKind {
    match event {
        Event::RequestFailed { error, .. } => error.kind.clone(),
        other => panic!("expected RequestFailed, got {other:?}"),
    }
}
