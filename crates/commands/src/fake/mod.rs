//! Fake Core for UI development and tests (docs/PROJECT.md 11.4): a synchronous state
//! machine behind the same `Command`/`Event` contract. Time never passes inside it.

mod browse;
mod browse_filter;
mod browse_tables;
mod catalog;
mod columns;
pub mod contract;
mod copy;
mod count;
mod details;
mod details_catalog;
mod export;
mod folders;
mod guard;
mod history;
pub mod identity;
#[cfg(test)]
mod identity_tests;
mod limits;
mod object_names;
mod objects;
mod parameters;
mod portions;
mod query_files;
mod rows;
mod samples;
mod script;
mod search_path;
mod session;
mod setting;
mod share;
#[cfg(test)]
mod share_tests;
mod sort;
#[cfg(test)]
mod sort_tests;
mod transaction;
#[cfg(test)]
mod transaction_tests;
mod update;
#[cfg(test)]
mod update_tests;
mod values;

#[cfg(test)]
mod browse_tests;
#[cfg(test)]
mod columns_tests;
#[cfg(test)]
mod copy_tests;
#[cfg(test)]
mod count_tests;
#[cfg(test)]
mod details_tests;
#[cfg(test)]
mod environment_tests;
#[cfg(test)]
mod folder_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod object_names_tests;
#[cfg(test)]
mod objects_tests;
#[cfg(test)]
mod parameters_tests;
#[cfg(test)]
mod portions_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod values_tests;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use dbased_sql::{SchemaChangeTracker, first_keyword};

use crate::{
    ColumnOrigin, Command, ConnectionId, ConnectionSettings, ConnectionState, ConnectionSummary,
    CoreLink, DatabaseError, DatabaseKind, Endpoint, ErrorInfo, ErrorKind, Event, ExecuteTarget,
    ExecutionStatus, FileEndpoint, FolderId, FolderSummary, Limits, MetadataNode, Parameters,
    PasswordSource, PasswordUpdate, PathProblem, RequestId, ResultId, ResultOutcome, ResultStatus,
    SessionState, SshLogin, StatementSpan, TabId, TransactionMode, Value, shortened,
};
use crate::{KeyDetail, TableName};
pub use browse::BROWSE_PORTION;
use browse::BrowseStore;
pub use count::COUNTED_AT;
use count::PendingCount;
pub use rows::MAX_ROWS;
pub use samples::{LARGE_BYTES, LARGE_ROW};
pub use update::FAKE_UPDATE_VERSION;
pub use values::WAITING_ROW;

/// A server at this host has no TLS: `require` against it fails with `TlsUnsupported`.
pub const NO_TLS_HOST: &str = "no-tls.test";
use rows::{column_count, select_columns, select_row};
use script::{Cue, ScriptStatement, dialect_of, parse_cue, resolve_statements};
use search_path::TabSearchPath;

struct Running {
    request: RequestId,
    statement: u32,
    result: ResultId,
    // @NOTE: what the history keeps of the run, once it is over.
    draft: Option<history::Draft>,
}

struct TabState {
    connection: ConnectionId,
    session_open: bool,
    transaction: transaction::Ledger,
    running: Option<Running>,
    schema_changes: SchemaChangeTracker,
    // @NOTE: a script still running when it changed the schema; reported when it ends.
    invalidates: bool,
    search_path: TabSearchPath,
    portion_rows: Option<u64>,
    // @NOTE: like `invalidates`, for a script still running.
    path_changed: bool,
}

struct ResultState {
    tab: TabId,
    rows: u64,
    /// Rows of the whole result; more than `rows` while loading in portions.
    total: u64,
    paused: bool,
    columns: usize,
    /// Reading more of it, or counting it, stays pending until cancelled.
    slow: bool,
    /// Which row is shown at each place; the places past its end show their own row.
    order: Vec<u64>,
}

pub struct FakeCore {
    connections: Vec<ConnectionSummary>,
    tabs: HashMap<TabId, TabState>,
    results: HashMap<ResultId, ResultState>,
    // @NOTE: exports that stay running until cancelled, with the connection they belong to.
    exports: HashMap<RequestId, ConnectionId>,
    // @NOTE: counts that stay running until cancelled.
    counts: HashMap<RequestId, PendingCount>,
    source_table: Option<String>,
    column_origins: Vec<Option<ColumnOrigin>>,
    extra_keys: Vec<(TableName, KeyDetail)>,
    // @NOTE: the fake never touches the disk; it only remembers what it was asked to create.
    created_files: HashSet<PathBuf>,
    browsing: BrowseStore,
    // @NOTE: what scripts created or dropped, per connection.
    overlays: HashMap<ConnectionId, catalog::Overlay>,
    generated_tables: usize,
    failing_object_names: Option<ConnectionId>,
    failing_columns: Option<ConnectionId>,
    failing_details: Option<ConnectionId>,
    // @NOTE: detail requests that stay running until their connection closes.
    sleeping_details: Vec<(RequestId, ConnectionId)>,
    folders: Vec<FolderSummary>,
    // @NOTE: ids are never reused, like the real Core's.
    last_connection_id: u64,
    settings: setting::SettingStore,
    query_files: query_files::QueryFiles,
    session: session::SessionState,
    history: history::HistoryState,
    // @NOTE: a copy that stays running until something cancels it.
    pending_copy: Option<copy::PendingCopy>,
    copy_limit_bytes: u64,
    limits: Limits,
    values: values::ValueState,
    portions: bool,
    /// The `LoadMore` of each tab that stays pending.
    stalled: HashMap<TabId, (RequestId, ResultId)>,
    commits_fail: bool,
    identity: identity::IdentityState,
    update: update::UpdateState,
}

