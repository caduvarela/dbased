use std::path::PathBuf;

use dbased_commands::{
    ConnectionId, ConnectionState, ErrorInfo, ErrorKind, ExecutionStatus, FileStamp, RequestId,
    ResultId, SavedConnection, SavedTabId, SessionResetReason, SessionState, StatementSpan, TabId,
    TransactionEnd, TransactionMode,
};

use super::parameters::TabParameters;
use super::{OpenTransaction, connections::state_label};

/// Where a tab is in its run cycle. The request is the `Execute` being served.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Idle,
    /// `Execute` sent, `ExecutionStarted` not yet seen.
    Starting(RequestId),
    Running(RequestId),
    /// `Cancel` sent; the execution still ends with its own `ExecutionFinished`.
    Cancelling(RequestId),
}

impl Activity {
    pub fn request(&self) -> Option<RequestId> {
        match self {
            Activity::Idle => None,
            Activity::Starting(request)
            | Activity::Running(request)
            | Activity::Cancelling(request) => Some(*request),
        }
    }

    pub fn is_busy(&self) -> bool {
        !matches!(self, Activity::Idle)
    }
}

/// How the last execution of a tab ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LastRun {
    Completed,
    StoppedOnError {
        statement: u32,
    },
    Cancelled {
        statement: u32,
    },
    Failed {
        message: String,
    },
    /// The script held no statement: not a failure worth naming one.
    NothingToRun,
}

/// A lost tunnel says why it was lost, not what became of the statement.
fn aborted_message(error: &ErrorInfo) -> String {
    let message = crate::i18n::error_message(error);
    if !matches!(error.kind, ErrorKind::SshLost(_)) {
        return message;
    }
    let message = message.trim_end_matches('.');
    format!("{message}. {}", crate::i18n::text("error.may_have_run"))
}

impl LastRun {
    pub fn from_error(error: &ErrorInfo) -> Self {
        if error.kind == ErrorKind::EmptyScript {
            return Self::NothingToRun;
        }
        Self::Failed {
            message: crate::i18n::error_message(error),
        }
    }

    pub fn from_status(status: &ExecutionStatus) -> Self {
        match status {
            ExecutionStatus::Completed => LastRun::Completed,
            ExecutionStatus::StoppedOnError { statement } => LastRun::StoppedOnError {
                statement: *statement,
            },
            ExecutionStatus::Cancelled { statement } => LastRun::Cancelled {
                statement: *statement,
            },
            ExecutionStatus::Aborted { error, .. } => LastRun::Failed {
                message: aborted_message(error),
            },
        }
    }

    pub fn label(&self) -> String {
        match self {
            LastRun::Completed => tr!("tab.done"),
            LastRun::StoppedOnError { statement } => {
                tr!("tab.stopped_at", statement = statement + 1)
            }
            LastRun::Cancelled { statement } => {
                tr!("tab.cancelled_at", statement = statement + 1)
            }
            LastRun::Failed { message } => tr!("tab.failed", message = message),
            LastRun::NothingToRun => tr!("tab.nothing_to_run"),
        }
    }
}

/// What the tab's status chip says (docs/PROJECT.md 9.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabStatus {
    NotConnected,
    Connecting,
    Connected,
    Running,
    Cancelling,
    InTransaction,
    TransactionAborted,
    SessionReset(SessionResetReason),
}

impl TabStatus {
    /// Whether the toolbar should spell it out; a connected tab needs no words.
    pub fn needs_attention(self) -> bool {
        self != TabStatus::Connected
    }

