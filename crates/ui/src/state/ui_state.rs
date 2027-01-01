mod background_intents;
mod browse_edit_intents;
mod browse_intents;
mod connection_intents;
mod copy_intents;
mod detail_intents;
mod export_intents;
mod folder_intents;
mod history_intents;
mod key_intents;
mod name_intents;
mod parameter_intents;
mod portion_intents;
mod query_intents;
mod restore_intents;
mod reveal_intents;
mod search_sources;
mod setting_intents;
mod share_intents;
mod sort_intents;
mod ssh_intents;
mod suggest_intents;
mod transaction_intents;
mod update_intents;
mod write_intents;

pub use query_intents::{Conflict, RenameWatch};
pub use update_intents::{CHECK_UPDATES_KEY, SKIPPED_UPDATE_KEY};

/// The status bar says whole sentences; the errors of the contract start in lower case.
fn sentence(message: String) -> String {
    let mut characters = message.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => message,
    }
}

#[cfg(test)]
mod browse_edit_tests;
#[cfg(test)]
mod browse_tests;
#[cfg(test)]
mod name_tests;
#[cfg(test)]
mod ssh_tests;

pub use parameter_intents::{Ask, ParameterPrompt, PromptRow, RunPlan};
pub use restore_intents::TabClosing;
pub use search_sources::SearchStatus;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[cfg(test)]
use dbased_commands::ExecuteTarget;
use dbased_commands::{
    ColumnMeta, Command, ConnectionId, ConnectionState, ConnectionSummary, DatabaseError,
    DatabaseKind, Endpoint, ErrorInfo, ErrorKind, Event, ExecutionStatus, Limits, MetadataItem,
    MetadataNode, RequestId, ResultId, ResultOutcome, ResultStatus, SavedNode, ServerEndpoint,
    SessionState, StatementSpan, TabId, TlsMode,
};
use dbased_sql::Dialect;

use super::{
    CopyModel, ViewerState,
    background::BackgroundModel,
    browse::BrowsesModel,
    connection_flow::{ConnectionFlow, Outcome, Pending, PendingExecute, Resume},
    connection_form::ConnectionForm,
    connections::{ConnectionsModel, kind_label},
    error_marker::ErrorMarkers,
    explorer::{ExplorerModel, LoadFailure, NodeKey},
    export::{ExportKind, ExportsModel, ResultOrigin},
    history::HistoryModel,
    ids::IdAllocator,
    name_indexes::NameIndexes,
    results::ResultModel,
    retry::{Retry, is_refusal, retry_for},
    search::RecentObject,
    share::{ShareModel, ShareReply},
    ssh_flow,
    tabs::{Activity, LastRun, NO_CONNECTION, TabModel, TabStatus, TabsModel},
    tracked::Tracked,
    transaction::{ImplicitQuestion, Leaving, TransactionNotice},
    trouble::{self, Trouble},
    updates::UpdateModel,
};

pub use folder_intents::{Direction, ExplorerItem, FolderRequests, FolderSaveStatus};
pub use write_intents::{WriteQuestion, WriteStatement};

/// Why a command could not be handed to the Core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendFailure {
    Full,
    /// The Core end is gone.
    Closed,
}

/// All view models of the UI (docs/PROJECT.md 6.2), free of GPUI. User intents and Core
/// events go in; the `Command`s to send come out.
#[derive(Debug, Default)]
pub struct UiState {
    pub connections: Tracked<ConnectionsModel>,
    pub explorer: Tracked<ExplorerModel>,
    pub tabs: TabsModel,
    pub flow: ConnectionFlow,
    pub markers: ErrorMarkers,
    pub exports: ExportsModel,
    /// New versions of DBased.
    pub updates: UpdateModel,
    pub background: BackgroundModel,
    /// What the export or import dialog waits for.
    pub share: ShareModel,
    /// The format of the last export, which the dialog opens with.
    pub export_format: ExportKind,
    /// The folder of saved queries the settings name; `None` is the default one.
    pub query_folder: Option<PathBuf>,
    query_writes: query_intents::QueryWrites,
    /// A tab to save again, which the view does: it holds the text.
    pub query_resave: Option<TabId>,
    /// A save that found the file changed, which the view asks about.
    pub query_conflict: Option<Conflict>,
    /// The rename an open dialog waits for.
    pub rename_watch: Option<RenameWatch>,
    table_lookup: Option<export_intents::TableLookup>,
    /// The latest copy of a grid selection.
    pub copy: CopyModel,
    pub browses: BrowsesModel,
    /// Where the columns of results come from, and the keys of those tables.
    keys: key_intents::ResultKeys,
    pub names: NameIndexes,
    pub history: HistoryModel,
    suggest: suggest_intents::SuggestData,
    results: HashMap<ResultId, ResultModel>,
    /// Objects opened or picked during this session, newest first.
    recents: Vec<RecentObject>,
    /// The latest problem worth telling the user about.
    pub notice: Option<String>,
    /// The connection whose server the notice could not accept, and the weaker way it
    /// offers for it (docs/PROJECT.md 28.1).
    pub notice_offer: Option<(ConnectionId, Retry)>,
    /// The server the offer was made about, so an edited connection is not offered it.
    pub notice_offer_server: Option<ServerEndpoint>,
    /// The tab on screen when the notice was raised.
    notice_tab: Option<TabId>,
    /// The first request made after it.
    notice_mark: u64,
    /// Set while the notice is about reaching a server.
    notice_trouble: Option<Trouble>,
    /// True once the Core's event channel closed.
    pub core_stopped: bool,
    ids: IdAllocator,
    first_tab_opened: bool,
    /// Tabs closed and not yet taken into the saved session.
    closing: Vec<TabClosing>,
    /// Explorer nodes of the last session whose connection is not in the list.
    unmatched_nodes: Vec<SavedNode>,
    connections_listed: bool,
    setting_saves: HashSet<RequestId>,
    pub folder_requests: FolderRequests,
    /// The settings the editor tabs indent by.
    pub indentation: crate::settings::IndentPreference,
    /// The style "Format SQL" writes in.
    pub format: crate::settings::format::FormatPreference,
    /// The numbers in force (docs/PROJECT.md Part 24).
    pub limits: Limits,
    /// The value viewer, one for every grid.
    pub viewer: ViewerState,
    /// A departure waiting for its transactions to end (Part 27).
    pub leaving: Option<Leaving>,
    pub transaction_notices: Vec<TransactionNotice>,
    pub implicit_question: Option<ImplicitQuestion>,
    /// A save of other settings that waits for the user to end transactions.
    pub save_to_confirm: Option<Box<ConnectionForm>>,
    /// A run asking the Core whether its parameters can have values, and its dialog.
    parameter_probe: Option<(RequestId, Box<ParameterPrompt>)>,
    /// The values dialog to open.
    pub parameter_prompt: Option<ParameterPrompt>,
    /// Tabs whose session the UI asked to release.
    releasing: HashSet<TabId>,
    /// Running tabs the user chose to roll back by closing them.
    abandoned: HashSet<TabId>,
}

