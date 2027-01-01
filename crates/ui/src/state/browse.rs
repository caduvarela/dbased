use std::collections::HashSet;

use dbased_commands::{
    ApplyOutcome, BrowseEnd, BrowseId, BrowseInfo, BrowseReadOnly, ChangeCounts, ChangeRejection,
    ColumnReadOnly, ConnectionId, KeyMode, LoadedRows, RequestId, ResultId, RowFilter, RowIdentity,
    SavedConnection, SortKey, TableName, Value,
};

use super::{
    details::{DetailView, DetailViews, RoutineModel},
    format::copy_text,
    staging::{RowRef, StagedChanges},
    total::Total,
};

/// The one request a browse may have in flight (docs/PROJECT.md 13.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowseRequest {
    Opening(RequestId),
    LoadingMore(RequestId),
    Previewing(RequestId),
    Applying(RequestId),
    /// Reading the rows again in another order.
    Sorting(RequestId, Option<SortKey>),
}

impl BrowseRequest {
    pub fn id(&self) -> RequestId {
        match self {
            BrowseRequest::Opening(request)
            | BrowseRequest::LoadingMore(request)
            | BrowseRequest::Previewing(request)
            | BrowseRequest::Applying(request)
            | BrowseRequest::Sorting(request, _) => *request,
        }
    }
}

/// Why the Core will not take anything from a browse but a new open (docs/PROJECT.md 13.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stale {
    ConnectionChanged,
    /// An apply may or may not have been committed.
    OutcomeUnknown,
}

/// The most characters of a value the filter strip writes out.
const SHOWN_VALUE: usize = 40;

/// The rows a browse is narrowed to (docs/PROJECT.md 33.1).
#[derive(Debug, Clone, PartialEq)]
pub struct Filtered {
    pub filter: RowFilter,
    /// The values are staged ones, which the other table may not have yet.
    pub unapplied: bool,
}

impl Filtered {
    /// `id = 42, code = a`, each value cut to fit a strip.
    pub fn condition(&self) -> String {
        let terms = self
            .filter
            .conditions
            .iter()
            .map(|condition| format!("{} = {}", condition.column, shown(&condition.value)));
        terms.collect::<Vec<_>>().join(", ")
    }
}

fn shown(value: &Value) -> String {
    let text = copy_text(value);
    let mut cut: String = text
        .chars()
        .take(SHOWN_VALUE)
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    if text.chars().count() > SHOWN_VALUE {
        cut.push('…');
    }
    cut
}

/// One browse tab: a table or view read through the Core's result store. Rows are not
/// here: the grid pulls them in windows.
#[derive(Debug, Clone, PartialEq)]
pub struct BrowseModel {
    pub id: BrowseId,
    pub connection: ConnectionId,
    pub table: TableName,
    /// `None` until the first `BrowseOpened`.
    pub info: Option<BrowseInfo>,
    pub loaded: Option<LoadedRows>,
    pub request: Option<BrowseRequest>,
    /// What the last failed request said, shown in the status line.
    pub failure: Option<String>,
    /// The edits waiting for Apply (docs/PROJECT.md 13.4).
    pub staging: StagedChanges,
    /// Set until the table is opened again.
    pub stale: Option<Stale>,
    /// The user's opt-in to match rows by every column on a table without a key.
    pub all_columns_key: bool,
    /// The SQL text of the last preview, until its dialog is closed.
    pub preview: Option<String>,
    /// What each position of the change set in flight stands for.
    sent: Vec<RowRef>,
    /// What the last apply did, for the status line.
    pub applied: Option<String>,
    /// Counts the reloads, so the grid knows when its cached rows are stale.
    pub reloads: u64,
    /// Set on a restored tab until its rows are asked for (docs/PROJECT.md 18.4).
    pub not_loaded: Option<SavedConnection>,
    /// Set on a tab opened on its structure until Data is first shown.
    pub data_deferred: bool,
    pub details: DetailViews,
    /// The exact count of the table, once asked for.
    pub total: Total,
    pub filtered: Option<Filtered>,
    /// A read the user stopped, so that scrolling does not ask for it again.
    pub read_stopped: bool,
}

