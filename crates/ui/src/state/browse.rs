use std::collections::HashSet;

use dbased_commands::{
    ApplyOutcome, BrowseEnd, BrowseId, BrowseInfo, BrowseReadOnly, ChangeCounts, ChangeRejection,
    ColumnReadOnly, ConnectionId, KeyMode, LoadedRows, RequestId, ResultId, RowIdentity, TableName,
};

use super::{
    format::format_count,
    staging::{RowRef, StagedChanges},
};

/// The one request a browse may have in flight (docs/PROJECT.md 13.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowseRequest {
    Opening(RequestId),
    LoadingMore(RequestId),
    Previewing(RequestId),
    Applying(RequestId),
}

impl BrowseRequest {
    pub fn id(&self) -> RequestId {
        match self {
            BrowseRequest::Opening(request)
            | BrowseRequest::LoadingMore(request)
            | BrowseRequest::Previewing(request)
            | BrowseRequest::Applying(request) => *request,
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
        }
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

    pub fn failed(&mut self, message: &str) {
        let what = match self.request {
            Some(BrowseRequest::Opening(_)) => "open the table",
            Some(BrowseRequest::Previewing(_)) => "preview the changes",
            Some(BrowseRequest::Applying(_)) => "apply the changes",
            _ => "load more rows",
        };
        self.request = None;
        self.failure = Some(format!("Could not {what}: {message}"));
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
        more && connected && self.request.is_none() && self.stale.is_none()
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
            ColumnReadOnly::Generated => "This column is generated and cannot be edited.",
            ColumnReadOnly::IdentityAlways => {
                "This column is always generated by the database and cannot be edited."
            }
            ColumnReadOnly::Binary => "Binary columns cannot be edited yet.",
            ColumnReadOnly::Unsupported => "This column type cannot be edited.",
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
                    format!(
                        "The changes were applied, but reloading the table failed: {}. Refresh to see them.",
                        error.message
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
                self.failure = Some(format!(
                    "The outcome is unknown: {}. The changes may or may not be saved.",
                    error.message
                ));
            }
            ApplyOutcome::RolledBack { change, reason } => {
                let row = change.and_then(|position| self.sent.get(position as usize).copied());
                let message = match (&reason, row) {
                    (ChangeRejection::Conflict { matched: 0 }, Some(RowRef::New(_))) => {
                        "The database did not insert the new row: a trigger or rule may have skipped it."
                            .to_string()
                    }
                    _ => rejection_message(&reason),
                };
                self.failure = Some(match change {
                    Some(_) => format!("Nothing was applied. {message}"),
                    None => format!("Nothing was applied: the commit failed. {message}"),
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
                Stale::OutcomeUnknown => {
                    "Outcome unknown: the changes may or may not be saved. Refresh and check the table before applying again."
                }
                Stale::ConnectionChanged => {
                    "Out of date: the connection settings changed, so these rows come from the previous database. Refresh to load from the new one."
                }
            });
        }
        let reason = self.info.as_ref()?.read_only?;
        Some(match reason {
            BrowseReadOnly::View => "Read-only: this is a view.",
            BrowseReadOnly::VirtualTable => "Read-only: this is a virtual table.",
            BrowseReadOnly::ForeignTable => "Read-only: this is a foreign table.",
            BrowseReadOnly::ReadOnlyConnection => "Read-only: the connection is read-only.",
            BrowseReadOnly::NonTransactional => {
                "Read-only: this table's storage engine cannot roll back a failed apply."
            }
            BrowseReadOnly::InexactKey => {
                "Read-only: TIMESTAMP values repeat when this server's time zone sets the clock back, so rows cannot be matched exactly."
            }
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
            RowIdentity::PrimaryKey { columns } => format!("Primary key: {}", names(columns)),
            RowIdentity::UniqueIndex { name, columns } => {
                format!("Unique key {name}: {}", names(columns))
            }
            RowIdentity::RowId => "Key: row id".to_string(),
            RowIdentity::None => "No row key".to_string(),
        })
    }

    pub fn status_line(&self) -> String {
        if let Some(failure) = &self.failure {
            return failure.clone();
        }
        if let Some(applied) = &self.applied {
            return applied.clone();
        }
        let Some(loaded) = self.loaded else {
            return "Opening...".to_string();
        };
        let rows = format_count(loaded.count);
        match self.request {
            Some(BrowseRequest::LoadingMore(_)) => {
                return format!("{rows} rows loaded, loading more...");
            }
            Some(BrowseRequest::Applying(_)) => return "Applying the changes...".to_string(),
            Some(BrowseRequest::Previewing(_)) => return "Preparing the preview...".to_string(),
            _ => {}
        }
        match loaded.end {
            BrowseEnd::MoreAvailable => format!("{rows} rows loaded, scroll for more"),
            BrowseEnd::EndOfTable => format!("{rows} rows"),
            BrowseEnd::CapReached => {
                format!("{rows} rows (limit reached: refine the query or export instead)")
            }
        }
    }
}

fn applied_summary(counts: ChangeCounts) -> String {
    format!(
        "Applied: {} updated, {} inserted, {} deleted.",
        counts.updated, counts.inserted, counts.deleted
    )
}

fn rejection_message(reason: &ChangeRejection) -> String {
    match reason {
        ChangeRejection::Conflict { matched: 0 } => {
            "The row was deleted or changed since it was loaded.".to_string()
        }
        ChangeRejection::Conflict { matched } => {
            format!("{matched} rows match; this row cannot be told apart from others.")
        }
        ChangeRejection::Database(error) => match &error.hint {
            Some(hint) => format!("{} Hint: {hint}", error.message),
            None => error.message.clone(),
        },
    }
}

/// The open browse tabs, in the order they were opened.
#[derive(Debug, Default)]
pub struct BrowsesModel {
    browses: Vec<BrowseModel>,
    /// The browse tab on screen, `None` while an editor tab is.
    active: Option<BrowseId>,
    /// Requests of browses closed meanwhile: their answers are dropped without a notice.
    abandoned: HashSet<RequestId>,
}

impl BrowsesModel {
    pub fn insert(&mut self, browse: BrowseModel) {
        self.active = Some(browse.id);
        self.browses.push(browse);
    }

    pub fn find(&self, connection: ConnectionId, table: &TableName) -> Option<BrowseId> {
        self.browses
            .iter()
            .find(|browse| browse.connection == connection && &browse.table == table)
            .map(|browse| browse.id)
    }

    pub fn get(&self, id: BrowseId) -> Option<&BrowseModel> {
        self.browses.iter().find(|browse| browse.id == id)
    }

    pub fn get_mut(&mut self, id: BrowseId) -> Option<&mut BrowseModel> {
        self.browses.iter_mut().find(|browse| browse.id == id)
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
        if let Some(request) = closed.request {
            self.abandoned.insert(request.id());
        }
        if self.active == Some(id) {
            self.active = None;
        }
        Some(closed)
    }

    /// True once for a request whose browse was closed.
    pub fn take_abandoned(&mut self, request: RequestId) -> bool {
        self.abandoned.remove(&request)
    }

    pub fn active(&self) -> Option<BrowseId> {
        self.active
    }

    pub fn set_active(&mut self, id: BrowseId) {
        if self.get(id).is_some() {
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
            "5,000,000 rows (limit reached: refine the query or export instead)"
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
            Some("Read-only: the connection is read-only.")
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