impl Default for FakeCore {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeCore {
    pub fn new() -> Self {
        Self {
            connections: catalog::initial_connections(),
            tabs: HashMap::new(),
            results: HashMap::new(),
            exports: HashMap::new(),
            counts: HashMap::new(),
            source_table: None,
            column_origins: Vec::new(),
            extra_keys: Vec::new(),
            created_files: HashSet::new(),
            browsing: BrowseStore::default(),
            overlays: HashMap::new(),
            generated_tables: 0,
            failing_object_names: None,
            failing_columns: None,
            failing_details: None,
            sleeping_details: Vec::new(),
            folders: Vec::new(),
            last_connection_id: 0,
            settings: setting::SettingStore::default(),
            query_files: query_files::QueryFiles::default(),
            session: session::SessionState::default(),
            history: history::HistoryState::default(),
            pending_copy: None,
            copy_limit_bytes: Limits::default().copy_bytes(),
            limits: Limits::default(),
            values: values::ValueState::default(),
            portions: false,
            stalled: HashMap::new(),
            commits_fail: false,
            identity: identity::IdentityState::default(),
            update: update::UpdateState::default(),
        }
    }

    /// A fake with no saved connections, for the first-run screen.
    pub fn without_connections() -> Self {
        Self {
            connections: Vec::new(),
            ..Self::new()
        }
    }

    /// What the real Core sends once its configuration is loaded.
    pub fn initial_events(&self) -> Vec<Event> {
        vec![self.connections_changed()]
    }

    /// Runs until the UI drops its command sender or its event receiver.
    pub async fn serve(mut self, link: CoreLink) {
        for event in self.initial_events() {
            if link.events.send(event).await.is_err() {
                return;
            }
        }
        while let Ok(command) = link.commands.recv().await {
            for event in self.handle(command) {
                if link.events.send(event).await.is_err() {
                    return;
                }
            }
        }
    }

    pub fn handle(&mut self, command: Command) -> Vec<Event> {
        let mut events = self.dispatch(command);
        events.extend(self.cancel_orphaned_copy());
        events
    }