impl BrowseModel {
    pub fn new(
        id: BrowseId,
        connection: ConnectionId,
        table: TableName,
        request: RequestId,
    ) -> Self {
        Self {
            id,
            connection,
            table,
            info: None,
            loaded: None,
            request: Some(BrowseRequest::Opening(request)),
            failure: None,
            staging: StagedChanges::default(),
            stale: None,
            all_columns_key: false,
            preview: None,
            sent: Vec::new(),
            applied: None,
            reloads: 0,
            not_loaded: None,
            data_deferred: false,
            details: DetailViews::default(),
            total: Total::NotCounted,
            filtered: None,
            read_stopped: false,
        }
    }

    /// A tab of an earlier run: nothing is asked for until the user says so.
    pub fn restored(
        id: BrowseId,
        connection: ConnectionId,
        saved: SavedConnection,
        table: TableName,
    ) -> Self {
        let mut browse = Self::new(id, connection, table, RequestId(0));
        browse.request = None;
        browse.not_loaded = Some(saved);
        browse
    }

    /// A tab opened on a view of its structure: the rows are not asked for yet.
    pub fn structure(
        id: BrowseId,
        connection: ConnectionId,
        table: TableName,
        view: DetailView,
    ) -> Self {
        let mut browse = Self::new(id, connection, table, RequestId(0));
        browse.request = None;
        browse.data_deferred = true;
        browse.details = DetailViews::showing(view);
        browse
    }

    /// `schema.table`, as the tab shows it.
    pub fn title(&self) -> String {
        format!("{}.{}", self.table.schema, self.table.name)
    }

    pub fn result(&self) -> Option<ResultId> {
        self.info.as_ref().map(|info| info.result)
    }

    pub fn row_count(&self) -> u64 {
        self.loaded.map_or(0, |loaded| loaded.count)
    }

    pub fn is_busy(&self) -> bool {
        self.request.is_some()
    }

    /// Asking the Core again with the same id replaces the browse (a refresh).
    pub fn restart(&mut self, request: RequestId) {
        self.request = Some(BrowseRequest::Opening(request));
        self.failure = None;
        self.not_loaded = None;
        self.data_deferred = false;
        self.read_stopped = false;
    }

    pub fn opened(&mut self, info: BrowseInfo, rows: LoadedRows) {
        self.info = Some(info);
        self.loaded = Some(rows);
        self.request = None;
        self.failure = None;
        self.applied = None;
        self.stale = None;
        // @NOTE: a reload moves rows, so staged row indexes would point at other rows.
        self.staging.discard_all();
        self.preview = None;
        self.sent.clear();
    }

    pub fn rows_loaded(&mut self, rows: LoadedRows) {
        self.applied = None;
        self.loaded = Some(rows);
        self.request = None;
        self.failure = None;
    }

    /// What the header marks: what was asked for, before it is here.
    pub fn marked_sort(&self) -> Option<SortKey> {
        match self.request {
            Some(BrowseRequest::Sorting(_, sort)) => sort,
            _ => self.info.as_ref().and_then(|info| info.sort),
        }
    }

    /// The rows were read again in another order.
    pub fn sorted(&mut self, sort: Option<SortKey>, rows: LoadedRows) {
        if let Some(info) = &mut self.info {
            info.sort = sort;
        }
        self.loaded = Some(rows);
        self.request = None;
        self.failure = None;
        self.applied = None;
        self.preview = None;
        self.reloads += 1;
    }

    pub fn failed(&mut self, message: &str) {
        let failure = match self.request {
            Some(BrowseRequest::Opening(_)) => tr!("browse.could_not_open", message = message),
            Some(BrowseRequest::Previewing(_)) => {
                tr!("browse.could_not_preview", message = message)
            }
            Some(BrowseRequest::Applying(_)) => tr!("browse.could_not_apply", message = message),
            Some(BrowseRequest::Sorting(..)) => tr!("sort.could_not", message = message),
            _ => tr!("browse.could_not_load", message = message),
        };
        self.request = None;
        self.failure = Some(failure);
    }

