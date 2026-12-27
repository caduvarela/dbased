//! A Core behind a bridge, driven the way the UI drives it.

use std::sync::Arc;
use std::time::Duration;

use dbased_commands::fake::contract::is_terminal;
use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, Event, PasswordUpdate, RequestId, UiLink, bridge,
};
use dbased_core::session::SessionStore;
use dbased_core::{
    ConnectionStore, Core, CoreDependencies, DefaultConnector, DriverConnector, InMemorySecretStore,
};
use tempfile::TempDir;
use tokio::task::JoinHandle;

const EVENT_TIMEOUT: Duration = Duration::from_secs(120);
const STOP_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Rig {
    pub link: UiLink,
    core: JoinHandle<()>,
    next_request: u64,
    _directory: Option<TempDir>,
}

impl Rig {
    pub async fn start() -> Self {
        Self::start_with(Arc::new(DefaultConnector)).await
    }

    pub async fn start_with(connector: Arc<dyn DriverConnector>) -> Self {
        Self::start_over(connector, None, None).await
    }

    /// A rig that saves the session under `root`.
    pub async fn start_with_session(root: &std::path::Path) -> Self {
        let (store, _) = dbased_core::session::open(root, true);
        Self::start_over(Arc::new(DefaultConnector), Some(store), None).await
    }

    /// A rig that keeps the history under `directory`.
    pub async fn start_with_history(directory: &std::path::Path) -> Self {
        let history = Some(directory.to_path_buf());
        Self::start_over(Arc::new(DefaultConnector), None, history).await
    }

    async fn start_over(
        connector: Arc<dyn DriverConnector>,
        session_store: Option<SessionStore>,
        history_directory: Option<std::path::PathBuf>,
    ) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let (link, core_link) = bridge(256, 1024);
        let core = Core::new(CoreDependencies {
            connection_store: ConnectionStore::new(directory.path().join("config.toml")),
            secret_store: Arc::new(InMemorySecretStore::default()),
            connector,
            session_store,
            history_directory,
            opened_directory: None,
            limits: Default::default(),
        });
        let rig = Self::from_parts(link, tokio::spawn(core.run(core_link)), Some(directory));
        rig.expect_connections_changed().await;
        rig
    }

    /// A rig over a service that is already running, such as the fake one.
    pub fn from_parts(link: UiLink, core: JoinHandle<()>, directory: Option<TempDir>) -> Self {
        Self {
            link,
            core,
            next_request: 100,
            _directory: directory,
        }
    }

    pub fn request_id(&mut self) -> RequestId {
        self.next_request += 1;
        RequestId(self.next_request)
    }

    pub async fn send(&self, command: Command) {
        self.link.commands.send(command).await.unwrap();
    }

    pub async fn next_event(&self) -> Event {
        tokio::time::timeout(EVENT_TIMEOUT, self.link.events.recv())
            .await
            .expect("an event arrives in time")
            .expect("the event channel is open")
    }

    pub async fn expect_connections_changed(&self) {
        let first = self.next_event().await;
        assert!(
            matches!(first, Event::ConnectionsChanged { .. }),
            "{first:?}"
        );
    }

    /// The events up to and including the first one that satisfies `done`.
    pub async fn until(&self, done: impl Fn(&Event) -> bool) -> Vec<Event> {
        let mut seen = Vec::new();
        loop {
            let event = self.next_event().await;
            let finished = done(&event);
            seen.push(event);
            if finished {
                return seen;
            }
        }
    }

    /// The events up to and including the terminal one of `request`.
    pub async fn until_terminal(&self, request: RequestId) -> Vec<Event> {
        self.until(|event| is_terminal(event, request)).await
    }

    pub async fn request(&self, command: Command, request: RequestId) -> Vec<Event> {
        self.send(command).await;
        self.until_terminal(request).await
    }

    /// Sends the command built for a fresh request id and returns the events up to its
    /// terminal one.
    pub async fn ask(&mut self, build: impl FnOnce(RequestId) -> Command) -> Vec<Event> {
        let request = self.request_id();
        self.request(build(request), request).await
    }

    /// Saves a connection and returns its id.
    pub async fn save(
        &mut self,
        settings: ConnectionSettings,
        password: PasswordUpdate,
    ) -> ConnectionId {
        let events = self
            .ask(|request| Command::SaveConnection {
                request,
                id: None,
                settings,
                password,
                ssh_secret: PasswordUpdate::Keep,
                folder: None,
            })
            .await;
        let Some(Event::ConnectionSaved { id, .. }) = events.last() else {
            panic!("the connection was not saved: {events:?}");
        };
        *id
    }

    /// Closes the channel, which stops the Core.
    pub async fn close(self) {
        let Self { link, core, .. } = self;
        drop(link);
        tokio::time::timeout(STOP_TIMEOUT, core)
            .await
            .expect("the Core stops once the channel closes")
            .unwrap();
    }
}