    fn dispatch(&mut self, command: Command) -> Vec<Event> {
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
            }
            Command::DeleteConnection { request, id } => self.delete_connection(request, id),
            Command::TestConnection {
                request,
                id,
                settings,
                password,
                ssh_secret,
            } => self.test_connection(request, id, &settings, (&password, &ssh_secret)),
            Command::Connect {
                request,
                id,
                password,
                ssh_secret,
            } => self.connect(request, id, (&password, &ssh_secret)),
            Command::TrustHostKey { request, key } => self.trust_host_key(request, key),
            Command::ForgetHostKey { request, key } => self.forget_host_key(request, key),
            Command::Disconnect { request, id } => self.disconnect(request, id),
            Command::OpenTab { tab, connection } => self.open_tab(tab, connection),
            Command::CloseTab { tab } => self.close_tab(tab),
            Command::Execute {
                request,
                tab,
                script,
                target,
                confirmed,
                parameters,
            } => self.execute(request, tab, &script, target, (confirmed, parameters)),
            Command::SetPortionRows { tab, rows } => self.set_portion_rows(tab, rows),
            Command::SetTransactionMode { tab, mode } => self.set_transaction_mode(tab, mode),
            Command::AllowImplicitCommit { tab, statements } => {
                self.allow_implicit_commit(tab, statements)
            }
            Command::EndTransaction { request, tab, end } => {
                self.end_transaction(request, tab, end)
            }
            Command::Cancel { tab, request } | Command::GiveUpCancel { tab, request } => {
                self.cancel(tab, request)
            }
            Command::FetchRows {
                result,
                start,
                count,
                whole,
            } => self.fetch_rows(result, start, count, whole),
            Command::FetchValue {
                request,
                result,
                row,
                column,
                limit,
            } => self.fetch_value(request, result, (row, column), limit),
            Command::SaveValue {
                request,
                source,
                target,
            } => self.save_value(request, source, target),
            Command::ReleaseResult { result } => self.release_result(result),
            Command::LoadMore {
                request,
                tab,
                result,
                rows,
            } => self.load_more(request, tab, result, rows),
            Command::CopyRows {
                request,
                result,
                selection,
                format,
            } => self.copy_rows(request, result, &selection, format),
            Command::CancelCopy { request } => self.cancel_copy(request),
            Command::OpenBrowse {
                request,
                browse,
                connection,
                table,
                filter,
            } => self.open_browse(request, browse, connection, table, filter),
            Command::BrowseMore { request, browse } => self.browse_more(request, browse),
            Command::SortBrowse {
                request,
                browse,
                sort,
            } => self.sort_browse(request, browse, sort),
            Command::SortResult {
                request,
                result,
                sort,
            } => self.sort_result(request, result, sort),
            Command::CloseBrowse { browse } => self.close_browse(browse),
            Command::PreviewChanges {
                request,
                browse,
                changes,
            } => self.preview_changes(request, browse, &changes),
            Command::ApplyChanges {
                request,
                browse,
                changes,
                confirmed,
            } => self.apply_changes(request, browse, &changes, confirmed),
            Command::Export {
                request,
                connection,
                tab: _,
                sql,
                format,
                confirmed,
                parameters,
                ..
            } => self.export(request, connection, &sql, &format, (confirmed, &parameters)),
            Command::CancelExport { request } => self.cancel_export(request),
            Command::ExportBrowse {
                request,
                browse,
                format,
                ..
            } => self.export_browse(request, browse, &format),
            Command::LoadColumnOrigins { request, result } => {
                self.load_column_origins(request, result)
            }
            Command::ExportConnections {
                request,
                folders,
                connections,
                ..
            } => self.export_connections(request, &folders, &connections),
            Command::ReadConnectionsFile { request, path } => {
                self.read_connections_file(request, &path)
            }
            Command::ImportConnections {
                request,
                path,
                plan,
                actions,
            } => self.import_connections(request, &path, plan, &actions),
            Command::CheckForUpdate { request } => self.check_for_update(request),
            Command::DownloadUpdate { request } => self.download_update(request),
            Command::CancelUpdate { request } => self.cancel_update(request),
            Command::InstallUpdate { request } => self.install_update(request),
            Command::CancelBrowse { request } => self.cancel_browse(request),
            Command::CountRows { request, target } => self.count_rows(request, target),
            Command::CancelCount { request } => self.cancel_count(request),
            Command::LoadSourceTable { request, result } => self.load_source_table(request, result),
            Command::LoadChildren {
                request,
                connection,
                node,
            } => self
                .lose_tunnel(request, connection)
                .unwrap_or_else(|| self.load_children(request, connection, node)),
            Command::LoadObjectNames {
                request,
                connection,
            } => self.load_object_names(request, connection),
            Command::LoadColumns {
                request,
                connection,
                tables,
            } => self.load_columns(request, connection, tables),
            Command::LoadDetails {
                request,
                connection,
                object,
                section,
            } => self.load_details(request, connection, object, section),
            Command::CreateDatabaseFile { request, path } => {
                self.create_database_file(request, path)
            }
            Command::SaveFolder { request, id, name } => self.save_folder(request, id, &name),
            Command::DeleteFolder { request, id } => self.delete_folder(request, id),
            Command::MoveFolder {
                request,
                id,
                before,
            } => self.move_folder(request, id, before),
            Command::MoveConnection {
                request,
                id,
                folder,
                before,
            } => self.move_connection(request, id, folder, before),
            Command::CountHistoryOverLimits { request, limits } => {
                self.count_history_over(request, limits)
            }
            Command::SetLimits { request, changes } => self.set_limits(request, &changes),
            Command::SaveSetting {
                request,
                table,
                key,
                value,
            } => self.save_setting(request, table, key, value),
            Command::SaveQuery {
                request,
                target,
                text,
            } => self.save_query(request, target, text),
            Command::RenameQueryFile {
                request,
                file,
                name,
            } => self.rename_query_file(request, file, &name),
            Command::SaveSession {
                request,
                layout,
                texts,
            } => self.save_session(request, *layout, texts),
            Command::SetSessionSaving { request, enabled } => {
                self.set_session_saving(request, enabled)
            }
            Command::SearchHistory { request, query } => self.search_history(request, &query),
            Command::DeleteHistoryEntry { request, id } => self.delete_history_entry(request, id),
            Command::ClearHistory { request } => self.clear_history(request),
            Command::SetHistoryKeeping { request, enabled } => {
                self.set_history_keeping(request, enabled)
            }
        }
    }

    fn create_database_file(&mut self, request: RequestId, path: PathBuf) -> Vec<Event> {
        let file = FileEndpoint { path };
        if let Err(problem) = file.check_path() {
            return vec![failed(request, ErrorKind::Configuration, problem.message())];
        }
        let exists = self.created_files.contains(&file.path)
            || self.connections.iter().any(|connection| {
                matches!(&connection.settings.endpoint, Endpoint::File(known) if known.path == file.path)
            });
        if exists {
            let message = "a file already exists at that path; it was left untouched";
            return vec![failed(request, ErrorKind::Storage, message)];
        }
        self.created_files.insert(file.path);
        vec![Event::RequestCompleted { request }]
    }

    fn highest_connection_id(&self) -> u64 {
        let listed = self.connections.iter().map(|connection| connection.id.0);
        listed.max().unwrap_or(0).max(self.last_connection_id)
    }

    fn connection_mut(&mut self, id: ConnectionId) -> Option<&mut ConnectionSummary> {
        self.connections
            .iter_mut()
            .find(|connection| connection.id == id)
    }

    fn save_connection(
        &mut self,
        request: RequestId,
        id: Option<ConnectionId>,
        settings: ConnectionSettings,
        (password, ssh_secret): (PasswordUpdate, PasswordUpdate),
        folder: Option<FolderId>,
    ) -> Vec<Event> {
        if let Some(message) = file_problem(&settings) {
            return vec![failed(request, ErrorKind::Configuration, message)];
        }
        if !settings.needs_password() && matches!(password, PasswordUpdate::Save(_)) {
            let message = "a database file has no password to save";
            return vec![failed(request, ErrorKind::Configuration, message)];
        }
        let settings = match guard::checked_environment(settings) {
            Ok(settings) => settings,
            Err(message) => return vec![failed(request, ErrorKind::Configuration, message)],
        };
        if id.is_none() && !self.has_folder_or_root(folder) {
            return vec![failed(request, ErrorKind::Configuration, "unknown folder")];
        }
        let mut invalidated = Vec::new();
        let saved_id = match id {
            Some(id) => {
                let Some(existing) = self.connection_mut(id) else {
                    return vec![failed(
                        request,
                        ErrorKind::UnknownConnection,
                        "unknown connection",
                    )];
                };
                let renamed = (existing.settings.name != settings.name)
                    .then(|| (existing.settings.name.clone(), settings.name.clone()));
                let repointed = !existing.settings.same_target(&settings)
                    || existing.settings.read_only != settings.read_only;
                let reopen = !existing.settings.same_connection(&settings);
                let connected = existing.state == ConnectionState::Connected;
                let other_login = ssh_login(&existing.settings) != ssh_login(&settings);
                existing.settings = settings;
                apply_password_update(existing, &password);
                apply_ssh_secret_update(existing, &ssh_secret, other_login);
                if reopen && connected {
                    invalidated = self.close_connection(id);
                }
                if repointed {
                    invalidated.extend(self.invalidate_browses_of(id));
                }
                if let Some((old_name, new_name)) = renamed {
                    self.rename_in_history(id, &old_name, &new_name);
                }
                id
            }
            None => {
                let next = self.highest_connection_id() + 1;
                self.last_connection_id = next;
                let mut created = ConnectionSummary {
                    id: ConnectionId(next),
                    settings,
                    password_saved: false,
                    ssh_secret_saved: false,
                    state: ConnectionState::Disconnected,
                    folder,
                };
                apply_password_update(&mut created, &password);
                apply_ssh_secret_update(&mut created, &ssh_secret, false);
                self.connections.push(created);
                ConnectionId(next)
            }
        };
        invalidated.extend([
            self.connections_changed(),
            Event::ConnectionSaved {
                request,
                id: saved_id,
            },
        ]);
        invalidated
    }

    fn delete_connection(&mut self, request: RequestId, id: ConnectionId) -> Vec<Event> {
        let before = self.connections.len();
        self.last_connection_id = self.highest_connection_id();
        self.connections.retain(|connection| connection.id != id);
        if self.connections.len() == before {
            return vec![unknown_connection(request)];
        }
        let mut events = self.cancel_exports_of(id);
        events.extend(self.close_browses_of(id));
        events.extend(self.interrupt_details_of(id));
        events.push(self.connections_changed());
        events.push(Event::RequestCompleted { request });
        events
    }

    fn test_connection(
        &self,
        request: RequestId,
        id: Option<ConnectionId>,
        settings: &ConnectionSettings,
        (password, ssh_secret): (&PasswordSource, &PasswordSource),
    ) -> Vec<Event> {
        if let Some(message) = file_problem(settings) {
            return vec![failed(request, ErrorKind::Configuration, message)];
        }
        let reads_saved = settings.needs_password() && matches!(password, PasswordSource::Saved);
        if reads_saved && !self.has_saved_password(id) {
            return vec![password_required(request)];
        }
        let secret_saved = self
            .connections
            .iter()
            .any(|connection| Some(connection.id) == id && connection.ssh_secret_saved);
        if let Some(event) = self.identity_refusal(settings, ssh_secret, secret_saved, request) {
            return vec![event];
        }
        vec![Event::RequestCompleted { request }]
    }

    fn has_saved_password(&self, id: Option<ConnectionId>) -> bool {
        self.connections
            .iter()
            .any(|connection| Some(connection.id) == id && connection.password_saved)
    }

    fn connect(
        &mut self,
        request: RequestId,
        id: ConnectionId,
        (password, ssh_secret): (&PasswordSource, &PasswordSource),
    ) -> Vec<Event> {
        let Some(known) = self
            .connections
            .iter()
            .find(|connection| connection.id == id)
        else {
            return vec![unknown_connection(request)];
        };
        let reads_saved =
            known.settings.needs_password() && matches!(password, PasswordSource::Saved);
        if reads_saved && !known.password_saved {
            return vec![password_required(request)];
        }
        let secret_saved = known.ssh_secret_saved;
        let refusal = self.identity_refusal(&known.settings, ssh_secret, secret_saved, request);
        if let Some(event) = refusal {
            return vec![event];
        }
        let mut events = self.set_state(id, ConnectionState::Connecting);
        events.extend(self.set_state(id, ConnectionState::Connected));
        events.push(Event::RequestCompleted { request });
        events
    }

    fn disconnect(&mut self, request: RequestId, id: ConnectionId) -> Vec<Event> {
        if !self
            .connections
            .iter()
            .any(|connection| connection.id == id)
        {
            return vec![unknown_connection(request)];
        }
        let mut events = self.close_connection(id);
        events.push(Event::RequestCompleted { request });
        events
    }

    fn close_connection(&mut self, id: ConnectionId) -> Vec<Event> {
        let mut events = self.set_state(id, ConnectionState::Disconnected);
        events.extend(self.release_sessions(id));
        events.extend(self.cancel_exports_of(id));
        events.extend(self.interrupt_browses_of(id));
        events.extend(self.interrupt_details_of(id));
        events
    }

    fn release_sessions(&mut self, connection: ConnectionId) -> Vec<Event> {
        let mut released = Vec::new();
        let tabs: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|(_, state)| state.connection == connection)
            .map(|(tab, _)| *tab)
            .collect();
        for tab in tabs {
            released.extend(self.end_pause(tab));
        }
        for (tab, state) in &mut self.tabs {
            if state.connection != connection || !state.session_open {
                continue;
            }
            state.session_open = false;
            state.search_path.session_ended();
            // @NOTE: the Core's order: the loss, the state, then the transaction.
            let mut lost = state.transaction.discard(*tab).into_iter();
            released.extend(lost.next());
            released.push(Event::SessionStateChanged {
                tab: *tab,
                state: SessionState::NotOpen,
            });
            released.extend(lost);
        }
        released
    }

    fn set_state(&mut self, id: ConnectionId, state: ConnectionState) -> Vec<Event> {
        if let Some(connection) = self.connection_mut(id) {
            connection.state = state;
        }
        vec![Event::ConnectionStateChanged { id, state }]
    }

    fn open_tab(&mut self, tab: TabId, connection: ConnectionId) -> Vec<Event> {
        if !self.connections.iter().any(|known| known.id == connection) {
            return vec![Event::Error {
                error: error_info(ErrorKind::UnknownConnection, "unknown connection"),
            }];
        }
        self.tabs.insert(
            tab,
            TabState {
                connection,
                session_open: false,
                transaction: transaction::Ledger::default(),
                running: None,
                schema_changes: SchemaChangeTracker::default(),
                invalidates: false,
                search_path: TabSearchPath::default(),
                portion_rows: None,
                path_changed: false,
            },
        );
        Vec::new()
    }

    fn close_tab(&mut self, tab: TabId) -> Vec<Event> {
        let mut pause_ended = self.end_pause(tab);
        let Some(mut state) = self.tabs.remove(&tab) else {
            return vec![Event::Error {
                error: error_info(ErrorKind::UnknownTab, "unknown tab"),
            }];
        };
        self.results.retain(|_, result| result.tab != tab);
        pause_ended.extend(state.transaction.discard(tab));
        let connection = state.connection;
        let mut running = state.running;
        if let Some(running) = &mut running {
            self.record_cancelled(running);
        }
        let mut events = running.map(cancelled_events).unwrap_or_default();
        if state.invalidates && !events.is_empty() {
            insert_invalidation(&mut events, connection);
        }
        events.push(Event::TabClosed { tab });
        let mut events_after_pause = pause_ended;
        events_after_pause.extend(events);
        events_after_pause
    }

    fn cancel(&mut self, tab: TabId, request: RequestId) -> Vec<Event> {
        if let Some(events) = self.cancel_load(tab, request) {
            return events;
        }
        let Some(state) = self.tabs.get_mut(&tab) else {
            return Vec::new();
        };
        let matches_request = state
            .running
            .as_ref()
            .is_some_and(|running| running.request == request);
        if !matches_request {
            return Vec::new();
        }
        let connection = state.connection;
        let invalidates = std::mem::take(&mut state.invalidates);
        let path = std::mem::take(&mut state.path_changed)
            .then(|| self.connection_kind(connection))
            .flatten();
        let Some(state) = self.tabs.get_mut(&tab) else {
            return Vec::new();
        };
        let path = path.map(|kind| state.search_path.changed(tab, kind));
        let mut running = state.running.take();
        if let Some(running) = &mut running {
            self.record_cancelled(running);
        }
        let mut events = running.map(cancelled_events).unwrap_or_default();
        if invalidates {
            insert_invalidation(&mut events, connection);
        }
        if let Some(path) = path {
            insert_before_the_end(&mut events, path);
        }
        events
    }

    fn connection_kind(&self, id: ConnectionId) -> Option<DatabaseKind> {
        self.connections
            .iter()
            .find(|connection| connection.id == id)
            .map(|connection| connection.settings.kind())
    }

    fn execute(
        &mut self,
        request: RequestId,
        tab: TabId,
        script: &str,
        target: ExecuteTarget,
        (confirmed, parameters): (bool, Parameters),
    ) -> Vec<Event> {
        let Some(state) = self.tabs.get(&tab) else {
            return vec![failed(request, ErrorKind::UnknownTab, "unknown tab")];
        };
        if state.running.is_some() {
            return vec![failed(
                request,
                ErrorKind::TabBusy,
                "the tab is already running",
            )];
        }
        let connection_id = state.connection;
        let Some(connection) = self
            .connections
            .iter()
            .find(|connection| connection.id == connection_id)
        else {
            return vec![unknown_connection(request)];
        };
        let kind = connection.settings.kind();
        let statements = resolve_statements(script, target, kind);
        if statements.is_empty() {
            return vec![failed(
                request,
                ErrorKind::EmptyScript,
                "nothing to execute",
            )];
        }
        let texts = statements.iter().map(|statement| statement.text.as_str());
        if let Some(refusal) = guard::refusal(&connection.settings, confirmed, texts) {
            return vec![refusal.into_event(request)];
        }
        let texts = statements.iter().map(|statement| statement.text.as_str());
        let dialect = dialect_of(kind);
        if let Some(event) = parameters::refusal(request, &parameters, dialect, texts) {
            return vec![event];
        }
        let needs_connect = connection.state != ConnectionState::Connected;
        let configured = connection.settings.transaction_mode;
        let texts = statements.iter().map(|statement| statement.text.as_str());
        let dialect = dialect_of(kind);
        let mut ledger = state.transaction;
        let mode = ledger.mode.unwrap_or(configured);
        let at_risk = ledger.unasked_commit(texts, dialect, mode);
        if let Some(state) = self.tabs.get_mut(&tab) {
            state.transaction = ledger;
        }
        if let Some(statements) = at_risk {
            let message = "the statement commits by itself";
            let error = ErrorKind::ImplicitCommit { statements };
            return vec![failed(request, error, message)];
        }

        let mut events = self.end_pause(tab);
        if needs_connect {
            events.extend(self.set_state(connection_id, ConnectionState::Connecting));
            events.extend(self.set_state(connection_id, ConnectionState::Connected));
        }
        if let Some(state) = self.tabs.get_mut(&tab)
            && !state.session_open
        {
            state.session_open = true;
            events.push(Event::SessionStateChanged {
                tab,
                state: SessionState::Open,
            });
        }
        // @NOTE: taken before the script runs, as a `USE` in it moves the tab.
        let mut draft = self.history_draft(tab, script, (target, &parameters), &statements);
        let portion = self.portion_of(tab, kind);
        let transaction = (ledger, mode);
        let mut run = run_statements(request, tab, kind, &statements, transaction, portion);
        let invalidated = self.observe_schema(connection_id, tab, kind, &statements, run.attempted);
        if invalidated && run.running.is_none() {
            insert_invalidation(&mut run.events, connection_id);
        }
        let path_changed = self.observe_search_path(tab, kind, &statements, run.attempted);
        if path_changed
            && run.running.is_none()
            && let Some(state) = self.tabs.get(&tab)
        {
            insert_before_the_end(&mut run.events, state.search_path.changed(tab, kind));
        }
        match &mut run.running {
            Some(running) => running.draft = draft.take(),
            None => self.record_finished(draft.take(), &run.events),
        }
        events.extend(run.events);
        for (result, mut state) in run.results {
            state.tab = tab;
            let statement = statements.get(result.statement as usize);
            state.slow = statement.is_some_and(|statement| portions::is_slow(&statement.text));
            self.results.insert(result, state);
        }
        if let Some(state) = self.tabs.get_mut(&tab) {
            state.invalidates = invalidated && run.running.is_some();
            state.path_changed = path_changed && run.running.is_some();
            state.running = run.running;
            state.transaction = run.transaction;
        }
        events
    }

    /// Applies the script's tables to the catalog and says whether it may have changed the
    /// schema. `fail` and `sleep` are cues of the fake, not SQL, so they never count.
    fn observe_schema(
        &mut self,
        connection: ConnectionId,
        tab: TabId,
        kind: DatabaseKind,
        statements: &[ScriptStatement],
        attempted: usize,
    ) -> bool {
        let dialect = dialect_of(kind);
        let mut invalidated = false;
        for statement in statements.iter().take(attempted) {
            if matches!(parse_cue(&statement.text), Cue::Fail { .. } | Cue::Sleep) {
                continue;
            }
            self.overlays
                .entry(connection)
                .or_default()
                .apply(kind, &statement.text);
            if let Some(state) = self.tabs.get_mut(&tab) {
                invalidated |= state.schema_changes.observe(&statement.text, dialect, true);
            }
        }
        invalidated
    }

    fn observe_search_path(
        &mut self,
        tab: TabId,
        kind: DatabaseKind,
        statements: &[ScriptStatement],
        attempted: usize,
    ) -> bool {
        let Some(state) = self.tabs.get_mut(&tab) else {
            return false;
        };
        let mut changed = false;
        for statement in statements.iter().take(attempted) {
            if !matches!(parse_cue(&statement.text), Cue::Fail { .. } | Cue::Sleep) {
                changed |= state.search_path.observe(kind, &statement.text);
            }
        }
        changed
    }

    fn fetch_rows(&self, result: ResultId, start: u64, count: u32, whole: bool) -> Vec<Event> {
        let window = |rows: Vec<Vec<Value>>| {
            let cut = self.limits.cell_bytes();
            let rows = match whole {
                true => rows,
                false => rows
                    .iter()
                    .map(|row| row.iter().map(|value| shortened(value, cut)).collect())
                    .collect(),
            };
            vec![Event::RowsWindow {
                result,
                start,
                rows,
                whole,
            }]
        };
        if let Some(rows) = self.browsing.window(result, start, count) {
            return window(rows);
        }
        let Some(state) = self.results.get(&result) else {
            return vec![Event::Error {
                error: error_info(ErrorKind::Internal, "unknown result"),
            }];
        };
        let first = start.min(state.rows);
        let end = start.saturating_add(u64::from(count)).min(state.rows);
        window(
            (first..end)
                .map(|place| select_row(state.row_at(place), state.columns))
                .collect(),
        )
    }

    fn load_children(
        &self,
        request: RequestId,
        connection: ConnectionId,
        node: MetadataNode,
    ) -> Vec<Event> {
        let Some(known) = self.connections.iter().find(|known| known.id == connection) else {
            return vec![unknown_connection(request)];
        };
        // @NOTE: connecting is instant here, so a load sent right after `Connect` already
        // finds the connection open; the real Core makes it wait instead.
        if known.state != ConnectionState::Connected {
            let message = "the connection is not open";
            return vec![failed(request, ErrorKind::Connection, message)];
        }
        let kind = known.settings.kind();
        let items = self.catalog_children(connection, kind, &node);
        let limits = objects::limits(kind, &node);
        vec![Event::ChildrenLoaded {
            request,
            connection,
            node,
            items,
            limits,
        }]
    }
}

