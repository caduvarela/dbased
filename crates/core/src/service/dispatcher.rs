mod browse;
mod connections;
mod copy;
mod count;
mod layout;
mod limits;
mod metadata;
mod opening;
mod portions;
mod query_files;
mod reconnect;
mod share;
mod sort;
mod transaction;
mod tunnel;
mod update;
mod values;

use dbased_commands::CoreSentence;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use async_channel::{Receiver, Sender};
use dbased_commands::BrowseId;
use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, ConnectionState, ConnectionSummary, ErrorInfo,
    Event, ExecuteTarget, ExportFormat, FileEndpoint, FolderId, FolderSummary, HistoryProblem,
    Limits, Parameters, RequestId, ResultId, TabId,
};
use dbased_sql::split_statements;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio::task::{Id as TaskId, JoinError, JoinSet};
use tokio_util::sync::CancellationToken;

use self::browse::{BrowseCompletion, BrowseEntry, PendingOpen};
use self::connections::check_file;
use self::copy::RunningCopy;
use self::metadata::PendingChildren;
use self::opening::{Secrets, Sources, ssh_login};
use super::error_info::error_info;
use super::export::{ExportJob, PendingContext, run_export};
use super::history_task::{self, HistoryJob, HistoryMailbox, Recorder, RunContext, run_history};
use super::parameters::check_parameters;
use super::results::ResultStore;
use super::session_task::{SessionJob, run_session};
use super::tab::{
    PendingExecute, RunningSlot, TabHandle, TabMessage, dialect_of, new_tab, plan_statements,
};
use super::write_check::require_confirmation;
use super::{ConnectionStore, CoreDependencies, DriverConnector, SecretStore};
use crate::drivers::sqlite::create_database_file;
use crate::history::{HistoryStore, Retention};
use crate::opened_files::OpenedFiles;
use crate::session::SessionStore;
use crate::ssh::SshError;
use crate::{CoreError, Driver, SessionLimits};

/// What an `Export` asks for.
struct ExportOrder {
    connection: ConnectionId,
    tab: Option<TabId>,
    sql: String,
    path: PathBuf,
    format: ExportFormat,
    confirmed: bool,
    parameters: Parameters,
}

struct ConnectionEntry {
    settings: ConnectionSettings,
    folder: Option<FolderId>,
    password_saved: bool,
    ssh_secret_saved: bool,
    state: ConnectionState,
    driver: Option<Arc<dyn Driver>>,
    // @NOTE: executes that arrived while the connection was down or connecting; each one holds
    // its tab's running slot, so the tab already reports busy.
    waiting_executes: Vec<PendingExecute>,
    // @NOTE: explicit `Connect` requests that arrived while an attempt was running; they join it
    // and end with its result.
    joined_connects: Vec<RequestId>,
    // @NOTE: metadata asked for while an attempt was running, so expanding a disconnected
    // connection works; it loads once connected or fails with the attempt's error.
    waiting_children: Vec<PendingChildren>,
    /// The tunnel dropped and the user has not disconnected: what they ask for next reconnects.
    dropped: bool,
    waiting_commands: Vec<Command>,
    /// What a tunnelled connection was opened with, for the reconnect after a drop. Cleared
    /// by a disconnect, a save and a refused login.
    kept: Option<Secrets>,
    /// Abandons the running connect.
    attempt: CancellationToken,
    // @NOTE: a `Disconnect` that abandoned the attempt completes once the attempt has ended.
    abandoning: Vec<RequestId>,
}

impl ConnectionEntry {
    fn new(settings: ConnectionSettings, password_saved: bool) -> Self {
        Self {
            settings,
            folder: None,
            password_saved,
            ssh_secret_saved: false,
            state: ConnectionState::Disconnected,
            driver: None,
            waiting_executes: Vec::new(),
            joined_connects: Vec::new(),
            waiting_children: Vec::new(),
            dropped: false,
            waiting_commands: Vec::new(),
            kept: None,
            attempt: CancellationToken::new(),
            abandoning: Vec::new(),
        }
    }

    fn open_driver(&self) -> Result<Arc<dyn Driver>, CoreError> {
        self.driver
            .clone()
            .ok_or_else(|| CoreError::Connection(CoreSentence::NotOpen.english().to_owned()))
    }
}

/// What a spawned task serves, so a panic can still end its request (11.1: one terminal event).
enum TaskRole {
    Connect {
        id: ConnectionId,
        request: Option<RequestId>,
    },
    Close {
        request: Option<RequestId>,
    },
    /// A task that emits its own terminal event.
    Request(RequestId),
    /// The session or the history: runs until shutdown and answers its own jobs.
    Service,
    /// Emits its own terminal event and owns an entry in `exports`.
    Export(RequestId),
    Tab {
        tab: TabId,
        generation: u64,
        running: RunningSlot,
    },
    /// Emits no event itself: the dispatcher answers from the completion.
    Browse {
        request: RequestId,
        browse: BrowseId,
        generation: u64,
        applying: bool,
    },
}

/// What a spawned task hands back to the dispatcher. Tasks that only emit their own terminal
/// event return `Done`.
enum Completion {
    Connected {
        // @NOTE: `None` for the connect an execute starts on its own.
        request: Option<RequestId>,
        id: ConnectionId,
        /// What the attempt connected with, which a save may have replaced meanwhile.
        settings: Box<ConnectionSettings>,
        result: Result<(Arc<dyn Driver>, Secrets), CoreError>,
    },
    /// The tunnel of a connection's driver ended; it may have been closed on purpose.
    Lost {
        id: ConnectionId,
    },
    Closed {
        request: Option<RequestId>,
    },
    ExportEnded {
        request: RequestId,
    },
    Browse(BrowseCompletion),
    Done,
}

/// A running export (docs/PROJECT.md 3.1). `finished` resolves when its task ends, so a
/// disconnect can wait for the dedicated session to close before the pool does.
struct ExportEntry {
    connection: ConnectionId,
    token: CancellationToken,
    finished: oneshot::Receiver<()>,
}