    pub fn label(&self) -> &'static str {
        match self {
            TabStatus::NotConnected => state_label(ConnectionState::Disconnected),
            TabStatus::Connecting => state_label(ConnectionState::Connecting),
            TabStatus::Connected => state_label(ConnectionState::Connected),
            TabStatus::Running => crate::i18n::text("tab.running"),
            TabStatus::Cancelling => crate::i18n::text("tab.cancelling"),
            TabStatus::InTransaction => crate::i18n::text("tab.in_transaction"),
            TabStatus::TransactionAborted => crate::i18n::text("tab.transaction_aborted"),
            TabStatus::SessionReset(_) => crate::i18n::text("tab.session_reset"),
        }
    }

    pub fn derive(
        activity: Activity,
        session: SessionState,
        connection: Option<ConnectionState>,
    ) -> Self {
        let connecting = connection == Some(ConnectionState::Connecting);
        match activity {
            Activity::Cancelling(_) => return TabStatus::Cancelling,
            Activity::Starting(_) | Activity::Running(_) if connecting => {
                return TabStatus::Connecting;
            }
            Activity::Starting(_) | Activity::Running(_) => return TabStatus::Running,
            Activity::Idle => {}
        }
        match session {
            // @NOTE: a tab session opens on its first run; until then the connection speaks.
            SessionState::NotOpen if connection == Some(ConnectionState::Connected) => {
                TabStatus::Connected
            }
            SessionState::NotOpen if connecting => TabStatus::Connecting,
            SessionState::NotOpen => TabStatus::NotConnected,
            SessionState::Open => TabStatus::Connected,
            SessionState::InTransaction => TabStatus::InTransaction,
            SessionState::TransactionAborted => TabStatus::TransactionAborted,
            SessionState::Reset { reason } => TabStatus::SessionReset(reason),
        }
    }
}

/// The connection of a restored tab that has none yet; no saved connection has this id.
pub const NO_CONNECTION: ConnectionId = ConnectionId(0);

/// A restored tab the Core was not told about: its connection is unknown, gone, or the list
/// of connections has not arrived (docs/PROJECT.md 18.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unbound {
    /// What the tab was on, kept so that it is saved again.
    pub saved: Option<SavedConnection>,
}

/// One editor tab, bound to one connection with its own session (docs/PROJECT.md 9.1).
#[derive(Debug, Clone, PartialEq)]
pub struct TabModel {
    pub id: TabId,
    pub connection: ConnectionId,
    pub title: String,
    /// What the title counts, so that it can be written again in another language.
    pub number: u64,
    /// The name the user gave the tab, in place of "Query N".
    pub name: Option<String>,
    /// The file the text was saved to.
    pub file: Option<PathBuf>,
    /// What that file held when this tab last wrote it, to notice changes made elsewhere.
    pub file_stamp: Option<FileStamp>,
    /// Names the tab's text in the saved session; unlike `id` it never changes.
    pub saved: SavedTabId,
    pub unbound: Option<Unbound>,
    pub session: SessionState,
    pub activity: Activity,
    pub statements: Vec<StatementSpan>,
    /// Results of the current (or last) execution, in statement order.
    pub results: Vec<ResultId>,
    /// What the results of the current run are numbered after, when earlier ones are kept.
    pub result_offset: u32,
    pub last_run: Option<LastRun>,
    pub transaction: Option<OpenTransaction>,
    /// This tab's own transaction mode; `None` follows the connection.
    pub mode: Option<TransactionMode>,
    /// The commit or rollback in flight, whose request `activity` holds.
    pub ending: Option<TransactionEnd>,
    /// The rows of a portion the user chose for this tab; `None` follows the setting.
    pub portion_rows: Option<u64>,
    /// What is remembered of the values of `:name` parameters.
    pub parameters: TabParameters,
}

impl TabModel {
    pub fn new(id: TabId, connection: ConnectionId, title: String) -> Self {
        Self {
            id,
            connection,
            title,
            number: 0,
            name: None,
            file: None,
            file_stamp: None,
            saved: SavedTabId(0),
            unbound: None,
            session: SessionState::NotOpen,
            activity: Activity::Idle,
            statements: Vec::new(),
            results: Vec::new(),
            result_offset: 0,
            last_run: None,
            transaction: None,
            mode: None,
            ending: None,
            portion_rows: None,
            parameters: TabParameters::default(),
        }
    }

    /// The name given, else the file's, else "Query N".
    pub fn retitle(&mut self) {
        let file_name = self.file.as_ref().and_then(|file| file.file_stem());
        self.title = match (&self.name, file_name) {
            (Some(name), _) => name.clone(),
            (None, Some(stem)) => stem.to_string_lossy().into_owned(),
            (None, None) => tr!("tab.title", number = self.number),
        };
    }