impl UiState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn result(&self, id: ResultId) -> Option<&ResultModel> {
        self.results.get(&id)
    }

    /// The SQL dialect of the connection `tab` runs on.
    pub fn tab_dialect(&self, tab: TabId) -> Option<Dialect> {
        let connection = self.tabs.get(tab)?.connection;
        self.connection_dialect(connection)
    }

    fn connection_dialect(&self, connection: ConnectionId) -> Option<Dialect> {
        let kind = self.connections.get(connection)?.settings.kind();
        Some(match kind {
            DatabaseKind::Postgres => Dialect::Postgres,
            DatabaseKind::MySql => Dialect::MySql,
            DatabaseKind::Sqlite => Dialect::Sqlite,
        })
    }

    /// What the result tab says when the database ended the user's transaction by itself
    /// (docs/PROJECT.md 12.5).
    pub fn rollback_notice(&self, result: ResultId) -> Option<String> {
        let model = self.results.get(&result)?;
        if !model.outcome.as_ref()?.transaction_rolled_back {
            return None;
        }
        let database = self
            .tabs
            .get(model.tab)
            .and_then(|tab| self.connections.get(tab.connection))
            .map_or(
                crate::i18n::text("transaction.the_database"),
                |connection| kind_label(connection.settings.kind()),
            );
        Some(tr!("transaction.rolled_back", database = database))
    }

    pub fn tab_status(&self, tab: TabId) -> Option<TabStatus> {
        let tab = self.tabs.get(tab)?;
        let connection = self.connections.get(tab.connection).map(|item| item.state);
        Some(TabStatus::derive(tab.activity, tab.session, connection))
    }

    /// The connection whose state the status bar tells.
    pub fn status_connection(&self) -> Option<&ConnectionSummary> {
        self.connections.get(self.active_connection()?)
    }

    /// The connection and state of whatever tab is on screen, for the status bar.
    pub fn status_text(&self) -> String {
        if let Some(browse) = self.browses.active().and_then(|id| self.browses.get(id)) {
            let connection = self
                .connections
                .get(browse.connection)
                .map(|item| item.state);
            let status = TabStatus::derive(Activity::Idle, SessionState::NotOpen, connection);
            let name = self.browse_connection_name(browse);
            return format!("{name} · {}", status.label());
        }
        if let Some(connection) = self.browses.active_connection() {
            let state = self.connections.state_of(Some(connection));
            let status = TabStatus::derive(Activity::Idle, SessionState::NotOpen, state);
            return format!("{} · {}", self.connections.name(connection), status.label());
        }
        let shown = self.tabs.active().and_then(|tab| {
            let status = self.tab_status(tab.id)?;
            let name = self.tab_connection_name(tab);
            Some(format!("{name} · {}", status.label()))
        });
        shown.unwrap_or_else(|| tr!("status.no_open_tab"))
    }

    pub fn can_run(&self, tab: TabId) -> bool {
        self.tabs
            .get(tab)
            .is_some_and(|tab| !tab.activity.is_busy() && tab.unbound.is_none())
    }

    /// Why the tab cannot move to another connection right now. Moving closes its session.
    // @TODO: also refuse an open transaction once the contract reports one.
    pub fn connection_switch_block(&self, tab: TabId) -> Option<&'static str> {
        let tab = self.tabs.get(tab)?;
        if tab.activity.is_busy() {
            return Some(crate::i18n::text("transaction.wait"));
        }
        match tab.session {
            SessionState::InTransaction => Some(crate::i18n::text("transaction.finish")),
            SessionState::TransactionAborted => {
                Some(crate::i18n::text("transaction.roll_back_failed"))
            }
            SessionState::NotOpen | SessionState::Open | SessionState::Reset { .. } => None,
        }
    }

    pub fn tab_in_transaction(&self, tab: TabId) -> bool {
        self.tabs.get(tab).is_some_and(TabModel::in_transaction)
    }

    /// How many tabs of `connection` hold a transaction that releasing them would roll back.
    pub fn transaction_count_of(&self, connection: ConnectionId) -> usize {
        self.tabs
            .iter()
            .filter(|tab| tab.connection == connection && tab.in_transaction())
            .count()
    }

    pub fn can_cancel(&self, tab: TabId) -> bool {
        self.tabs
            .get(tab)
            .is_some_and(|tab| matches!(tab.activity, Activity::Starting(_) | Activity::Running(_)))
    }

    pub fn dismiss_notice(&mut self) {
        self.notice = None;
        self.notice_offer = None;
    }

    /// Replaces the notice; any retry offer belonged to the old one.
    pub fn show_notice(&mut self, message: String) {
        self.raise_notice(sentence(message));
    }

    /// The same for a text that already reads as it should.
    pub fn raise_notice(&mut self, message: String) {
        self.notice = Some(message);
        self.notice_offer = None;
        self.notice_tab = self.tabs.active_id();
        self.notice_mark = self.ids.next_request();
    }

    /// The next run of the tab the notice was raised on leaves it behind.
    fn dismiss_notice_of(&mut self, tab: TabId) {
        if self.notice_tab.is_none_or(|raised_on| raised_on == tab) {
            self.dismiss_notice();
        }
    }

    /// Something asked for after the notice worked, so it is old news. What succeeds but was
    /// asked for before, as the run that raised it, leaves it.
    pub(super) fn dismiss_notice_after(&mut self, request: RequestId) {
        if request.0 >= self.notice_mark {
            self.dismiss_notice();
        }
    }

    fn show_trouble(&mut self, connection: Option<ConnectionId>, message: String) {
        let message = sentence(message);
        self.notice_trouble = Some(Trouble::new(connection, &message));
        self.show_notice(message);
    }

    /// Shows an error that names no request of ours.
    fn show_error(&mut self, error: &ErrorInfo) {
        let message = crate::i18n::error_message(error);
        if trouble::is_about_reaching(&error.kind) {
            self.show_trouble(None, message);
        } else {
            self.show_notice(message);
        }
    }

    pub(super) fn report_refusal(&mut self, connection: ConnectionId, error: &ErrorInfo) {
        let Some(server) = self.server_of(connection) else {
            self.show_trouble(Some(connection), crate::i18n::error_message(error));
            return;
        };
        let server = server.clone();
        let tls = server.tls;
        let mut message = crate::certificate_texts::refusal(error, &server);
        let retry = retry_for(&error.kind, &server);
        // @NOTE: the dialog has a button for this; the status bar only has room for words.
        if error.kind == ErrorKind::TlsUnknownAuthority && tls == TlsMode::VerifyFull {
            message = format!("{message} {}", tr!("tls.edit_to_choose"));
        }
        self.notice_trouble = Some(Trouble::new(Some(connection), &message));
        self.raise_notice(message);
        self.notice_offer = retry.map(|retry| (connection, retry));
        self.notice_offer_server = Some(server);
    }

    pub fn server_of(&self, connection: ConnectionId) -> Option<&ServerEndpoint> {
        match &self.connections.get(connection)?.settings.endpoint {
            Endpoint::Server(server) => Some(server),
            Endpoint::File(_) => None,
        }
    }

    /// The notice's offer, while its connection is still the server it was made about.
    pub fn notice_retry(&self) -> Option<(ConnectionId, Retry)> {
        self.notice_offer.filter(|(connection, retry)| {
            let offered = self.notice_offer_server.as_ref();
            self.server_of(*connection)
                .is_some_and(|server| Some(server) == offered && retry.fits(server.tls))
        })
    }

    pub fn send_failed(&mut self, failure: SendFailure) {
        self.parameter_probe = None;
        self.show_notice(match failure {
            SendFailure::Full => tr!("core.not_responding"),
            SendFailure::Closed => tr!("core.unavailable"),
        });
    }

    pub fn core_stopped(&mut self) {
        self.core_stopped = true;
        if let Some(leaving) = &mut self.leaving {
            leaving.pending.clear();
            leaving.failed = true;
        }
        self.exports
            .fail_active(crate::i18n::text("core.stopped_reason"));
        self.show_notice(tr!("core.stopped"));
    }

    /// Opens a tab bound to `connection`.
    pub fn open_tab(&mut self, connection: ConnectionId) -> Option<(TabId, Vec<Command>)> {
        self.connections.get(connection)?;
        let tab = self.ids.tab();
        let saved = self.ids.saved_tab();
        self.tabs.open(tab, connection, saved);
        Some((tab, vec![Command::OpenTab { tab, connection }]))
    }

    /// The connection of the tab on screen, query or table.
    pub fn active_connection(&self) -> Option<ConnectionId> {
        let connection = self
            .browses
            .active_connection()
            .or_else(|| self.tabs.active().map(|tab| tab.connection));
        connection.filter(|connection| *connection != NO_CONNECTION)
    }

    /// The connection a new tab should use: the active tab's, else the first one.
    pub fn default_connection(&self) -> Option<ConnectionId> {
        self.tabs
            .active()
            .map(|tab| tab.connection)
            .filter(|connection| *connection != NO_CONNECTION)
            .or_else(|| self.connections.first_id())
    }

    pub fn close_tab(&mut self, tab: TabId) -> Vec<Command> {
        let Some(closed) = self.tabs.close(tab) else {
            return Vec::new();
        };
        self.remember_closing(&closed);
        let mut commands = self.forget_results(closed.results);
        self.markers.forget(tab);
        self.forget_search_path(tab);
        // @NOTE: the Core was never told about an unbound tab.
        if closed.unbound.is_none() {
            self.released(tab);
            commands.push(Command::CloseTab { tab });
        }
        commands
    }

    /// Moves a tab to another connection. The tab gets a new id because the Core binds a
    /// tab to its connection for good (docs/PROJECT.md 9.1). Refused while it runs.
    pub fn rebind_tab(
        &mut self,
        tab: TabId,
        connection: ConnectionId,
    ) -> Option<(TabId, Vec<Command>)> {
        self.connections.get(connection)?;
        let current = self.tabs.get(tab)?;
        if self.connection_switch_block(tab).is_some() || current.connection == connection {
            return None;
        }
        let fresh = self.ids.tab();
        let old = self.tabs.rebind(tab, fresh, connection)?;
        self.markers.forget(tab);
        self.forget_search_path(tab);
        let mut commands = self.forget_results(old.results);
        if old.unbound.is_none() {
            self.released(tab);
            commands.push(Command::CloseTab { tab });
        }
        commands.push(Command::OpenTab {
            tab: fresh,
            connection,
        });
        if old.portion_rows.is_some() {
            commands.push(Command::SetPortionRows {
                tab: fresh,
                rows: old.portion_rows,
            });
        }
        Some((fresh, commands))
    }

    /// Runs what `target` selects, without the user's agreement to write.
    #[cfg(test)]
    pub fn execute(&mut self, tab: TabId, script: String, target: ExecuteTarget) -> Vec<Command> {
        self.start_run(PendingExecute {
            tab,
            script,
            target,
            confirmed: false,
            allowed_commit: None,
            values: crate::state::RunValues::AS_WRITTEN,
            keep_results: false,
        })
    }

    pub fn start_run(&mut self, run: PendingExecute) -> Vec<Command> {
        let PendingExecute {
            tab,
            ref script,
            target,
            confirmed,
            allowed_commit,
            ref values,
            keep_results,
        } = run;
        let values = values.clone();
        let script = script.clone();
        self.dismiss_notice_of(tab);
        let request = self.ids.request();
        let Some(model) = self.tabs.get_mut(tab) else {
            return Vec::new();
        };
        // @NOTE: the Core was never told of an unbound tab, and the keys reach here too.
        if model.activity.is_busy() || model.unbound.is_some() {
            return Vec::new();
        }
        self.releasing.remove(&tab);
        let all = target == dbased_commands::ExecuteTarget::All;
        model.parameters.strip = values.strip(all);
        self.flow.track_execute(request, run);
        self.markers.submitted(request, tab, script.clone());
        // @NOTE: a plain run replaces the results of the last plain one only.
        let replaced = |result: &ResultId| {
            let held = self.results.get(result);
            !keep_results && held.is_none_or(|held| !held.kept)
        };
        let (stale, survivors) = std::mem::take(&mut model.results)
            .into_iter()
            .partition::<Vec<_>, _>(replaced);
        model.results = survivors;
        let kept = model
            .results
            .iter()
            .filter_map(|result| self.results.get(result));
        model.result_offset = kept.map(|result| result.number).max().unwrap_or(0);
        model.statements.clear();
        model.last_run = None;
        model.activity = Activity::Starting(request);
        let released = stale.clone().into_iter();
        let mut commands = self.forget_results(stale);
        commands.extend(released.map(|result| Command::ReleaseResult { result }));
        commands.extend(
            allowed_commit.map(|statements| Command::AllowImplicitCommit { tab, statements }),
        );
        commands.push(Command::Execute {
            parameters: values.to_parameters(),
            request,
            tab,
            script,
            target,
            confirmed,
        });
        commands
    }

    pub fn cancel(&mut self, tab: TabId) -> Vec<Command> {
        let Some(model) = self.tabs.get_mut(tab) else {
            return Vec::new();
        };
        let request = match model.activity {
            Activity::Starting(request) | Activity::Running(request) => request,
            Activity::Idle | Activity::Cancelling(_) => return Vec::new(),
        };
        model.activity = Activity::Cancelling(request);
        self.block_scroll_loading(request);
        vec![Command::Cancel { tab, request }]
    }

    /// Stops waiting for the answer to a cancel, at the price of the tab's session.
    pub fn give_up_cancel(&mut self, tab: TabId) -> Vec<Command> {
        match self.tabs.get(tab).map(|model| model.activity) {
            Some(Activity::Cancelling(request)) => {
                vec![Command::GiveUpCancel { tab, request }]
            }
            _ => Vec::new(),
        }
    }

    /// Drops results that are going away, stopping what still counts their rows.
    fn forget_results(&mut self, results: Vec<ResultId>) -> Vec<Command> {
        self.forget_origins(&results);
        results
            .into_iter()
            .filter_map(|result| self.results.remove(&result))
            .filter_map(|mut model| portion_intents::cancelled_count(&mut model))
            .collect()
    }

    /// The user closed a result panel.
    pub fn release_result(&mut self, result: ResultId) -> Vec<Command> {
        if !self.results.contains_key(&result) {
            return Vec::new();
        }
        let mut commands = self.forget_results(vec![result]);
        for tab in self.tabs.iter_ids() {
            if let Some(model) = self.tabs.get_mut(tab) {
                model.results.retain(|known| *known != result);
            }
        }
        commands.push(Command::ReleaseResult { result });
        commands
    }

    pub fn toggle_node(&mut self, key: &NodeKey) -> Vec<Command> {
        let commands = self.explorer.toggle(key, &self.connections, &mut self.ids);
        self.track_expansions(commands)
    }

    /// Opens a node whether or not it already is, connecting first if it has to.
    pub fn open_node(&mut self, key: &NodeKey) -> Vec<Command> {
        let commands = self.explorer.open(key, &self.connections, &mut self.ids);
        self.track_expansions(commands)
    }

    // @NOTE: tracked, so a missing password opens the prompt like a Connect from the toolbar.
    fn track_expansions(&mut self, commands: Vec<Command>) -> Vec<Command> {
        for command in &commands {
            if let Command::Connect { request, id, .. } = command {
                self.flow.track(
                    *request,
                    Pending::Connect {
                        connection: *id,
                        resume: Some(Resume::Expand),
                    },
                );
            }
        }
        commands
    }

    /// Reloads what the explorer shows of a connected connection, in place (docs/PROJECT.md
    /// 4.2). Also what an invalidation from the Core does.
    pub fn refresh_metadata(&mut self, connection: ConnectionId) -> Vec<Command> {
        let state = self.connections.state_of(Some(connection));
        if state != Some(ConnectionState::Connected) {
            return Vec::new();
        }
        self.names.mark_stale(connection);
        self.mark_columns_stale(connection);
        let mut commands = self.explorer.invalidate(connection, &mut self.ids);
        commands.extend(self.invalidate_details(connection));
        commands
    }

    pub fn apply(&mut self, event: Event) -> Vec<Command> {
        // @NOTE: only the arms that answer with commands return early.
        match event {
            Event::ConnectionsChanged {
                folders,
                connections,
            } => {
                self.connections.set_folders(folders);
                return self.connections_changed(connections);
            }
            Event::ConnectionSaved { request, id } => return self.connection_saved(request, id),
            Event::ConnectionsFileRead { request, plan } => {
                self.share.answer(request, ShareReply::Plan(plan));
            }
            Event::ConnectionsImported { request, counts } => {
                self.share.answer(request, ShareReply::Imported(counts));
            }
            Event::RequestCompleted { request } => {
                if self.share.answer(request, ShareReply::Exported) {
                    return Vec::new();
                }
                if self.transaction_ended(request, None) || self.load_ended(request, None) {
                    return Vec::new();
                }
                if let Some(commands) = self.history_completed(request) {
                    return commands;
                }
                if self.end_setting_save(request) || self.update_completed(request) {
                    return Vec::new();
                }
                if let Some(commands) = self.folder_request_completed(request) {
                    return commands;
                }
                return self.connection_request_completed(request);
            }
            Event::ChildrenLoaded {
                request,
                connection,
                node,
                items,
                // @TODO: said by the tree in step T2 (docs/PROJECT.md 33.8).
                limits: _,
            } => {
                if self.system_tables_loaded(request, connection, &items) {
                    return Vec::new();
                }
                return self.children_loaded(request, connection, &node, items);
            }
            Event::ColumnOriginsLoaded { request, origins } => {
                self.origins_loaded(request, origins);
            }
            Event::UpdateChecked { request, available } => self.update_checked(request, available),
            Event::UpdateProgress {
                request,
                bytes,
                total,
            } => self.update_progress(request, bytes, total),
            Event::UpdateDownloaded { request, update } => self.update_downloaded(request, update),
            Event::MetadataInvalidated { connection } => {
                return self.refresh_metadata(connection);
            }
            Event::ConnectionStateChanged { id, state } => {
                return self.connection_state_changed(id, state);
            }
            Event::RequestFailed { request, error } => {
                if self
                    .share
                    .answer(request, ShareReply::Failed(error.clone()))
                {
                    return Vec::new();
                }
                if self.transaction_ended(request, Some(&error)) {
                    return Vec::new();
                }
                if let Some(commands) = self.history_failed(request, &error) {
                    return commands;
                }
                if self.key_request_failed(request, &error) {
                    return Vec::new();
                }
                if self.viewer.failed(request, &error) || self.update_failed(request, &error) {
                    return Vec::new();
                }
                self.request_failed(request, error);
            }
            // @NOTE: a close the UI asked for was already applied when it was sent.
            Event::TabClosed { tab } => {
                self.close_tab(tab);
            }
            Event::SessionStateChanged { tab, state } => self.session_state_changed(tab, state),
            Event::ExecutionStarted {
                request,
                tab,
                statements,
            } => self.execution_started(request, tab, statements),
            Event::ResultStarted { result, columns } => self.result_started(result, columns),
            Event::ResultProgress {
                result,
                rows_buffered,
            } => self.result_progress(result, rows_buffered),
            Event::ResultFinished { result, outcome } => self.result_finished(result, outcome),
            Event::PauseEnded { result } => self.pause_ended(result),
            Event::RowsReplaced { result, columns } => self.rows_replaced(result, columns),
            Event::ExecutionFinished { request, status } => {
                self.execution_finished(request, status);
            }
            Event::BrowseOpened {
                request,
                browse,
                info,
                rows,
            } => return self.browse_opened(request, browse, info, rows),
            Event::BrowseRows {
                request,
                browse,
                rows,
            } => self.browse_rows(request, browse, rows),
            Event::BrowseSorted {
                request,
                browse,
                sort,
                rows,
            } => self.browse_sorted(request, browse, sort, rows),
            Event::ResultSorted {
                request,
                result,
                sort,
            } => self.result_sorted(request, result, sort),
            Event::BrowseStale { browse } => return self.browse_stale(browse),
            Event::BrowseClosed { browse } => {
                self.browses.close(browse);
            }
            Event::ChangesPreview {
                request,
                browse,
                sql,
            } => self.changes_previewed(request, browse, sql),
            Event::ChangesApplied {
                request,
                browse,
                outcome,
            } => return self.changes_applied(request, browse, outcome),
            // @NOTE: rows belong to the grid, which pulled them; the view layer routes them.
            Event::RowsWindow { .. } => {}
            // @NOTE: answered by the value panel, which the workspace hands them to.
            Event::ValueLoaded { .. } => {}
            Event::QuerySaved {
                request,
                file,
                stamp,
            } => self.query_saved(request, file, stamp),
            Event::QueryConflict {
                request,
                file,
                conflict,
            } => self.query_conflicted(request, file, conflict),
            Event::ValueSaved {
                request,
                path,
                bytes,
            } => self.viewer.saved(request, path, bytes),
            // @NOTE: the view layer writes the clipboard.
            Event::RowsCopied { .. } => {}
            // @NOTE: the view layer builds the index off the UI thread and installs it.
            Event::ObjectNamesLoaded { .. } => {}
            // @NOTE: the view layer asks before it deletes anything.
            Event::HistoryOverLimits { .. } => {}
            Event::ColumnsLoaded {
                request,
                connection,
                tables,
            } => return self.columns_loaded(request, connection, tables),
            Event::DetailsLoaded { request, details } => self.details_loaded(request, details),
            Event::HistoryLoaded { request, page } => return self.history_loaded(request, page),
            Event::SearchPathChanged { tab, schemas } => self.set_search_path(tab, schemas),
            Event::TransactionChanged { tab, transaction } => {
                self.transaction_changed(tab, transaction);
            }
            Event::ChangesLost { tab, statements } => self.changes_lost(tab, statements),
            Event::SessionReplaced { tab } => self.session_replaced(tab),
            Event::ExportProgress {
                request,
                rows_written,
                bytes_written,
            } => self.exports.progress(request, rows_written, bytes_written),
            Event::ExportFinished {
                request,
                status,
                rows_written,
                bytes_written,
                notes,
            } => self
                .exports
                .finished(request, status, rows_written, bytes_written, notes),
            Event::SourceTableLoaded { request, table } => self.source_table_loaded(request, table),
            Event::RowsCounted { request, outcome } => self.rows_counted(request, outcome),
            Event::Error { error } => self.show_error(&error),
        }
        Vec::new()
    }

    fn connection_saved(&mut self, request: RequestId, id: ConnectionId) -> Vec<Command> {
        match self.flow.saved(request, id) {
            Some(connection) => self.connect(connection),
            None => Vec::new(),
        }
    }

    fn connection_state_changed(
        &mut self,
        id: ConnectionId,
        state: ConnectionState,
    ) -> Vec<Command> {
        self.connections.set_state(id, state);
        if state == ConnectionState::Disconnected {
            self.explorer.forget_connection(id);
            self.names.forget(id);
            self.forget_columns(id);
            self.suggestion_data_changed();
            self.mark_details_stale(id);
        }
        if state != ConnectionState::Connected {
            return Vec::new();
        }
        let notice = self.notice.as_deref();
        if self
            .notice_trouble
            .as_ref()
            .is_some_and(|trouble| trouble.ends_with(id, notice))
        {
            self.dismiss_notice();
        }
        let mut commands = self.explorer.open_remembered(id, &mut self.ids);
        commands.extend(self.reload_active(id));
        commands
    }

    fn children_loaded(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        node: &MetadataNode,
        items: Vec<MetadataItem>,
    ) -> Vec<Command> {
        if !self
            .explorer
            .apply_children(request, connection, node, items)
        {
            return Vec::new();
        }
        let mut commands =
            self.explorer
                .open_default_schema(connection, node, &self.connections, &mut self.ids);
        commands.extend(
            self.explorer
                .load_expanded_under(connection, node, &mut self.ids),
        );
        commands.extend(self.explorer.continue_reveal(&mut self.ids));
        commands
    }

    fn session_replaced(&mut self, tab: TabId) {
        if let Some(model) = self.tabs.get(tab) {
            self.show_notice(tr!("tab.session_replaced", tab = model.title));
        }
    }

    fn session_state_changed(&mut self, tab: TabId, state: SessionState) {
        if let Some(model) = self.tabs.get_mut(tab) {
            model.session = state;
        }
        if matches!(state, SessionState::NotOpen | SessionState::Reset { .. }) {
            self.forget_search_path(tab);
        }
    }

    fn result_progress(&mut self, result: ResultId, rows_buffered: u64) {
        if let Some(model) = self.results.get_mut(&result) {
            model.rows_buffered = rows_buffered;
        }
    }

    fn result_finished(&mut self, result: ResultId, outcome: ResultOutcome) {
        if let Some(error) = &outcome.error {
            self.mark_error(result, error);
        }
        if let Some(model) = self.results.get_mut(&result) {
            model.had_more |= matches!(
                outcome.status,
                ResultStatus::Paused | ResultStatus::MoreRows
            );
            model.outcome = Some(outcome);
        }
    }

    fn pause_ended(&mut self, result: ResultId) {
        let outcome = self
            .results
            .get_mut(&result)
            .and_then(|model| model.outcome.as_mut());
        if let Some(outcome) = outcome {
            outcome.status = ResultStatus::MoreRows;
        }
    }

    // @NOTE: the outcome stays until the one of the new run follows.
    fn rows_replaced(&mut self, result: ResultId, columns: Vec<ColumnMeta>) {
        if let Some(model) = self.results.get_mut(&result) {
            // @NOTE: an order by position means nothing over other columns.
            if model.columns != columns {
                model.order.sort = None;
            }
            model.columns = columns;
            model.replaced += 1;
        }
    }

    fn execution_finished(&mut self, request: RequestId, status: ExecutionStatus) {
        if status == ExecutionStatus::Completed {
            self.dismiss_notice_after(request);
        }
        self.flow.take_execute(request);
        self.markers.finished(request);
        if let Some(model) = self.tabs.by_request_mut(request) {
            model.activity = Activity::Idle;
            model.last_run = Some(LastRun::from_status(&status));
        }
    }

    fn connections_changed(&mut self, connections: Vec<ConnectionSummary>) -> Vec<Command> {
        self.connections.replace(connections);
        self.explorer.retain_connections(&self.connections);
        self.names.retain(&self.connections);
        self.retain_columns();
        let restored = self.bind_restored();
        if self.first_tab_opened {
            return restored;
        }
        let Some(first) = self.connections.first_id() else {
            return Vec::new();
        };
        self.first_tab_opened = true;
        self.open_tab(first)
            .map(|(_, commands)| commands)
            .unwrap_or_default()
    }

    fn request_failed(&mut self, request: RequestId, error: ErrorInfo) {
        if self.end_setting_save(request) {
            let reason = crate::i18n::error_message(&error);
            self.show_notice(tr!("settings.not_saved", error = reason));
            return;
        }
        if self.query_write_failed(request) {
            let message = crate::i18n::error_message(&error);
            // @NOTE: a rename dialog that is still open says it itself.
            if !self.answer_rename(request, Err(sentence(message.clone()))) {
                self.show_notice(message);
            }
            return;
        }
        if self.parameter_probe_failed(request, &error) {
            return;
        }
        if self.folder_request_failed(request, &error) {
            return;
        }
        if self
            .exports
            .failed(request, &crate::i18n::error_message(&error))
        {
            return;
        }
        if self.end_table_lookup(request) {
            return;
        }
        if self.result_sort_failed(request, &error) {
            return;
        }
        let message = crate::i18n::error_message(&error);
        if self.load_ended(request, Some(message.clone())) || self.count_failed(request, message) {
            return;
        }
        if self
            .copy
            .failed(request, crate::i18n::error_message(&error))
        {
            return;
        }
        if self.detail_request_failed(request, &error) {
            return;
        }
        if self.browse_request_failed(request, &error) {
            return;
        }
        // @NOTE: the search box says so itself; no notice.
        if self.names.fail(request, &error) {
            self.suggestion_data_changed();
            return;
        }
        if self.suggestion_request_failed(request, &error) {
            return;
        }
        // @NOTE: an expansion that could not connect leaves its node closed, as the Core's
        // `Disconnected` does, so the next expand starts over.
        if let Some(connection) = self.flow.expanding(request) {
            self.explorer.forget_connection(connection);
        }
        let connecting = self.flow.connecting(request);
        // @NOTE: said on the tab, where it stays if the question that follows is cancelled.
        if let Some(tab) = self.flow.waiting_tab(request)
            && let Some(model) = self.tabs.get_mut(tab)
        {
            model.last_run = Some(LastRun::from_error(&error));
        }
        let expanding = self.flow.expanding(request).is_some();
        let saved = connecting.map(|connection| self.saved_secrets(connection));
        let outcome = self.flow.failed(request, &error, saved.unwrap_or_default());
        // @NOTE: after a question, the reveal goes on once it is answered.
        if expanding && !self.flow.questions.is_asking() {
            self.explorer.end_reveal();
        }
        match outcome {
            Some(Outcome::Notice(message)) => match connecting {
                Some(connection) => {
                    self.background.connect_failed(connection, &message);
                    self.show_trouble(Some(connection), message);
                }
                None => self.show_notice(message),
            },
            Some(Outcome::Refused { connection, error }) => {
                let message = crate::i18n::error_message(&error);
                self.background.connect_failed(connection, &message);
                self.report_refusal(connection, &error);
            }
            Some(_) => {}
            None => self.execution_request_failed(request, error),
        }
    }

    /// What a connect of `connection` sends by itself. Nothing for one that is connected: a
    /// refusal then is not about a secret a new connect would replace.
    fn saved_secrets(&self, connection: ConnectionId) -> ssh_flow::Saved {
        let summary = self.connections.get(connection);
        let state = self.connections.state_of(Some(connection));
        let connected = state == Some(ConnectionState::Connected);
        match summary.filter(|_| !connected) {
            Some(summary) => ssh_flow::Saved {
                password: summary.password_saved,
                ssh: summary.ssh_secret_saved,
            },
            None => ssh_flow::Saved::default(),
        }
    }

    fn execution_request_failed(&mut self, request: RequestId, error: ErrorInfo) {
        let execute = self.flow.take_execute(request);
        self.markers.finished(request);
        if let ErrorKind::ImplicitCommit { statements } = error.kind
            && let Some(run) = execute.clone()
        {
            if let Some(model) = self.tabs.by_request_mut(request) {
                model.activity = Activity::Idle;
            }
            self.ask_about_implicit_commit(run, statements);
            return;
        }
        let bound = self.tabs.by_request_mut(request);
        if let Some(connection) = bound.map(|model| {
            model.last_run = Some(LastRun::from_error(&error));
            model.connection
        }) {
            let saved = self.saved_secrets(connection);
            if let Some(execute) = execute {
                let target = ssh_flow::Target::Connect {
                    connection,
                    resume: Some(Resume::Execute(execute)),
                };
                let typed = Default::default();
                if self.flow.questions.ask(&error, target, typed, saved) {
                    if let Some(model) = self.tabs.by_request_mut(request) {
                        model.activity = Activity::Idle;
                    }
                    return;
                }
            }
        }
        if let Some(model) = self.tabs.by_request_mut(request) {
            model.activity = Activity::Idle;
            let connection = model.connection;
            model.last_run = Some(LastRun::from_error(&error));
            if is_refusal(&error.kind) {
                self.report_refusal(connection, &error);
            }
            return;
        }
        match self.explorer.apply_failure(request, &error) {
            Some(LoadFailure::RefreshFailed) => {
                self.show_notice(tr!(
                    "error.explorer_refresh",
                    message = crate::i18n::error_message(&error)
                ));
            }
            Some(_) => {}
            None => self.show_notice(crate::i18n::error_message(&error)),
        }
    }

    fn execution_started(
        &mut self,
        request: RequestId,
        tab: TabId,
        statements: Vec<StatementSpan>,
    ) {
        let Some(model) = self.tabs.get_mut(tab) else {
            return;
        };
        if model.activity.request() != Some(request) {
            return;
        }
        if let Activity::Starting(_) = model.activity {
            model.activity = Activity::Running(request);
        }
        model.statements = statements;
    }

    fn mark_error(&mut self, result: ResultId, error: &DatabaseError) {
        let Some(tab) = self.tabs.by_request_mut(result.request) else {
            return;
        };
        let statement = tab
            .statements
            .iter()
            .find(|statement| statement.index == result.statement);
        if let Some(statement) = statement {
            self.markers.failed(result.request, *statement, error);
        }
    }

    fn result_started(&mut self, result: ResultId, columns: Vec<ColumnMeta>) {
        let Some(tab) = self.tabs.by_request_mut(result.request) else {
            return;
        };
        let mut model = ResultModel::new(result, tab.id, columns);
        model.origin = result_origin(tab, &self.flow, result);
        let run = self.flow.execution(result.request);
        model.kept = run.is_some_and(|run| run.keep_results);
        model.number += tab.result_offset;
        tab.results.push(result);
        let origin = model.origin.as_ref();
        model.countable =
            origin.is_some_and(|origin| self.result_countable(model.tab, &origin.sql));
        self.results.insert(result, model);
    }
}

/// The text of the statement behind `result`, cut from the script that was submitted.
fn result_origin(tab: &TabModel, flow: &ConnectionFlow, result: ResultId) -> Option<ResultOrigin> {
    let statement = tab
        .statements
        .iter()
        .find(|statement| statement.index == result.statement)?;
    let run = flow.execution(result.request)?;
    let sql = run.script.get(statement.start..statement.end)?;
    Some(ResultOrigin {
        connection: tab.connection,
        tab: Some(tab.id),
        sql: sql.to_string(),
        values: run.values.clone(),
    })
}