fn is_commit(statement: &str, kind: DatabaseKind) -> bool {
    let keyword = first_keyword(statement, dialect_of(kind));
    matches!(keyword.as_str(), "commit" | "end")
}

struct Run {
    transaction: transaction::Ledger,
    events: Vec<Event>,
    /// How many statements were started, the failing or sleeping one included.
    attempted: usize,
    results: Vec<(ResultId, ResultState)>,
    running: Option<Running>,
}

/// Plays the whole script: it ends at the first `fail` or `sleep`, else completes.
fn run_statements(
    request: RequestId,
    tab: TabId,
    kind: DatabaseKind,
    statements: &[ScriptStatement],
    (transaction, mode): (transaction::Ledger, TransactionMode),
    portion: Option<portions::Portion>,
) -> Run {
    let spans = statements
        .iter()
        .enumerate()
        .map(|(index, statement)| StatementSpan {
            index: index as u32,
            start: statement.start,
            end: statement.end,
        })
        .collect();
    let mut run = Run {
        events: vec![Event::ExecutionStarted {
            request,
            tab,
            statements: spans,
        }],
        results: Vec::new(),
        running: None,
        attempted: 0,
        transaction,
    };
    let dialect = dialect_of(kind);
    for (index, statement) in statements.iter().enumerate() {
        run.attempted = index + 1;
        let index = index as u32;
        let result = ResultId {
            request,
            statement: index,
        };
        let opened = run.transaction.before(&statement.text, dialect, mode, tab);
        run.events.extend(opened);
        match parse_cue(&statement.text) {
            Cue::Select { rows } => {
                let is_last = index as usize + 1 == statements.len();
                let wanted = portion.map_or(u64::MAX, |portion| portion.rows);
                let keeps_open = is_last && portion.is_some_and(|portion| portion.keeps_open);
                let (status, count) = portions::delivered(rows, wanted, keeps_open);
                let width = column_count(&statement.text);
                let state = ResultState {
                    tab,
                    rows: count,
                    total: rows.min(MAX_ROWS),
                    paused: status == ResultStatus::Paused,
                    slow: false,
                    columns: width,
                    order: Vec::new(),
                };
                run.results.push((result, state));
                run.events.push(Event::ResultStarted {
                    result,
                    columns: select_columns(width),
                });
                run.events.push(Event::ResultProgress {
                    result,
                    rows_buffered: count,
                });
                run.events.push(portions::finished(result, status, count));
                let waiting = run
                    .transaction
                    .succeeded(&statement.text, dialect, mode, tab);
                run.events.extend(waiting);
            }
            Cue::Other => {
                run.events.push(started_without_columns(result));
                run.events.push(Event::ResultFinished {
                    result,
                    outcome: ResultOutcome {
                        status: ResultStatus::Completed,
                        rows_received: 0,
                        rows_affected: Some(0),
                        partial: false,
                        error: None,
                        cancel_error: None,
                        failure: None,
                        transaction_rolled_back: run.transaction.is_aborted()
                            && is_commit(&statement.text, kind),
                    },
                });
                let changed = run
                    .transaction
                    .succeeded(&statement.text, dialect, mode, tab);
                run.events.extend(changed);
            }
            Cue::Fail { position } => {
                run.events.push(started_without_columns(result));
                run.events.push(Event::ResultFinished {
                    result,
                    outcome: ResultOutcome {
                        status: ResultStatus::Failed,
                        rows_received: 0,
                        rows_affected: None,
                        partial: false,
                        error: Some(DatabaseError {
                            sqlstate: "42601".to_string(),
                            message: "syntax error".to_string(),
                            detail: None,
                            hint: None,
                            position: Some(position),
                        }),
                        cancel_error: None,
                        failure: None,
                        transaction_rolled_back: false,
                    },
                });
                run.events.extend(run.transaction.failed(dialect, tab));
                run.events.push(Event::ExecutionFinished {
                    request,
                    status: ExecutionStatus::StoppedOnError { statement: index },
                });
                return run;
            }
            Cue::Sleep => {
                run.events.push(started_without_columns(result));
                run.running = Some(Running {
                    request,
                    statement: index,
                    result,
                    draft: None,
                });
                return run;
            }
        }
    }
    run.events.push(Event::ExecutionFinished {
        request,
        status: ExecutionStatus::Completed,
    });
    run
}