    /// The tab's text is in `file` from now on, and is named after it. A rename brings no
    /// stamp: what the file holds did not change.
    pub fn saved_to(&mut self, file: PathBuf, stamp: Option<FileStamp>) {
        self.file = Some(file);
        self.file_stamp = stamp.or(self.file_stamp);
        self.name = None;
        self.retitle();
    }

    pub fn rename(&mut self, name: String) {
        self.name = Some(name);
        self.retitle();
    }

    /// Whether releasing the session would roll work back. An aborted transaction counts: a
    /// savepoint can still recover what it holds.
    pub fn in_transaction(&self) -> bool {
        self.transaction.is_some()
            || matches!(
                self.session,
                SessionState::InTransaction | SessionState::TransactionAborted
            )
    }

    /// Only a rollback works.
    pub fn is_aborted(&self) -> bool {
        self.session == SessionState::TransactionAborted
            || self.transaction.is_some_and(|open| open.info.aborted)
    }
}

/// The open editor tabs, in tab-bar order.
#[derive(Debug, Default)]
pub struct TabsModel {
    tabs: Vec<TabModel>,
    active: Option<TabId>,
    titled: u64,
}

impl TabsModel {
    /// Writes every title again, after the language changed.
    pub fn retitle(&mut self) {
        for tab in &mut self.tabs {
            tab.retitle();
        }
    }

    pub fn open(&mut self, id: TabId, connection: ConnectionId, saved: SavedTabId) {
        self.titled += 1;
        self.push(id, connection, self.titled, saved);
    }

    /// A tab of an earlier run, under the number it had unless another tab has it.
    pub fn restore(&mut self, id: TabId, number: u64, saved: SavedTabId, unbound: Unbound) {
        let taken = number == 0 || self.tabs.iter().any(|tab| tab.number == number);
        let number = if taken { self.titled + 1 } else { number };
        self.titled = self.titled.max(number);
        self.push(id, NO_CONNECTION, number, saved);
        if let Some(tab) = self.get_mut(id) {
            tab.unbound = Some(unbound);
        }
    }

    fn push(&mut self, id: TabId, connection: ConnectionId, number: u64, saved: SavedTabId) {
        let title = tr!("tab.title", number = number);
        let mut tab = TabModel::new(id, connection, title);
        tab.number = number;
        tab.saved = saved;
        self.tabs.push(tab);
        self.active = Some(id);
    }

    /// Gives every unbound tab whose connection is in the list its connection, and returns
    /// which.
    pub fn bind(
        &mut self,
        is_listed: impl Fn(&SavedConnection) -> bool,
    ) -> Vec<(TabId, ConnectionId)> {
        let mut bound = Vec::new();
        for tab in &mut self.tabs {
            let listed = tab
                .unbound
                .as_ref()
                .and_then(|unbound| unbound.saved.as_ref())
                .filter(|saved| is_listed(saved));
            if let Some(saved) = listed {
                tab.connection = saved.id;
                tab.unbound = None;
                bound.push((tab.id, tab.connection));
            }
        }
        bound
    }

    pub fn close(&mut self, id: TabId) -> Option<TabModel> {
        let position = self.tabs.iter().position(|tab| tab.id == id)?;
        let closed = self.tabs.remove(position);
        if self.active == Some(id) {
            let neighbour = position.min(self.tabs.len().saturating_sub(1));
            self.active = self.tabs.get(neighbour).map(|tab| tab.id);
        }
        Some(closed)
    }