/// One task owns all service state. It never awaits database I/O: anything slower than a map
/// lookup runs in `tasks` and reports back through a `Completion`.
// @NOTE: the exception is the config file and the secret store, which are awaited inline (off
// the thread, via `blocking`), so a keychain prompt can stall the dispatcher until it resolves.
pub(super) struct Dispatcher {
    store: Arc<ConnectionStore>,
    secrets: Arc<dyn SecretStore>,
    connector: Arc<dyn DriverConnector>,
    events: Sender<Event>,
    /// The numbers in force (docs/PROJECT.md Part 24), passed on to whatever starts next.
    limits: Limits,
    /// Taken at shutdown, which ends the session task once its jobs are done.
    session: Option<UnboundedSender<SessionJob>>,
    session_start: Option<(UnboundedReceiver<SessionJob>, Option<SessionStore>)>,
    /// Taken at shutdown; the history task ends once the tabs have dropped theirs too.
    history: Option<Recorder>,
    history_start: Option<(HistoryMailbox, HistoryStore)>,
    /// Without a directory the tabs record nothing.
    records_history: bool,
    connections: BTreeMap<ConnectionId, ConnectionEntry>,
    folders: Vec<FolderSummary>,
    // @NOTE: the display order, as last read from the config file.
    order: Vec<ConnectionId>,
    tabs: HashMap<TabId, TabHandle>,
    exports: HashMap<RequestId, ExportEntry>,
    results: ResultStore,
    /// The copies the system's applications were handed.
    opened: Arc<OpenedFiles>,
    updates: update::Updates,
    /// The copy that a newer one or `CancelCopy` stops.
    copying: Option<RunningCopy>,
    browses: HashMap<BrowseId, BrowseEntry>,
    opening: HashMap<BrowseId, PendingOpen>,
    /// Stops the query a browse is reading with.
    browse_stops: HashMap<BrowseId, CancellationToken>,
    tasks: JoinSet<Completion>,
    roles: HashMap<TaskId, TaskRole>,
    next_generation: u64,
    shutting_down: bool,
    /// Ends the tasks that only wait for something to happen.
    stopping: CancellationToken,
}

impl Dispatcher {
    pub(super) fn new(dependencies: CoreDependencies, events: Sender<Event>) -> Self {
        let (session, jobs) = unbounded_channel();
        let (history, mailbox) = history_task::channel();
        let records_history = dependencies.history_directory.is_some();
        let history_store = HistoryStore::new(dependencies.history_directory)
            .with_retention(Retention::from(&dependencies.limits));
        Self {
            store: Arc::new(dependencies.connection_store),
            secrets: dependencies.secret_store,
            connector: dependencies.connector,
            events,
            limits: dependencies.limits,
            session: Some(session),
            session_start: Some((jobs, dependencies.session_store)),
            history: Some(history),
            history_start: Some((mailbox, history_store)),
            records_history,
            connections: BTreeMap::new(),
            folders: Vec::new(),
            order: Vec::new(),
            tabs: HashMap::new(),
            exports: HashMap::new(),
            results: ResultStore::default(),
            opened: Arc::new(OpenedFiles::new(dependencies.opened_directory)),
            updates: update::Updates::default(),
            copying: None,
            browses: HashMap::new(),
            opening: HashMap::new(),
            browse_stops: HashMap::new(),
            tasks: JoinSet::new(),
            roles: HashMap::new(),
            next_generation: 0,
            shutting_down: false,
            stopping: CancellationToken::new(),
        }
    }

