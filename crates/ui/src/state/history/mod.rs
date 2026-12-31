//! What the Query History dialog shows (docs/PROJECT.md 20.2, 20.3): the pages received, one
//! search in flight at a time, and what became of deleting, clearing and turning it off.

mod text;

#[cfg(test)]
mod tests;

use std::{collections::HashMap, fmt, rc::Rc};

use dbased_commands::{
    Command, ErrorInfo, ErrorKind, HistoryCursor, HistoryEntry, HistoryNotice, HistoryPage,
    HistoryQuery, LocalTime, RequestId, SavedConnection,
};

pub use text::{Line, first_match, preview, words};

/// An entry with its row, written once when it arrives.
#[derive(PartialEq, Eq)]
pub struct HistoryRow {
    pub entry: HistoryEntry,
    pub line: Line,
}

/// What a request that changes the history asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryChange {
    Delete,
    Clear,
    Keeping(bool),
}

/// What the dialog's body is.
#[derive(Debug, PartialEq, Eq)]
pub enum HistoryContent<'a> {
    Off,
    /// The first answer has not arrived.
    Loading,
    Failed(&'a ErrorInfo),
    Empty,
    NoMatch,
    Rows,
}

struct Searching {
    request: RequestId,
    text: String,
    connection: Option<SavedConnection>,
    after: Option<HistoryCursor>,
}

pub struct HistoryModel {
    keeping: bool,
    text: String,
    connection: Option<SavedConnection>,
    rows: Vec<Rc<HistoryRow>>,
    next: Option<HistoryCursor>,
    connections: Vec<SavedConnection>,
    now: Option<LocalTime>,
    notice: Option<HistoryNotice>,
    selected: usize,
    searching: Option<Searching>,
    /// The entries changed after the search in flight was sent.
    outdated: bool,
    search_failure: Option<ErrorInfo>,
    /// Why the last deletion or clearing did not happen.
    change_failure: Option<ErrorInfo>,
    /// Why the entries are still there although the history was turned off.
    leftover: Option<ErrorInfo>,
    changes: HashMap<RequestId, HistoryChange>,
    /// Grows whenever the rows start over, so the view scrolls back to the top.
    revision: u64,
}

// @NOTE: the search text and the rows are SQL, which is never printed.
impl fmt::Debug for HistoryModel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HistoryModel")
            .field("keeping", &self.keeping)
            .field("rows", &self.rows.len())
            .finish()
    }
}

impl Default for HistoryModel {
    fn default() -> Self {
        Self {
            keeping: true,
            text: String::new(),
            connection: None,
            rows: Vec::new(),
            next: None,
            connections: Vec::new(),
            now: None,
            notice: None,
            selected: 0,
            searching: None,
            outdated: false,
            search_failure: None,
            change_failure: None,
            leftover: None,
            changes: HashMap::new(),
            revision: 0,
        }
    }
}

impl HistoryModel {
    pub fn keeping(&self) -> bool {
        self.keeping
    }

    /// The `[history] keep` of the config file, read at startup.
    pub fn set_keeping(&mut self, keeping: bool) {
        self.keeping = keeping;
    }