    pub fn get(&self, id: TabId) -> Option<&TabModel> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut TabModel> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &TabModel> {
        self.tabs.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut TabModel> {
        self.tabs.iter_mut()
    }

    pub fn iter_ids(&self) -> Vec<TabId> {
        self.tabs.iter().map(|tab| tab.id).collect()
    }

    /// Gives the tab a new id and connection, keeping its place and title. The old model
    /// is returned so the caller can release what it held.
    pub fn rebind(
        &mut self,
        old: TabId,
        fresh: TabId,
        connection: ConnectionId,
    ) -> Option<TabModel> {
        let tab = self.get_mut(old)?;
        let previous = tab.clone();
        tab.id = fresh;
        tab.connection = connection;
        tab.unbound = None;
        tab.session = SessionState::NotOpen;
        tab.statements.clear();
        tab.results.clear();
        tab.last_run = None;
        tab.transaction = None;
        tab.mode = None;
        tab.ending = None;
        if self.active == Some(old) {
            self.active = Some(fresh);
        }
        Some(previous)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn active(&self) -> Option<&TabModel> {
        self.active.and_then(|id| self.get(id))
    }

    pub fn active_id(&self) -> Option<TabId> {
        self.active
    }

    pub fn set_active(&mut self, id: TabId) {
        if self.get(id).is_some() {
            self.active = Some(id);
        }
    }

    /// The tab whose current execution is `request`.
    pub fn by_request_mut(&mut self, request: RequestId) -> Option<&mut TabModel> {
        self.tabs
            .iter_mut()
            .find(|tab| tab.activity.request() == Some(request))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_activates_and_titles_count_up() {
        let mut tabs = TabsModel::default();
        tabs.open(TabId(1), ConnectionId(1), SavedTabId(1));
        tabs.open(TabId(2), ConnectionId(1), SavedTabId(2));
        assert_eq!(tabs.active_id(), Some(TabId(2)));
        assert_eq!(
            tabs.get(TabId(1)).map(|tab| tab.title.as_str()),
            Some("Query 1")
        );
        assert_eq!(
            tabs.get(TabId(2)).map(|tab| tab.title.as_str()),
            Some("Query 2")
        );
    }

    #[test]
    fn closing_the_active_tab_activates_a_neighbour() {
        let mut tabs = TabsModel::default();
        tabs.open(TabId(1), ConnectionId(1), SavedTabId(1));
        tabs.open(TabId(2), ConnectionId(1), SavedTabId(2));
        tabs.open(TabId(3), ConnectionId(1), SavedTabId(3));
        tabs.set_active(TabId(2));
        tabs.close(TabId(2));
        assert_eq!(tabs.active_id(), Some(TabId(3)));
        tabs.close(TabId(3));
        assert_eq!(tabs.active_id(), Some(TabId(1)));
        tabs.close(TabId(1));
        assert_eq!(tabs.active_id(), None);
    }

    #[test]
    fn status_follows_activity_then_session() {
        let idle = Activity::Idle;
        let running = Activity::Running(RequestId(1));
        assert_eq!(
            TabStatus::derive(
                idle,
                SessionState::NotOpen,
                Some(ConnectionState::Disconnected)
            ),
            TabStatus::NotConnected
        );
        assert_eq!(
            TabStatus::derive(
                idle,
                SessionState::NotOpen,
                Some(ConnectionState::Connected)
            ),
            TabStatus::Connected
        );
        assert_eq!(
            TabStatus::derive(idle, SessionState::Open, Some(ConnectionState::Connected)),
            TabStatus::Connected
        );
        assert_eq!(
            TabStatus::derive(
                running,
                SessionState::Open,
                Some(ConnectionState::Connected)
            ),
            TabStatus::Running
        );
        assert_eq!(
            TabStatus::derive(
                running,
                SessionState::NotOpen,
                Some(ConnectionState::Connecting)
            ),
            TabStatus::Connecting
        );
        assert_eq!(
            TabStatus::derive(Activity::Cancelling(RequestId(1)), SessionState::Open, None),
            TabStatus::Cancelling
        );
        assert_eq!(
            TabStatus::derive(idle, SessionState::TransactionAborted, None),
            TabStatus::TransactionAborted
        );
    }

    #[test]
    fn only_a_connected_tab_goes_without_a_status_chip() {
        assert!(!TabStatus::Connected.needs_attention());
        assert!(TabStatus::NotConnected.needs_attention());
        assert!(TabStatus::Running.needs_attention());
        assert!(TabStatus::TransactionAborted.needs_attention());
    }

    #[test]
    fn last_run_labels_are_one_based() {
        assert_eq!(
            LastRun::StoppedOnError { statement: 1 }.label(),
            "Stopped at statement 2"
        );
    }
}