/// `MetadataInvalidated` comes just before the execution's terminal event (11.1).
fn insert_invalidation(events: &mut Vec<Event>, connection: ConnectionId) {
    insert_before_the_end(events, Event::MetadataInvalidated { connection });
}

fn insert_before_the_end(events: &mut Vec<Event>, event: Event) {
    let at = events
        .iter()
        .rposition(|event| matches!(event, Event::ExecutionFinished { .. }))
        .unwrap_or(events.len());
    events.insert(at, event);
}

fn started_without_columns(result: ResultId) -> Event {
    Event::ResultStarted {
        result,
        columns: Vec::new(),
    }
}

fn cancelled_events(running: Running) -> Vec<Event> {
    vec![
        Event::ResultFinished {
            result: running.result,
            outcome: ResultOutcome {
                status: ResultStatus::Cancelled,
                rows_received: 0,
                rows_affected: None,
                partial: false,
                error: None,
                cancel_error: None,
                failure: None,
                transaction_rolled_back: false,
            },
        },
        Event::ExecutionFinished {
            request: running.request,
            status: ExecutionStatus::Cancelled {
                statement: running.statement,
            },
        },
    ]
}

fn file_problem(settings: &ConnectionSettings) -> Option<&'static str> {
    let Endpoint::File(file) = &settings.endpoint else {
        return None;
    };
    file.check_path().err().map(PathProblem::message)
}