    pub fn content(&self) -> HistoryContent<'_> {
        if !self.keeping {
            return HistoryContent::Off;
        }
        if !self.rows.is_empty() {
            return HistoryContent::Rows;
        }
        if let Some(failure) = &self.search_failure {
            return HistoryContent::Failed(failure);
        }
        if self.now.is_none() || self.searching.is_some() && self.next.is_some() {
            return HistoryContent::Loading;
        }
        if self.text.trim().is_empty() && self.connection.is_none() {
            HistoryContent::Empty
        } else {
            HistoryContent::NoMatch
        }
    }

    pub fn rows(&self) -> &[Rc<HistoryRow>] {
        &self.rows
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn selected_row(&self) -> Option<&Rc<HistoryRow>> {
        self.rows.get(self.selected)
    }

    pub fn select(&mut self, index: usize) {
        self.selected = index.min(self.rows.len().saturating_sub(1));
    }

    /// The words of what is searched, for marking them.
    pub fn words(&self) -> Vec<String> {
        words(&self.text)
    }

    pub fn connection(&self) -> Option<&SavedConnection> {
        self.connection.as_ref()
    }

    pub fn connections(&self) -> &[SavedConnection] {
        &self.connections
    }

    pub fn now(&self) -> Option<LocalTime> {
        self.now
    }

    pub fn notice(&self) -> Option<&HistoryNotice> {
        self.notice.as_ref()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// A failure to say under rows that are still shown, or after a deletion or clearing.
    pub fn failure(&self) -> Option<&ErrorInfo> {
        let search = self
            .search_failure
            .as_ref()
            .filter(|_| !self.rows.is_empty());
        self.change_failure.as_ref().or(search)
    }

    pub fn change_failure(&self) -> Option<&ErrorInfo> {
        self.change_failure.as_ref()
    }

    pub fn leftover(&self) -> Option<&ErrorInfo> {
        self.leftover.as_ref()
    }

    /// A newly opened dialog starts with nothing typed or filtered.
    pub fn open(&mut self) {
        self.text.clear();
        self.connection = None;
        self.rows.clear();
        self.next = None;
        self.connections.clear();
        self.now = None;
        self.notice = None;
        self.selected = 0;
        self.searching = None;
        self.outdated = false;
        self.search_failure = None;
        self.change_failure = None;
        self.revision += 1;
    }

    /// True when the text differs, so a search is due.
    pub fn ask(&mut self, text: &str) -> bool {
        if self.text == text {
            return false;
        }
        self.text = text.to_string();
        true
    }

    /// True when the filter differs, so a search is due.
    pub fn filter(&mut self, connection: Option<SavedConnection>) -> bool {
        if self.connection == connection {
            return false;
        }
        self.connection = connection;
        true
    }

    /// The first page of what is asked. `None` while a search is in flight, whose answer
    /// then asks again, or with the history off.
    pub fn first_page(&mut self, request: RequestId) -> Option<Command> {
        if !self.keeping || self.searching.is_some() {
            return None;
        }
        self.outdated = false;
        Some(self.send(request, None))
    }

    /// Whether the rows are those of `text`, or never will be.
    pub fn has_answer_for(&self, text: &str) -> bool {
        let first_page_pending = self
            .searching
            .as_ref()
            .is_some_and(|sent| sent.after.is_none());
        !self.keeping || self.search_failure.is_some() || (self.text == text && !first_page_pending)
    }

    pub fn has_more(&self) -> bool {
        self.keeping
            && self.next.is_some()
            && self.searching.is_none()
            && self.search_failure.is_none()
    }

    pub fn next_page(&mut self, request: RequestId) -> Option<Command> {
        if !self.has_more() {
            return None;
        }
        Some(self.send(request, self.next))
    }

    fn send(&mut self, request: RequestId, after: Option<HistoryCursor>) -> Command {
        self.searching = Some(Searching {
            request,
            text: self.text.clone(),
            connection: self.connection.clone(),
            after,
        });
        let query = HistoryQuery {
            text: self.text.clone(),
            connection: self.connection.clone(),
            after,
        };
        Command::SearchHistory { request, query }
    }

    /// The answer of the search in flight, unless something newer is asked already. True
    /// when another first page must be asked.
    pub fn loaded(&mut self, request: RequestId, page: HistoryPage) -> bool {
        let Some(sent) = self.answered(request) else {
            return false;
        };
        if self.is_late(&sent) {
            return true;
        }
        self.search_failure = None;
        self.now = Some(page.now);
        self.notice = page.notice;
        self.next = page.next;
        if sent.after.is_none() {
            self.rows.clear();
            self.connections = page.connections;
            self.revision += 1;
        }
        self.append(page.entries);
        self.select(self.selected);
        false
    }

    /// Like `loaded`, for a search that failed.
    pub fn search_failed(&mut self, request: RequestId, error: &ErrorInfo) -> Option<bool> {
        let sent = self.answered(request)?;
        if self.is_late(&sent) {
            return Some(true);
        }
        if sent.after.is_none() {
            self.rows.clear();
            self.next = None;
        }
        self.search_failure = Some(error.clone());
        Some(false)
    }

    fn answered(&mut self, request: RequestId) -> Option<Searching> {
        self.searching.take_if(|sent| sent.request == request)
    }

    fn is_late(&self, sent: &Searching) -> bool {
        self.outdated || sent.text != self.text || sent.connection != self.connection
    }

    fn append(&mut self, entries: Vec<HistoryEntry>) {
        let words = self.words();
        // @NOTE: a run that ended between two pages can come again.
        let known: std::collections::HashSet<_> =
            self.rows.iter().map(|row| row.entry.id).collect();
        let added = entries
            .into_iter()
            .filter(|entry| !known.contains(&entry.id))
            .map(|entry| {
                let line = text::row_line(&entry.sql, &words);
                Rc::new(HistoryRow { entry, line })
            });
        self.rows.extend(added);
    }

    /// Removes the highlighted entry at once; the next one takes its place.
    pub fn delete_selected(&mut self, request: RequestId) -> Option<Command> {
        if self.selected >= self.rows.len() {
            return None;
        }
        let id = self.rows.remove(self.selected).entry.id;
        self.select(self.selected);
        self.change_failure = None;
        self.outdated = self.searching.is_some();
        self.changes.insert(request, HistoryChange::Delete);
        Some(Command::DeleteHistoryEntry { request, id })
    }

    /// True when deleting emptied what was loaded although there is more.
    pub fn ran_out(&self) -> bool {
        self.rows.is_empty() && self.next.is_some()
    }

    pub fn clear(&mut self, request: RequestId) -> Command {
        self.change_failure = None;
        self.changes.insert(request, HistoryChange::Clear);
        Command::ClearHistory { request }
    }

    pub fn change_keeping(&mut self, request: RequestId, enabled: bool) -> Command {
        self.keeping = enabled;
        self.change_failure = None;
        self.leftover = None;
        self.changes
            .insert(request, HistoryChange::Keeping(enabled));
        Command::SetHistoryKeeping { request, enabled }
    }

    pub fn completed(&mut self, request: RequestId) -> Option<HistoryChange> {
        let change = self.changes.remove(&request)?;
        if matches!(change, HistoryChange::Clear | HistoryChange::Keeping(false)) {
            self.forget_entries();
        }
        Some(change)
    }

    pub fn change_failed(
        &mut self,
        request: RequestId,
        error: &ErrorInfo,
    ) -> Option<HistoryChange> {
        let change = self.changes.remove(&request)?;
        match change {
            // @NOTE: the setting is written before the files are deleted, so a failure of
            // the history's own leaves it off; anything else leaves it as it was.
            HistoryChange::Keeping(false) if matches!(error.kind, ErrorKind::HistoryStorage(_)) => {
                self.forget_entries();
                self.leftover = Some(error.clone());
            }
            HistoryChange::Keeping(enabled) => self.keeping = !enabled,
            HistoryChange::Delete | HistoryChange::Clear => {
                self.change_failure = Some(error.clone());
            }
        }
        Some(change)
    }

    fn forget_entries(&mut self) {
        self.rows.clear();
        self.next = None;
        self.connections.clear();
        self.connection = None;
        self.selected = 0;
        self.leftover = None;
        self.outdated = self.searching.is_some();
        self.revision += 1;
    }
}