    /// The user stopped the read; what had arrived stays.
    pub fn stopped(&mut self) {
        self.request = None;
        self.failure = Some(tr!("keys.cancelled"));
        self.read_stopped = true;
    }

    /// Whether a filtered read that the user can stop is running.
    pub fn filtered_read(&self) -> Option<RequestId> {
        self.filtered.as_ref()?;
        match self.request? {
            BrowseRequest::Opening(request) | BrowseRequest::LoadingMore(request) => Some(request),
            _ => None,
        }
    }

    /// What to say where a filtered browse found nothing.
    pub fn no_row_text(&self) -> Option<String> {
        let filtered = self.filtered.as_ref()?;
        if self.row_count() != 0 || self.loaded.is_none() {
            return None;
        }
        Some(if filtered.unapplied {
            tr!(
                "keys.no_row_with",
                table = self.table.name,
                condition = filtered.condition()
            )
        } else {
            tr!("keys.no_row")
        })
    }

    /// The Core refused because it was still serving another request of this browse. The
    /// UI sends one at a time, so this only happens when the two views drifted apart.
    pub fn found_busy(&mut self) {
        self.request = None;
    }

    /// Whether the grid should ask for the next portion now.
    pub fn wants_more(&self, connected: bool) -> bool {
        let more = self
            .loaded
            .is_some_and(|loaded| loaded.end == BrowseEnd::MoreAvailable);
        let idle = self.request.is_none() && self.stale.is_none() && !self.read_stopped;
        more && connected && idle
    }

    /// Whether edits can be staged right now, whatever the connection says: the table
    /// is not read-only and rows can be told apart (docs/PROJECT.md 13.2).
    pub fn can_edit(&self) -> bool {
        let Some(info) = &self.info else {
            return false;
        };
        if info.read_only.is_some() || self.stale.is_some() {
            return false;
        }
        info.identity != RowIdentity::None || self.all_columns_key
    }

    /// A table without a row key that the user may still opt in to edit.
    pub fn offers_all_columns_key(&self) -> bool {
        let Some(info) = &self.info else {
            return false;
        };
        let editable_by_request = info.read_only.is_none() && self.stale.is_none();
        editable_by_request && info.identity == RowIdentity::None && !self.all_columns_key
    }

    pub fn key_mode(&self) -> KeyMode {
        if self.all_columns_key {
            KeyMode::AllColumns
        } else {
            KeyMode::Identity
        }
    }