fn apply_password_update(connection: &mut ConnectionSummary, update: &PasswordUpdate) {
    if !connection.settings.needs_password() {
        connection.password_saved = false;
        return;
    }
    match update {
        PasswordUpdate::Keep => {}
        PasswordUpdate::Save(_) => connection.password_saved = true,
        PasswordUpdate::Forget => connection.password_saved = false,
    }
}

fn ssh_login(settings: &ConnectionSettings) -> Option<&SshLogin> {
    match &settings.endpoint {
        Endpoint::Server(server) => server.ssh.as_ref().map(|ssh| &ssh.login),
        Endpoint::File(_) => None,
    }
}

// @NOTE: the secret is the password or passphrase of one login; another one forgets it.
fn apply_ssh_secret_update(
    connection: &mut ConnectionSummary,
    update: &PasswordUpdate,
    other_login: bool,
) {
    let tunnelled = ssh_login(&connection.settings).is_some();
    connection.ssh_secret_saved = tunnelled
        && match update {
            PasswordUpdate::Keep => connection.ssh_secret_saved && !other_login,
            PasswordUpdate::Save(_) => true,
            PasswordUpdate::Forget => false,
        };
}

fn error_info(kind: ErrorKind, message: &str) -> ErrorInfo {
    ErrorInfo {
        kind,
        message: message.to_string(),
        database: None,
        identity: None,
    }
}

fn failed(request: RequestId, kind: ErrorKind, message: &str) -> Event {
    Event::RequestFailed {
        request,
        error: error_info(kind, message),
    }
}

fn unknown_connection(request: RequestId) -> Event {
    failed(request, ErrorKind::UnknownConnection, "unknown connection")
}

fn password_required(request: RequestId) -> Event {
    failed(
        request,
        ErrorKind::PasswordRequired,
        "a password is required",
    )
}