    pub(super) async fn run(mut self, commands: Receiver<Command>) {
        self.start_session_task();
        self.start_history_task();
        self.load_connections().await;
        self.remove_leftover_copies();
        self.remove_stale_sockets();
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Ok(command) => self.handle(command).await,
                    Err(_) => break,
                },
                Some(joined) = self.tasks.join_next_with_id() => self.complete(joined).await,
            }
        }
        self.shut_down().await;
    }

    fn start_session_task(&mut self) {
        let Some((jobs, session)) = self.session_start.take() else {
            return;
        };
        let task = run_session(jobs, session, self.store.clone(), self.events.clone());
        self.spawn_task(TaskRole::Service, async move {
            task.await;
            Completion::Done
        });
    }

    fn start_history_task(&mut self) {
        let Some((mailbox, store)) = self.history_start.take() else {
            return;
        };
        let task = run_history(mailbox, store, self.store.clone(), self.events.clone());
        self.spawn_task(TaskRole::Service, async move {
            task.await;
            Completion::Done
        });
    }

    async fn send_to_history(&self, request: RequestId, job: HistoryJob) {
        // @NOTE: the dispatcher never waits for room.
        let sent = self
            .history
            .as_ref()
            .is_some_and(|history| history.send(job));
        if !sent {
            let error = CoreError::HistoryStorage {
                problem: HistoryProblem::Busy,
                context: "the history is busy".to_owned(),
            };
            self.fail(request, &error).await;
        }
    }

    async fn send_to_session(&self, request: RequestId, job: SessionJob) {
        let sent = self.session.as_ref().map(|session| session.send(job));
        if !matches!(sent, Some(Ok(()))) {
            let error = CoreError::Internal("the session task stopped".into());
            self.fail(request, &error).await;
        }
    }

    // @NOTE: not waited for; a slow cache directory must not delay the first command.
    fn remove_leftover_copies(&mut self) {
        let opened = self.opened.clone();
        let task = async move {
            let removed = blocking(move || {
                opened.remove_leftovers(std::time::SystemTime::now());
                Ok(())
            });
            removed.await.ok();
            Completion::Done
        };
        self.spawn_task(TaskRole::Service, task);
    }

    fn remove_stale_sockets(&mut self) {
        let task = async move {
            let variables = std::env::vars_os()
                .filter_map(|(name, value)| {
                    Some((name.into_string().ok()?, value.into_string().ok()?))
                })
                .collect();
            crate::ssh::remove_stale_sockets(&variables).await;
            Completion::Done
        };
        self.spawn_task(TaskRole::Service, task);
    }

    async fn load_connections(&mut self) {
        let store = self.store.clone();
        let loaded = blocking(move || {
            // @NOTE: a failure leaves the old file, which the UI still reads.
            store.migrate_theme().ok();
            store.load()
        })
        .await;
        match loaded {
            Ok(snapshot) => {
                for connection in &snapshot.connections {
                    let mut entry = ConnectionEntry::new(
                        connection.settings.clone(),
                        connection.password_saved,
                    );
                    entry.ssh_secret_saved = connection.ssh_secret_saved;
                    self.connections.insert(connection.id, entry);
                }
                self.adopt(&snapshot);
            }
            Err(error) => {
                self.emit(Event::Error {
                    error: error_info(&error),
                })
                .await;
            }
        }
        self.emit_connections_changed().await;
    }

    async fn handle(&mut self, command: Command) {
        self.drop_lost_connections().await;
        self.drop_waiting(&command).await;
        let Some(command) = self.hold_for_reconnect(command).await else {
            return;
        };
        match command {
            Command::SaveConnection {
                request,
                id,
                settings,
                password,
                ssh_secret,
                folder,
            } => {
                let secrets = (password, ssh_secret);
                self.save_connection(request, id, settings, secrets, folder)
                    .await;
            }
            Command::DeleteConnection { request, id } => self.delete_connection(request, id).await,
            Command::TestConnection {
                request,
                id,
                settings,
                password,
                ssh_secret,
            } => {
                let sources = Sources {
                    password,
                    ssh: ssh_secret,
                };
                self.test_connection(request, id, settings, sources);
            }
            Command::Connect {
                request,
                id,
                password,
                ssh_secret,
            } => {
                let sources = Sources {
                    password,
                    ssh: ssh_secret,
                };
                self.connect(request, id, sources).await;
            }
            Command::TrustHostKey { request, key } => self.trust_host_key(request, key).await,
            Command::ForgetHostKey { request, key } => self.forget_host_key(request, key).await,
            Command::Disconnect { request, id } => self.disconnect(request, id).await,
            Command::LoadChildren {
                request,
                connection,
                node,
            } => self.load_children(request, connection, node).await,
            Command::LoadObjectNames {
                request,
                connection,
            } => self.load_object_names(request, connection).await,
            Command::LoadColumns {
                request,
                connection,
                tables,
            } => self.load_columns(request, connection, tables).await,
            Command::LoadDetails {
                request,
                connection,
                object,
                section,
            } => {
                self.load_details(request, connection, object, section)
                    .await;
            }
            Command::OpenTab { tab, connection } => self.open_tab(tab, connection).await,
            Command::CloseTab { tab } => self.close_tab(tab).await,
            Command::Execute {
                request,
                tab,
                script,
                target,
                confirmed,
                parameters,
            } => {
                self.execute(request, tab, script, target, confirmed, parameters)
                    .await;
            }
            Command::SetPortionRows { tab, rows } => self.set_portion_rows(tab, rows),
            Command::SetTransactionMode { tab, mode } => {
                self.set_transaction_mode(tab, mode).await;
            }
            Command::EndTransaction { request, tab, end } => {
                self.end_transaction(request, tab, end).await;
            }
            Command::AllowImplicitCommit { tab, statements } => {
                self.allow_implicit_commit(tab, statements).await;
            }
            Command::Cancel { tab, request } => self.cancel(tab, request).await,
            Command::GiveUpCancel { tab, request } => self.give_up_cancel(tab, request),
            Command::Export {
                request,
                connection,
                tab,
                sql,
                path,
                format,
                confirmed,
                parameters,
            } => {
                let export = ExportOrder {
                    connection,
                    tab,
                    sql,
                    path,
                    format,
                    confirmed,
                    parameters,
                };
                self.export(request, export).await;
            }
            Command::ExportBrowse { request, .. } => {
                self.not_implemented(request, "exporting a table").await;
            }
            Command::LoadColumnOrigins { request, .. } => {
                self.not_implemented(request, "the origin of columns").await;
            }
            Command::ExportConnections {
                request,
                path,
                folders,
                connections,
            } => self.export_connections(request, path, folders, connections),
            Command::ReadConnectionsFile { request, path } => {
                self.read_connections_file(request, path);
            }
            Command::ImportConnections {
                request,
                path,
                plan,
                actions,
            } => {
                self.import_connections(request, path, plan, actions).await;
            }
            Command::CheckForUpdate { request } => self.check_for_update(request),
            Command::DownloadUpdate { request } => self.download_update(request),
            Command::CancelUpdate { request } => self.cancel_update(request),
            Command::InstallUpdate { request } => self.install_update(request),
            Command::CancelBrowse { .. } => {}
            Command::CancelExport { request } => {
                if let Some(entry) = self.exports.get(&request) {
                    entry.token.cancel();
                }
            }
            Command::CountRows { request, target } => self.count_rows(request, target).await,
            Command::CancelCount { request } => self.cancel_count(request),
            Command::LoadSourceTable { request, result } => {
                self.load_source_table(request, result).await;
            }
            Command::FetchRows {
                result,
                start,
                count,
                whole,
            } => self.fetch_rows(result, start, count, whole).await,
            Command::FetchValue {
                request,
                result,
                row,
                column,
                limit,
            } => {
                self.fetch_value(request, result, (row, column), limit)
                    .await;
            }
            Command::SaveValue {
                request,
                source,
                target,
            } => self.save_value(request, source, target).await,
            Command::SaveQuery {
                request,
                target,
                text,
            } => self.save_query(request, target, text),
            Command::RenameQueryFile {
                request,
                file,
                name,
            } => self.rename_query_file(request, file, name),
            Command::LoadMore {
                request,
                tab,
                result,
                rows,
            } => self.load_more(request, tab, result, rows).await,
            Command::ReleaseResult { result } => self.release_result(result),
            Command::CopyRows {
                request,
                result,
                selection,
                format,
            } => self.copy_rows(request, result, selection, format).await,
            Command::CancelCopy { request } => self.cancel_copy(request),
            Command::CreateDatabaseFile { request, path } => {
                self.create_database(request, path);
            }
            Command::OpenBrowse {
                request,
                browse,
                connection,
                table,
                filter,
            } => {
                // @TODO: step K1 (docs/PROJECT.md 33.8). Refused, so that no filter is ignored.
                if filter.is_some() {
                    self.not_implemented(request, "a filtered table").await;
                    return;
                }
                self.open_browse(request, browse, connection, table).await;
            }
            Command::BrowseMore { request, browse } => self.browse_more(request, browse).await,
            Command::SortBrowse {
                request,
                browse,
                sort,
            } => self.sort_browse(request, browse, sort).await,
            Command::SortResult {
                request,
                result,
                sort,
            } => self.sort_result(request, result, sort).await,
            Command::CloseBrowse { browse } => self.close_browse(browse),
            Command::PreviewChanges {
                request,
                browse,
                changes,
            } => self.preview_changes(request, browse, changes).await,
            Command::ApplyChanges {
                request,
                browse,
                changes,
                confirmed,
            } => {
                self.apply_changes(request, browse, changes, confirmed)
                    .await;
            }
            Command::SaveFolder { request, id, name } => {
                self.arrange(request, move |store| store.save_folder(id, &name))
                    .await;
            }
            Command::DeleteFolder { request, id } => {
                self.arrange(request, move |store| store.delete_folder(id))
                    .await;
            }
            Command::MoveFolder {
                request,
                id,
                before,
            } => {
                self.arrange(request, move |store| store.move_folder(id, before))
                    .await;
            }
            Command::MoveConnection {
                request,
                id,
                folder,
                before,
            } => {
                self.arrange(request, move |store| {
                    store.move_connection(id, folder, before)
                })
                .await;
            }
            Command::SetLimits { request, changes } => self.set_limits(request, changes).await,
            Command::CountHistoryOverLimits { request, limits } => {
                self.count_history_over(request, limits).await;
            }
            Command::SaveSetting {
                request,
                table,
                key,
                value,
            } => self.save_setting(request, table, key, value).await,
            Command::SaveSession {
                request,
                layout,
                texts,
            } => {
                let job = SessionJob::Save {
                    request,
                    layout,
                    texts,
                };
                self.send_to_session(request, job).await;
            }
            Command::SetSessionSaving { request, enabled } => {
                let job = SessionJob::SetSaving { request, enabled };
                self.send_to_session(request, job).await;
            }
            Command::SearchHistory { request, query } => {
                let job = HistoryJob::Search { request, query };
                self.send_to_history(request, job).await;
            }
            Command::DeleteHistoryEntry { request, id } => {
                let job = HistoryJob::Delete { request, id };
                self.send_to_history(request, job).await;
            }
            Command::ClearHistory { request } => {
                let job = HistoryJob::Clear { request };
                self.send_to_history(request, job).await;
            }
            Command::SetHistoryKeeping { request, enabled } => {
                let job = HistoryJob::SetKeeping { request, enabled };
                self.send_to_history(request, job).await;
            }
        }
    }

    fn spawn_task(
        &mut self,
        role: TaskRole,
        task: impl Future<Output = Completion> + Send + 'static,
    ) {
        let handle = self.tasks.spawn(task);
        self.roles.insert(handle.id(), role);
    }

    async fn emit(&self, event: Event) {
        // @NOTE: a closed event channel means the UI is gone; the shutdown path handles the rest.
        self.events.send(event).await.ok();
    }

    async fn fail(&self, request: RequestId, error: &CoreError) {
        self.fail_with(request, error_info(error)).await;
    }

    async fn not_implemented(&self, request: RequestId, what: &'static str) {
        self.fail(request, &CoreError::NotImplemented(what)).await;
    }

    async fn fail_with(&self, request: RequestId, error: ErrorInfo) {
        self.emit(Event::RequestFailed { request, error }).await;
    }

    /// Commands without a request id (`OpenTab`, `FetchRows`) report problems here.
    async fn report(&self, error: &CoreError) {
        self.emit(Event::Error {
            error: error_info(error),
        })
        .await;
    }

    async fn emit_connections_changed(&self) {
        let listed = self
            .order
            .iter()
            .filter(|id| self.connections.contains_key(id));
        let unlisted = self
            .connections
            .keys()
            .filter(|id| !self.order.contains(id));
        let connections = listed
            .chain(unlisted)
            .filter_map(|id| {
                let entry = self.connections.get(id)?;
                Some(ConnectionSummary {
                    id: *id,
                    settings: entry.settings.clone(),
                    password_saved: entry.password_saved,
                    ssh_secret_saved: entry.ssh_secret_saved,
                    state: entry.state,
                    folder: entry.folder,
                })
            })
            .collect();
        let folders = self.folders.clone();
        self.emit(Event::ConnectionsChanged {
            folders,
            connections,
        })
        .await;
    }

    /// Waits for the tabs first: cancels use the pool, so it must outlive every session (11.2).
    fn spawn_close(
        &mut self,
        driver: Option<Arc<dyn Driver>>,
        request: Option<RequestId>,
        tabs_released: Vec<oneshot::Receiver<()>>,
    ) {
        let task = async move {
            futures_util::future::join_all(tabs_released).await;
            if let Some(driver) = driver {
                driver.close().await;
            }
            Completion::Closed { request }
        };
        self.spawn_task(TaskRole::Close { request }, task);
    }

    /// Cancels what is running and asks every tab of the connection to close its session.
    fn release_sessions(&mut self, connection: ConnectionId) -> Vec<oneshot::Receiver<()>> {
        let mut released = self.cancel_exports_of(connection);
        for handle in self
            .tabs
            .values()
            .filter(|tab| tab.connection == connection)
        {
            handle.running.cancel_current();
        }
        released.extend(self.ask_to_release(connection));
        released
    }

    /// Asks every tab of the connection to close its session, after what it is doing.
    fn ask_to_release(&self, connection: ConnectionId) -> Vec<oneshot::Receiver<()>> {
        let mut released = Vec::new();
        for handle in self
            .tabs
            .values()
            .filter(|tab| tab.connection == connection)
        {
            let (done, acknowledged) = oneshot::channel();
            if handle
                .messages
                .send(TabMessage::ReleaseSession { done })
                .is_ok()
            {
                released.push(acknowledged);
            }
        }
        released
    }

    /// Cancels the connection's exports and hands back what resolves when they have ended.
    fn cancel_exports_of(&mut self, connection: ConnectionId) -> Vec<oneshot::Receiver<()>> {
        let requests: Vec<RequestId> = self
            .exports
            .iter()
            .filter(|(_, entry)| entry.connection == connection)
            .map(|(request, _)| *request)
            .collect();
        requests
            .into_iter()
            .filter_map(|request| self.exports.remove(&request))
            .map(|entry| {
                entry.token.cancel();
                entry.finished
            })
            .collect()
    }

    fn close_tabs_of(&mut self, connection: ConnectionId) -> Vec<oneshot::Receiver<()>> {
        let tab_ids: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|(_, handle)| handle.connection == connection)
            .map(|(tab, _)| *tab)
            .collect();
        let handles: Vec<TabHandle> = tab_ids
            .iter()
            .filter_map(|tab| self.tabs.remove(tab))
            .collect();
        handles
            .into_iter()
            .map(|handle| self.close_handle(handle))
            .collect()
    }

    /// Cancels and asks the actor to close (it emits `TabClosed`). The actor's task lives in
    /// `tasks`, so shutdown waits for it.
    fn close_handle(&self, handle: TabHandle) -> oneshot::Receiver<()> {
        handle.running.cancel_current();
        let (done, acknowledged) = oneshot::channel();
        handle.messages.send(TabMessage::Close { done }).ok();
        acknowledged
    }

    async fn open_tab(&mut self, tab: TabId, connection: ConnectionId) {
        if !self.connections.contains_key(&connection) {
            self.report(&CoreError::UnknownConnection).await;
            return;
        }
        if self.tabs.contains_key(&tab) {
            self.report(&CoreError::Internal("the tab is already open".into()))
                .await;
            return;
        }
        self.next_generation += 1;
        let generation = self.next_generation;
        let (handle, actor) = new_tab(
            tab,
            generation,
            connection,
            self.events.clone(),
            self.results.clone(),
            self.history.clone().filter(|_| self.records_history),
        );
        let role = TaskRole::Tab {
            tab,
            generation,
            running: handle.running.clone(),
        };
        self.spawn_task(role, async move {
            actor.await;
            Completion::Done
        });
        self.tabs.insert(tab, handle);
    }

    async fn close_tab(&mut self, tab: TabId) {
        let Some(handle) = self.tabs.remove(&tab) else {
            self.report(&CoreError::UnknownTab).await;
            return;
        };
        let waiting = self
            .connections
            .get_mut(&handle.connection)
            .map(|entry| take_waiting_of(entry, tab))
            .unwrap_or_default();
        for pending in waiting {
            self.fail(pending.request, &CoreError::UnknownTab).await;
        }
        self.close_handle(handle);
    }

    async fn execute(
        &mut self,
        request: RequestId,
        tab: TabId,
        script: String,
        target: ExecuteTarget,
        confirmed: bool,
        parameters: Parameters,
    ) {
        if let Err(error) = self
            .try_execute(request, tab, script, target, confirmed, parameters)
            .await
        {
            self.fail(request, &error).await;
        }
    }

    async fn try_execute(
        &mut self,
        request: RequestId,
        tab: TabId,
        script: String,
        target: ExecuteTarget,
        confirmed: bool,
        parameters: Parameters,
    ) -> Result<(), CoreError> {
        let handle = self.tabs.get(&tab).ok_or(CoreError::UnknownTab)?;
        let connection = handle.connection;
        let entry = self
            .connections
            .get_mut(&connection)
            .ok_or(CoreError::UnknownConnection)?;
        let dialect = dialect_of(entry.settings.kind());
        // @NOTE: planned before the slot is claimed or any connect starts, so an empty script
        // or a bad selection costs nothing.
        let plan = plan_statements(&script, target, dialect)?;
        // @NOTE: before the slot is claimed or anything connects, so a refusal changes nothing.
        let statements = plan
            .iter()
            .map(|span| script.get(span.start..span.end).unwrap_or_default());
        require_confirmation(&entry.settings, confirmed, statements.clone())?;
        check_parameters(&parameters, dialect, statements)?;
        let mode = handle.mode.unwrap_or(entry.settings.transaction_mode);
        let portion = portions::portion(&self.limits, handle.portion_rows);
        let context = RunContext::new(connection, &entry.settings, &script, target, &plan)
            .with_parameters(&parameters, &script, dialect);
        let token = CancellationToken::new();
        let cancel_wait = self.limits.cancel_wait();
        handle.running.begin(request, token.clone(), cancel_wait)?;
        let allowed_commit = self
            .tabs
            .get_mut(&tab)
            .and_then(|handle| handle.allowed_commit.take());
        let pending = PendingExecute {
            mode,
            allowed_commit,
            limits: SessionLimits::from(&self.limits),
            idle: self.limits.idle_time(),
            portion,
            request,
            tab,
            script,
            plan,
            dialect,
            token,
            context,
            parameters: Arc::new(parameters),
        };
        let connected = match (&entry.driver, entry.state) {
            (Some(driver), ConnectionState::Connected) => Some(driver.clone()),
            _ => None,
        };
        let Some(driver) = connected else {
            let must_connect = entry.state == ConnectionState::Disconnected;
            entry.waiting_executes.push(pending);
            if must_connect {
                // @NOTE: the Connecting state is visible to the UI, so this is not hidden magic.
                self.begin_connect(connection, None, Sources::saved()).await;
            }
            return Ok(());
        };
        self.forward(pending, driver).await;
        Ok(())
    }

    /// A request still waiting for its connection never reached the tab actor, so the
    /// dispatcher ends it. Cancelling before the start ends like cancelling at statement 0.
    async fn cancel(&mut self, tab: TabId, request: RequestId) {
        let Some(handle) = self.tabs.get(&tab) else {
            return;
        };
        let waiting = self
            .connections
            .get_mut(&handle.connection)
            .and_then(|entry| take_waiting_request(entry, tab, request));
        let Some(pending) = waiting else {
            handle.running.cancel(request);
            return;
        };
        handle.running.finish();
        for event in pending.cancelled_events() {
            self.emit(event).await;
        }
    }

    fn give_up_cancel(&self, tab: TabId, request: RequestId) {
        if let Some(handle) = self.tabs.get(&tab) {
            handle.running.give_up(request);
        }
    }

    async fn forward(&self, pending: PendingExecute, driver: Arc<dyn Driver>) {
        let request = pending.request;
        let Some(handle) = self.tabs.get(&pending.tab) else {
            self.fail(request, &CoreError::UnknownTab).await;
            return;
        };
        let message = TabMessage::Execute {
            job: pending,
            driver,
        };
        if handle.messages.send(message).is_err() {
            handle.running.finish();
            let error = CoreError::Internal("the tab stopped".into());
            self.fail(request, &error).await;
        }
    }

    async fn fail_waiting(&self, waiting: Vec<PendingExecute>, error: &ErrorInfo) {
        for pending in waiting {
            if let Some(handle) = self.tabs.get(&pending.tab) {
                handle.running.finish();
            }
            self.fail_with(pending.request, error.clone()).await;
        }
    }

    async fn fetch_rows(&self, result: ResultId, start: u64, count: u32, whole: bool) {
        let cut = (!whole).then(|| self.limits.cell_bytes());
        match self.results.window(result, start, count, cut) {
            Ok(Some(rows)) => {
                self.emit(Event::RowsWindow {
                    result,
                    start,
                    rows,
                    whole,
                })
                .await;
            }
            // @NOTE: released while the fetch was in flight; the UI no longer wants it.
            Ok(None) => {}
            Err(error) => self.report(&error).await,
        }
    }

    fn test_connection(
        &mut self,
        request: RequestId,
        id: Option<ConnectionId>,
        settings: ConnectionSettings,
        sources: Sources,
    ) {
        let saved = self.saved_secrets_of(id, &settings);
        let opening = self.opening(settings, saved);
        let events = self.events.clone();
        let task = async move {
            let outcome = async {
                let (driver, _) = opening.open(sources).await?;
                driver.close().await;
                Ok::<(), CoreError>(())
            }
            .await;
            events.send(terminal_event(request, outcome)).await.ok();
            Completion::Done
        };
        self.spawn_task(TaskRole::Request(request), task);
    }

    async fn connect(&mut self, request: RequestId, id: ConnectionId, sources: Sources) {
        let Some(entry) = self.connections.get_mut(&id) else {
            self.fail(request, &CoreError::UnknownConnection).await;
            return;
        };
        match entry.state {
            ConnectionState::Connected => {
                self.emit(Event::RequestCompleted { request }).await;
                return;
            }
            ConnectionState::Connecting => {
                entry.joined_connects.push(request);
                return;
            }
            ConnectionState::Disconnected => {}
        }
        self.begin_connect(id, Some(request), sources).await;
    }

    async fn begin_connect(
        &mut self,
        id: ConnectionId,
        request: Option<RequestId>,
        sources: Sources,
    ) {
        let Some(entry) = self.connections.get(&id) else {
            return;
        };
        let settings = entry.settings.clone();
        let sources = sources.or_kept(entry.kept.as_ref());
        let saved = self.saved_secrets_of(Some(id), &settings);
        let opening = self.opening(settings.clone(), saved);
        let Some(entry) = self.connections.get_mut(&id) else {
            return;
        };
        entry.state = ConnectionState::Connecting;
        entry.attempt = CancellationToken::new();
        let attempt = entry.attempt.clone();
        self.emit(Event::ConnectionStateChanged {
            id,
            state: ConnectionState::Connecting,
        })
        .await;

        let task = async move {
            let result = tokio::select! {
                () = attempt.cancelled() => Err(abandoned_attempt()),
                result = opening.open(sources) => result,
            };
            Completion::Connected {
                request,
                id,
                settings: Box::new(settings),
                result,
            }
        };
        self.spawn_task(TaskRole::Connect { id, request }, task);
    }

    async fn disconnect(&mut self, request: RequestId, id: ConnectionId) {
        let Some(entry) = self.connections.get_mut(&id) else {
            self.fail(request, &CoreError::UnknownConnection).await;
            return;
        };
        entry.kept = None;
        entry.dropped = false;
        if entry.state == ConnectionState::Connecting {
            entry.attempt.cancel();
            entry.abandoning.push(request);
            return;
        }
        if entry.driver.is_none() {
            self.emit(Event::RequestCompleted { request }).await;
            return;
        }
        self.close_connection(id, Some(request)).await;
    }

    /// Releases every session of an open connection, then closes its driver.
    async fn close_connection(&mut self, id: ConnectionId, request: Option<RequestId>) {
        if self
            .connections
            .get(&id)
            .is_none_or(|entry| entry.driver.is_none())
        {
            return;
        }
        let released = self.release_sessions(id);
        self.drop_driver(id, request, released).await;
    }

    /// Like `close_connection`, for a driver that leads nowhere: what runs is left to fail.
    async fn release_lost_connection(&mut self, id: ConnectionId) {
        let released = self.ask_to_release(id);
        self.drop_driver(id, None, released).await;
        if let Some(entry) = self.connections.get_mut(&id) {
            entry.dropped = true;
        }
    }

    async fn drop_driver(
        &mut self,
        id: ConnectionId,
        request: Option<RequestId>,
        mut released: Vec<oneshot::Receiver<()>>,
    ) {
        let Some(entry) = self.connections.get_mut(&id) else {
            return;
        };
        let Some(driver) = entry.driver.take() else {
            return;
        };
        entry.state = ConnectionState::Disconnected;
        self.stop_browses_of(id);
        released.extend(self.apply_waiters_of(id));
        self.emit(Event::ConnectionStateChanged {
            id,
            state: ConnectionState::Disconnected,
        })
        .await;
        self.spawn_close(Some(driver), request, released);
    }

    fn create_database(&mut self, request: RequestId, path: PathBuf) {
        let events = self.events.clone();
        let task = async move {
            let file = FileEndpoint { path };
            let outcome = match check_file(&file) {
                Ok(()) => blocking(move || create_database_file(&file.path)).await,
                Err(error) => Err(error),
            };
            events.send(terminal_event(request, outcome)).await.ok();
            Completion::Done
        };
        self.spawn_task(TaskRole::Request(request), task);
    }

    async fn export(&mut self, request: RequestId, export: ExportOrder) {
        let ExportOrder {
            connection,
            tab,
            sql,
            path,
            format,
            confirmed,
            parameters,
        } = export;
        if self.exports.contains_key(&request) {
            let error = CoreError::Internal("the export request id is already running".into());
            self.fail(request, &error).await;
            return;
        }
        let Some(entry) = self.connections.get(&connection) else {
            self.fail(request, &CoreError::UnknownConnection).await;
            return;
        };
        let statements = split_statements(&sql, dialect_of(entry.settings.kind()));
        let texts = statements.iter().map(|statement| statement.text(&sql));
        let dialect = dialect_of(entry.settings.kind());
        let checked = require_confirmation(&entry.settings, confirmed, texts.clone())
            .and_then(|()| check_parameters(&parameters, dialect, texts));
        if let Err(error) = checked {
            self.fail(request, &error).await;
            return;
        }
        let driver = match entry.open_driver() {
            Ok(driver) => driver,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        let kind = entry.settings.kind();
        let token = CancellationToken::new();
        let asked = tab.map(|tab| self.ask_context(tab, connection, &token));
        let context = match asked.transpose() {
            Ok(context) => context,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        let (done, finished) = oneshot::channel();
        self.exports.insert(
            request,
            ExportEntry {
                connection,
                token: token.clone(),
                finished,
            },
        );
        let job = ExportJob {
            request,
            sql,
            path,
            format,
            kind,
            dialect,
            context,
            parameters,
            token,
            events: self.events.clone(),
        };
        let events = self.events.clone();
        self.spawn_task(TaskRole::Export(request), async move {
            let terminal = run_export(driver, job).await;
            events.send(terminal).await.ok();
            done.send(()).ok();
            Completion::ExportEnded { request }
        });
    }

    /// Asks the tab's actor what its session holds; the export waits for the answer. `stop`
    /// is the asker's cancel, which also cancels a drain the answer has to wait for.
    fn ask_context(
        &self,
        tab: TabId,
        connection: ConnectionId,
        stop: &CancellationToken,
    ) -> Result<PendingContext, CoreError> {
        let handle = self
            .tabs
            .get(&tab)
            .filter(|handle| handle.connection == connection)
            .ok_or(CoreError::UnknownTab)?;
        let (done, answer) = oneshot::channel();
        handle
            .messages
            .send(TabMessage::ReadContext {
                stop: stop.clone(),
                done,
            })
            .map_err(|_| CoreError::Internal("the tab stopped".into()))?;
        Ok(answer)
    }

    async fn complete(&mut self, joined: Result<(TaskId, Completion), JoinError>) {
        let completion = match joined {
            Ok((task, completion)) => {
                self.roles.remove(&task);
                completion
            }
            Err(error) => {
                let role = self.roles.remove(&error.id());
                self.task_failed(role).await;
                return;
            }
        };
        match completion {
            Completion::Done => {}
            Completion::ExportEnded { request } => {
                self.exports.remove(&request);
            }
            Completion::Closed { request } => self.complete_closed(request).await,
            Completion::Browse(done) => self.complete_browse(done).await,
            Completion::Lost { id } => self.drop_lost_connection(id).await,
            Completion::Connected {
                request,
                id,
                settings,
                result,
            } => {
                let result = self.still_wanted(id, &settings, result).await;
                self.finish_connect(request, id, result).await;
            }
        }
    }

    /// Refuses a driver opened with settings that no longer say where the connection leads.
    async fn still_wanted(
        &self,
        id: ConnectionId,
        used: &ConnectionSettings,
        result: Result<(Arc<dyn Driver>, Secrets), CoreError>,
    ) -> Result<(Arc<dyn Driver>, Secrets), CoreError> {
        let entry = self.connections.get(&id);
        let replaced = entry.is_some_and(|entry| !entry.settings.same_connection(used));
        // @NOTE: the attempt may have succeeded just before it was abandoned.
        let abandoned = entry.is_some_and(|entry| entry.attempt.is_cancelled());
        match result {
            Ok((driver, _)) if replaced => {
                driver.close().await;
                Err(CoreError::Connection(
                    CoreSentence::SettingsChanged.english().to_owned(),
                ))
            }
            Ok((driver, _)) if abandoned => {
                driver.close().await;
                Err(abandoned_attempt())
            }
            other => other,
        }
    }

    async fn complete_closed(&self, request: Option<RequestId>) {
        if let Some(request) = request {
            self.emit(Event::RequestCompleted { request }).await;
        }
    }

    /// A panicked task still owes its request a terminal event and its state a clean-up.
    async fn task_failed(&mut self, role: Option<TaskRole>) {
        let error = CoreError::Internal("a background task panicked".into());
        match role {
            // @NOTE: a later job finds the channel closed and fails there.
            None | Some(TaskRole::Service) => {}
            Some(TaskRole::Connect { id, request }) => {
                self.finish_connect(request, id, Err(error)).await;
            }
            // @NOTE: the pool may be left open; completing the request keeps the UI unstuck.
            Some(TaskRole::Close { request }) => self.complete_closed(request).await,
            Some(TaskRole::Request(request)) => self.fail(request, &error).await,
            Some(TaskRole::Export(request)) => {
                self.exports.remove(&request);
                self.fail(request, &error).await;
            }
            Some(TaskRole::Tab {
                tab,
                generation,
                running,
            }) => self.tab_died(tab, generation, &running, &error).await,
            Some(TaskRole::Browse {
                request,
                browse,
                generation,
                applying,
            }) => {
                self.browse_task_failed(request, browse, generation, applying)
                    .await;
            }
        }
    }

    async fn tab_died(
        &mut self,
        tab: TabId,
        generation: u64,
        running: &RunningSlot,
        error: &CoreError,
    ) {
        let still_listed = self
            .tabs
            .get(&tab)
            .is_some_and(|handle| handle.generation == generation);
        let removed = if still_listed {
            self.tabs.remove(&tab)
        } else {
            None
        };
        let waiting = removed
            .and_then(|handle| self.connections.get_mut(&handle.connection))
            .map(|entry| take_waiting_of(entry, tab))
            .unwrap_or_default();
        let mut failed: Vec<RequestId> = Vec::new();
        for pending in waiting {
            failed.push(pending.request);
            self.fail(pending.request, error).await;
        }
        if let Some(request) = running.take()
            && !failed.contains(&request)
        {
            self.fail(request, error).await;
        }
        self.results.release_tab(tab, generation);
        self.emit(Event::TabClosed { tab }).await;
    }

    async fn finish_connect(
        &mut self,
        request: Option<RequestId>,
        id: ConnectionId,
        result: Result<(Arc<dyn Driver>, Secrets), CoreError>,
    ) {
        let Some(entry) = self.connections.get_mut(&id) else {
            // @NOTE: the connection was deleted while connecting; its waiting executes were
            // already failed by the delete.
            if let Ok((driver, _)) = result {
                driver.close().await;
            }
            // @NOTE: joined connects were already failed by the delete.
            if let Some(request) = request {
                self.fail(request, &CoreError::UnknownConnection).await;
            }
            return;
        };
        let waiting = std::mem::take(&mut entry.waiting_executes);
        let children = std::mem::take(&mut entry.waiting_children);
        let commands = std::mem::take(&mut entry.waiting_commands);
        entry.dropped = false;
        let abandoning = std::mem::take(&mut entry.abandoning);
        let requests: Vec<RequestId> = request
            .into_iter()
            .chain(std::mem::take(&mut entry.joined_connects))
            .collect();
        match result {
            Ok((driver, _)) if self.shutting_down => {
                entry.state = ConnectionState::Disconnected;
                driver.close().await;
                let error = CoreError::Connection(CoreSentence::ShuttingDown.english().into());
                for request in requests {
                    self.fail(request, &error).await;
                }
                self.fail_commands(commands, &error).await;
                self.fail_children(children, &error_info(&error)).await;
                self.fail_waiting(waiting, &error_info(&error)).await;
            }
            Ok((driver, secrets)) => {
                entry.kept = ssh_login(&entry.settings).is_some().then_some(secrets);
                entry.driver = Some(driver.clone());
                entry.state = ConnectionState::Connected;
                self.emit(Event::ConnectionStateChanged {
                    id,
                    state: ConnectionState::Connected,
                })
                .await;
                for request in requests {
                    self.emit(Event::RequestCompleted { request }).await;
                }
                for pending in children {
                    self.spawn_children(id, pending, driver.clone());
                }
                for pending in waiting {
                    self.forward(pending, driver.clone()).await;
                }
                self.watch_loss(id, driver.as_ref());
                for command in commands {
                    self.handle(command).await;
                }
            }
            Err(error) => {
                // @NOTE: a server that blocks after failed logins must not be tried again
                // with what it has just refused.
                if refuses_the_login(&error) {
                    entry.kept = None;
                }
                entry.state = ConnectionState::Disconnected;
                self.emit(Event::ConnectionStateChanged {
                    id,
                    state: ConnectionState::Disconnected,
                })
                .await;
                for request in requests {
                    self.fail(request, &error).await;
                }
                self.fail_commands(commands, &error).await;
                self.fail_children(children, &error_info(&error)).await;
                self.fail_waiting(waiting, &error_info(&error)).await;
            }
        }
        for request in abandoning {
            self.emit(Event::RequestCompleted { request }).await;
        }
    }

    /// Closes every tab session first, then every pool (11.2).
    async fn shut_down(&mut self) {
        self.shutting_down = true;
        self.stopping.cancel();
        self.session = None;
        // @NOTE: the runs cancelled below are still written: each tab keeps its own sender.
        self.history = None;
        self.stop_copy();
        for stop in self.browse_stops.values() {
            stop.cancel();
        }
        for entry in self.exports.values() {
            entry.token.cancel();
        }
        let handles: Vec<TabHandle> = self.tabs.drain().map(|(_, handle)| handle).collect();
        for handle in handles {
            self.close_handle(handle);
        }
        while let Some(joined) = self.tasks.join_next_with_id().await {
            self.complete(joined).await;
        }
        self.opened.remove_made();
        let drivers: Vec<Arc<dyn Driver>> = self
            .connections
            .values_mut()
            .filter_map(|entry| entry.driver.take())
            .collect();
        let closing = drivers.iter().map(|driver| driver.close());
        futures_util::future::join_all(closing).await;
    }
}

fn take_waiting_of(entry: &mut ConnectionEntry, tab: TabId) -> Vec<PendingExecute> {
    let (mine, others) = std::mem::take(&mut entry.waiting_executes)
        .into_iter()
        .partition(|pending| pending.tab == tab);
    entry.waiting_executes = others;
    mine
}

fn take_waiting_request(
    entry: &mut ConnectionEntry,
    tab: TabId,
    request: RequestId,
) -> Option<PendingExecute> {
    let position = entry
        .waiting_executes
        .iter()
        .position(|pending| pending.tab == tab && pending.request == request)?;
    Some(entry.waiting_executes.remove(position))
}

fn abandoned_attempt() -> CoreError {
    CoreError::Connection(CoreSentence::AttemptCancelled.english().to_owned())
}

fn refuses_the_login(error: &CoreError) -> bool {
    match error {
        CoreError::Authentication(_) => true,
        CoreError::Ssh(error) => matches!(**error, SshError::LoginRefused(_)),
        _ => false,
    }
}

fn terminal_event(request: RequestId, outcome: Result<(), CoreError>) -> Event {
    match outcome {
        Ok(()) => Event::RequestCompleted { request },
        Err(error) => Event::RequestFailed {
            request,
            error: error_info(&error),
        },
    }
}

// @NOTE: runs blocking work (file and keychain calls) off the async threads. The caller still
// awaits it, so the dispatcher itself waits.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| CoreError::Internal(format!("blocking task failed: {error}")))?
}