    /// Why one column cannot be edited, when it cannot (docs/PROJECT.md 13.3).
    pub fn column_read_only_reason(&self, column: u32) -> Option<&'static str> {
        let column = self.info.as_ref()?.columns.get(column as usize)?;
        Some(match column.read_only? {
            ColumnReadOnly::Generated => crate::i18n::text("browse.generated"),
            ColumnReadOnly::IdentityAlways => crate::i18n::text("browse.identity_always"),
            ColumnReadOnly::Binary => crate::i18n::text("browse.binary_column"),
            ColumnReadOnly::Unsupported => crate::i18n::text("browse.unsupported_column"),
        })
    }

    pub fn column_nullable(&self, column: u32) -> Option<bool> {
        self.info
            .as_ref()?
            .columns
            .get(column as usize)?
            .meta
            .nullable
    }

    /// The change set of the staged edits, remembering what each position stands for so a
    /// rejection can be put on its row.
    pub fn take_change_set(
        &mut self,
        request: RequestId,
        apply: bool,
    ) -> dbased_commands::ChangeSet {
        let (changes, sent) = self.staging.change_set(self.key_mode());
        self.sent = sent;
        self.preview = None;
        self.request = Some(if apply {
            BrowseRequest::Applying(request)
        } else {
            BrowseRequest::Previewing(request)
        });
        changes
    }

    pub fn previewed(&mut self, sql: String) {
        self.request = None;
        self.failure = None;
        self.preview = Some(sql);
    }

    /// The outcome of an apply (docs/PROJECT.md 13.6). A commit empties the staging; a
    /// rollback keeps it and marks the row that stopped it.
    pub fn applied(&mut self, outcome: ApplyOutcome) {
        self.request = None;
        match outcome {
            ApplyOutcome::Applied {
                counts,
                rows,
                reload_error,
            } => {
                self.staging.discard_all();
                self.sent.clear();
                self.failure = reload_error.map(|error| {
                    tr!(
                        "browse.reload_failed",
                        message = crate::i18n::error_message(&error)
                    )
                });
                if let Some(rows) = rows {
                    self.loaded = Some(rows);
                    self.reloads += 1;
                }
                self.applied = Some(applied_summary(counts));
            }
            ApplyOutcome::Unknown { error } => {
                self.stale = Some(Stale::OutcomeUnknown);
                self.sent.clear();
                self.failure = Some(tr!(
                    "browse.outcome_unknown",
                    message = crate::i18n::error_message(&error)
                ));
            }
            ApplyOutcome::RolledBack { change, reason } => {
                let row = change.and_then(|position| self.sent.get(position as usize).copied());
                let message = match (&reason, row) {
                    (ChangeRejection::Conflict { matched: 0 }, Some(RowRef::New(_))) => {
                        tr!("browse.not_inserted")
                    }
                    _ => rejection_message(&reason),
                };
                self.failure = Some(match change {
                    Some(_) => tr!("browse.nothing_applied", message = message),
                    None => tr!("browse.commit_failed", message = message),
                });
                if let Some(row) = row {
                    self.staging.mark(row, message);
                }
            }
        }
    }

    /// Indexes of the columns that identify a row, for the header marks.
    pub fn key_columns(&self) -> &[u32] {
        match self.info.as_ref().map(|info| &info.identity) {
            Some(
                RowIdentity::PrimaryKey { columns } | RowIdentity::UniqueIndex { columns, .. },
            ) => columns,
            _ => &[],
        }
    }

    /// Why the table cannot be edited, when it cannot (docs/PROJECT.md 13.9).
    pub fn read_only_reason(&self) -> Option<&'static str> {
        if let Some(stale) = self.stale {
            return Some(match stale {
                Stale::OutcomeUnknown => crate::i18n::text("browse.stale_unknown"),
                Stale::ConnectionChanged => crate::i18n::text("browse.stale_connection"),
            });
        }
        let reason = self.info.as_ref()?.read_only?;
        Some(match reason {
            BrowseReadOnly::View => crate::i18n::text("browse.read_only_view"),
            BrowseReadOnly::VirtualTable => crate::i18n::text("browse.read_only_virtual"),
            BrowseReadOnly::ForeignTable => crate::i18n::text("browse.read_only_foreign"),
            BrowseReadOnly::ReadOnlyConnection => crate::i18n::text("browse.read_only_connection"),
            BrowseReadOnly::NonTransactional => crate::i18n::text("browse.read_only_engine"),
            BrowseReadOnly::InexactKey => crate::i18n::text("browse.read_only_inexact"),
        })
    }

    /// What tells one row from another, or that nothing does.
    pub fn key_label(&self) -> Option<String> {
        let info = self.info.as_ref()?;
        let names = |columns: &[u32]| -> String {
            columns
                .iter()
                .filter_map(|column| info.columns.get(*column as usize))
                .map(|column| column.meta.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        Some(match &info.identity {
            RowIdentity::PrimaryKey { columns } => {
                tr!("browse.primary_key", columns = names(columns))
            }
            RowIdentity::UniqueIndex { name, columns } => {
                tr!("browse.unique_key", name = name, columns = names(columns))
            }
            RowIdentity::RowId => tr!("browse.row_id_key"),
            RowIdentity::None => tr!("browse.no_key"),
        })
    }

    pub fn status_line(&self) -> String {
        if let Some(failure) = &self.failure {
            return failure.clone();
        }
        if let Some(applied) = &self.applied {
            return applied.clone();
        }
        if self.not_loaded.is_some() || self.data_deferred {
            return tr!("browse.not_loaded");
        }
        let Some(loaded) = self.loaded else {
            return tr!("browse.opening");
        };
        let rows = loaded.count;
        match self.request {
            Some(BrowseRequest::LoadingMore(_)) => {
                return tr_count!("browse.loading_more", rows);
            }
            Some(BrowseRequest::Applying(_)) => return tr!("browse.applying"),
            Some(BrowseRequest::Previewing(_)) => return tr!("browse.preparing"),
            _ => {}
        }
        match loaded.end {
            BrowseEnd::MoreAvailable => tr_count!("browse.more_available", rows),
            BrowseEnd::EndOfTable => tr_count!("result.rows", rows),
            BrowseEnd::CapReached => {
                tr_count!("browse.limit_reached", rows)
            }
        }
    }
}

fn applied_summary(counts: ChangeCounts) -> String {
    tr!(
        "browse.applied",
        updated = counts.updated,
        inserted = counts.inserted,
        deleted = counts.deleted
    )
}

fn rejection_message(reason: &ChangeRejection) -> String {
    match reason {
        ChangeRejection::Conflict { matched: 0 } => {
            tr!("browse.changed_since")
        }
        ChangeRejection::Conflict { matched } => {
            tr!("browse.several_match", count = matched)
        }
        ChangeRejection::Database(error) => match &error.hint {
            Some(hint) => {
                let hint = crate::i18n::hint_text(hint);
                format!("{} {}", error.message, tr!("common.hint", hint = hint))
            }
            None => error.message.clone(),
        },
    }
}

/// The steps of one tab, the oldest first; `at` is the one on screen.
#[derive(Debug)]
struct Trail {
    steps: Vec<BrowseId>,
    at: usize,
}

/// The open browse tabs, in the order they were opened.
#[derive(Debug, Default)]
pub struct BrowsesModel {
    browses: Vec<BrowseModel>,
    /// The tabs that hold more than the browse on screen.
    trails: Vec<Trail>,
    routines: Vec<RoutineModel>,
    /// The browse or routine tab on screen, `None` while an editor tab is.
    active: Option<BrowseId>,
    /// Requests of browses closed meanwhile: their answers are dropped without a notice.
    abandoned: HashSet<RequestId>,
}

impl BrowsesModel {
    pub fn insert(&mut self, browse: BrowseModel) {
        self.active = Some(browse.id);
        self.browses.push(browse);
    }

    /// A tab that shows the whole of `table`.
    pub fn find(&self, connection: ConnectionId, table: &TableName) -> Option<BrowseId> {
        self.tabs()
            .find(|browse| {
                let whole = browse.filtered.is_none();
                whole && browse.connection == connection && &browse.table == table
            })
            .map(|browse| browse.id)
    }

    /// The browse on screen of each tab.
    pub fn tabs(&self) -> impl Iterator<Item = &BrowseModel> {
        self.browses
            .iter()
            .filter(|browse| self.current_of(browse.id) == browse.id)
    }

    fn trail(&self, id: BrowseId) -> Option<&Trail> {
        self.trails.iter().find(|trail| trail.steps.contains(&id))
    }

    /// The browse on screen of the tab that holds `id`.
    pub fn current_of(&self, id: BrowseId) -> BrowseId {
        let current = self.trail(id).and_then(|trail| trail.steps.get(trail.at));
        current.copied().unwrap_or(id)
    }

    /// Every browse of the tab that holds `id`.
    pub fn steps_of(&self, id: BrowseId) -> Vec<BrowseId> {
        self.trail(id)
            .map_or_else(|| vec![id], |trail| trail.steps.clone())
    }

    /// The step before or after the one on screen.
    pub fn neighbor(&self, id: BrowseId, forward: bool) -> Option<BrowseId> {
        let trail = self.trail(id)?;
        let position = if forward {
            trail.at + 1
        } else {
            trail.at.checked_sub(1)?
        };
        trail.steps.get(position).copied()
    }

    /// Shows a neighbor of `id` in its tab.
    pub fn step(&mut self, id: BrowseId, forward: bool) -> Option<BrowseId> {
        let target = self.neighbor(id, forward)?;
        let trail = self
            .trails
            .iter_mut()
            .find(|trail| trail.steps.contains(&id))?;
        trail.at = trail.steps.iter().position(|step| *step == target)?;
        if self.active == Some(id) {
            self.active = Some(target);
        }
        Some(target)
    }

    /// Puts `browse` after `from` in its tab and on screen. Returns the steps that the tab no
    /// longer holds: those ahead of `from`, and the oldest past `back_steps`.
    pub fn push_step(
        &mut self,
        from: BrowseId,
        browse: BrowseModel,
        back_steps: usize,
    ) -> Vec<BrowseId> {
        let id = browse.id;
        let position = self.trails.iter().position(|t| t.steps.contains(&from));
        let mut trail = match position {
            Some(position) => self.trails.swap_remove(position),
            None => Trail {
                steps: vec![from],
                at: 0,
            },
        };
        let ahead = trail.steps.iter().position(|step| *step == from);
        let mut dropped = trail
            .steps
            .split_off(ahead.map_or(trail.steps.len(), |at| at + 1));
        trail.steps.push(id);
        let extra = trail.steps.len().saturating_sub(back_steps + 1);
        dropped.extend(trail.steps.drain(..extra));
        trail.at = trail.steps.len() - 1;
        self.trails.push(trail);
        self.browses.push(browse);
        if self.active == Some(from) {
            self.active = Some(id);
        }
        dropped
    }

    fn leave_trail(&mut self, id: BrowseId) {
        for trail in &mut self.trails {
            if let Some(position) = trail.steps.iter().position(|step| *step == id) {
                trail.steps.remove(position);
                if position < trail.at || trail.at >= trail.steps.len() {
                    trail.at = trail.at.saturating_sub(1);
                }
            }
        }
        self.trails.retain(|trail| trail.steps.len() > 1);
    }

    pub fn get(&self, id: BrowseId) -> Option<&BrowseModel> {
        self.browses.iter().find(|browse| browse.id == id)
    }

    pub fn get_mut(&mut self, id: BrowseId) -> Option<&mut BrowseModel> {
        self.browses.iter_mut().find(|browse| browse.id == id)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut BrowseModel> {
        self.browses.iter_mut()
    }

    pub fn iter(&self) -> impl Iterator<Item = &BrowseModel> {
        self.browses.iter()
    }

    pub fn by_request_mut(&mut self, request: RequestId) -> Option<&mut BrowseModel> {
        self.browses
            .iter_mut()
            .find(|browse| browse.request.is_some_and(|known| known.id() == request))
    }

    pub fn of_connection(&self, connection: ConnectionId) -> Vec<BrowseId> {
        self.browses
            .iter()
            .filter(|browse| browse.connection == connection)
            .map(|browse| browse.id)
            .collect()
    }

    pub fn close(&mut self, id: BrowseId) -> Option<BrowseModel> {
        let position = self.browses.iter().position(|browse| browse.id == id)?;
        let closed = self.browses.remove(position);
        self.leave_trail(id);
        if let Some(request) = closed.request {
            self.abandoned.insert(request.id());
        }
        self.abandoned.extend(closed.details.requests());
        if self.active == Some(id) {
            self.active = None;
        }
        Some(closed)
    }

    pub fn insert_routine(&mut self, routine: RoutineModel) {
        self.active = Some(routine.id);
        self.routines.push(routine);
    }

    pub fn routine(&self, id: BrowseId) -> Option<&RoutineModel> {
        self.routines.iter().find(|routine| routine.id == id)
    }

    pub fn routine_mut(&mut self, id: BrowseId) -> Option<&mut RoutineModel> {
        self.routines.iter_mut().find(|routine| routine.id == id)
    }

    pub fn routines(&self) -> impl Iterator<Item = &RoutineModel> {
        self.routines.iter()
    }

    pub fn close_routine(&mut self, id: BrowseId) -> bool {
        let Some(position) = self.routines.iter().position(|routine| routine.id == id) else {
            return false;
        };
        let closed = self.routines.remove(position);
        self.abandoned.extend(closed.details.requests());
        if self.active == Some(id) {
            self.active = None;
        }
        true
    }

    /// An answer that no longer counts: a superseded or orphaned request.
    pub fn abandon(&mut self, requests: impl IntoIterator<Item = RequestId>) {
        self.abandoned.extend(requests);
    }

    /// The connection of the browse or routine tab on screen.
    pub fn active_connection(&self) -> Option<ConnectionId> {
        let active = self.active?;
        let browse = self.get(active).map(|browse| browse.connection);
        browse.or_else(|| self.routine(active).map(|routine| routine.connection))
    }

    /// Every tab that shows the structure of an object.
    pub fn detail_tabs(&self) -> impl Iterator<Item = BrowseId> + '_ {
        let tables = self.browses.iter().map(|browse| browse.id);
        tables.chain(self.routines.iter().map(|routine| routine.id))
    }

    pub fn by_detail_request_mut(&mut self, request: RequestId) -> Option<&mut DetailViews> {
        let tables = self.browses.iter_mut().map(|browse| &mut browse.details);
        let routines = self.routines.iter_mut().map(|routine| &mut routine.details);
        tables
            .chain(routines)
            .find(|views| views.requests().any(|known| known == request))
    }

    /// True once for a request whose browse was closed.
    pub fn take_abandoned(&mut self, request: RequestId) -> bool {
        self.abandoned.remove(&request)
    }

    pub fn active(&self) -> Option<BrowseId> {
        self.active
    }

    pub fn set_active(&mut self, id: BrowseId) {
        if self.get(id).is_some() || self.routine(id).is_some() {
            self.active = Some(id);
        }
    }

    pub fn clear_active(&mut self) {
        self.active = None;
    }
}

#[cfg(test)]
mod tests {
    use dbased_commands::{BrowseColumn, ColumnMeta};

    use super::*;

    fn table() -> TableName {
        TableName {
            schema: "public".to_string(),
            name: "users".to_string(),
        }
    }

    fn column(name: &str) -> BrowseColumn {
        BrowseColumn {
            meta: ColumnMeta {
                name: name.to_string(),
                type_name: "text".to_string(),
                nullable: Some(false),
            },
            has_default: false,
            read_only: None,
        }
    }

    fn info(identity: RowIdentity, read_only: Option<BrowseReadOnly>) -> BrowseInfo {
        BrowseInfo {
            result: ResultId {
                request: RequestId(1),
                statement: 0,
            },
            columns: vec![column("id"), column("email")],
            identity,
            read_only,
            row_estimate: None,
            sort: None,
        }
    }

    fn rows(count: u64, end: BrowseEnd) -> LoadedRows {
        LoadedRows { count, end }
    }

    fn opened(identity: RowIdentity, read_only: Option<BrowseReadOnly>) -> BrowseModel {
        let mut model = BrowseModel::new(BrowseId(1), ConnectionId(1), table(), RequestId(1));
        model.opened(
            info(identity, read_only),
            rows(200, BrowseEnd::MoreAvailable),
        );
        model
    }

    #[test]
    fn a_new_browse_is_opening_and_titled_by_its_table() {
        let model = BrowseModel::new(BrowseId(1), ConnectionId(1), table(), RequestId(7));
        assert_eq!(model.title(), "public.users");
        assert_eq!(model.status_line(), "Opening...");
        assert!(model.is_busy());
        assert_eq!(model.row_count(), 0);
        assert_eq!(model.result(), None);
    }

    #[test]
    fn more_is_wanted_only_when_idle_connected_and_available() {
        let mut model = opened(RowIdentity::RowId, None);
        assert!(model.wants_more(true));
        assert!(!model.wants_more(false));
        model.request = Some(BrowseRequest::LoadingMore(RequestId(2)));
        assert!(!model.wants_more(true));
        model.rows_loaded(rows(450, BrowseEnd::EndOfTable));
        assert!(!model.wants_more(true));
    }

    #[test]
    fn status_lines_follow_the_end_of_the_buffer() {
        let mut model = opened(RowIdentity::RowId, None);
        assert_eq!(model.status_line(), "200 rows loaded, scroll for more");
        model.request = Some(BrowseRequest::LoadingMore(RequestId(2)));
        assert_eq!(model.status_line(), "200 rows loaded, loading more...");
        model.rows_loaded(rows(1_450, BrowseEnd::EndOfTable));
        assert_eq!(model.status_line(), "1,450 rows");
        model.rows_loaded(rows(5_000_000, BrowseEnd::CapReached));
        assert_eq!(
            model.status_line(),
            "5,000,000 rows (limit reached, see Settings > Limits: refine the query or export instead)"
        );
    }

    #[test]
    fn failures_say_what_was_being_done_and_clear_on_success() {
        let mut model = BrowseModel::new(BrowseId(1), ConnectionId(1), table(), RequestId(1));
        model.failed("no such table");
        assert_eq!(
            model.status_line(),
            "Could not open the table: no such table"
        );
        assert!(!model.is_busy());

        let mut model = opened(RowIdentity::RowId, None);
        model.request = Some(BrowseRequest::LoadingMore(RequestId(2)));
        model.failed("the connection is not open");
        assert_eq!(
            model.status_line(),
            "Could not load more rows: the connection is not open"
        );
        model.rows_loaded(rows(400, BrowseEnd::EndOfTable));
        assert_eq!(model.status_line(), "400 rows");
    }

    #[test]
    fn busy_answers_leave_no_failure_behind() {
        let mut model = opened(RowIdentity::RowId, None);
        model.request = Some(BrowseRequest::LoadingMore(RequestId(2)));
        model.found_busy();
        assert!(!model.is_busy());
        assert_eq!(model.failure, None);
    }

    #[test]
    fn key_columns_and_labels_come_from_the_identity() {
        let primary = opened(RowIdentity::PrimaryKey { columns: vec![0] }, None);
        assert_eq!(primary.key_columns(), &[0]);
        assert_eq!(primary.key_label().as_deref(), Some("Primary key: id"));

        let unique = opened(
            RowIdentity::UniqueIndex {
                name: "users_email_key".to_string(),
                columns: vec![1, 0],
            },
            None,
        );
        assert_eq!(unique.key_columns(), &[1, 0]);
        assert_eq!(
            unique.key_label().as_deref(),
            Some("Unique key users_email_key: email, id")
        );

        let row_id = opened(RowIdentity::RowId, None);
        assert!(row_id.key_columns().is_empty());
        assert_eq!(row_id.key_label().as_deref(), Some("Key: row id"));

        let keyless = opened(RowIdentity::None, None);
        assert!(keyless.key_columns().is_empty());
        assert_eq!(keyless.key_label().as_deref(), Some("No row key"));
    }

    #[test]
    fn every_read_only_reason_is_named() {
        let reason = |kind| opened(RowIdentity::None, Some(kind)).read_only_reason();
        assert_eq!(
            reason(BrowseReadOnly::View),
            Some("Read-only: this is a view.")
        );
        assert_eq!(
            reason(BrowseReadOnly::VirtualTable),
            Some("Read-only: this is a virtual table.")
        );
        assert_eq!(
            reason(BrowseReadOnly::ForeignTable),
            Some("Read-only: this is a foreign table.")
        );
        assert_eq!(
            reason(BrowseReadOnly::ReadOnlyConnection),
            Some(
                "Read only: turn off \"Read only\" in Edit connection > Environment to change data."
            )
        );
        assert_eq!(opened(RowIdentity::None, None).read_only_reason(), None);
    }

    #[test]
    fn closing_remembers_the_request_in_flight() {
        let mut browses = BrowsesModel::default();
        browses.insert(BrowseModel::new(
            BrowseId(1),
            ConnectionId(1),
            table(),
            RequestId(5),
        ));
        assert_eq!(browses.active(), Some(BrowseId(1)));
        assert_eq!(browses.find(ConnectionId(1), &table()), Some(BrowseId(1)));
        assert_eq!(browses.find(ConnectionId(2), &table()), None);
        assert!(browses.close(BrowseId(1)).is_some());
        assert_eq!(browses.active(), None);
        assert!(browses.take_abandoned(RequestId(5)));
        assert!(!browses.take_abandoned(RequestId(5)));
    }
}
