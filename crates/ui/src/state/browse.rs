use std::collections::HashSet;

use dbased_commands::{
    BrowseEnd, BrowseId, BrowseInfo, BrowseReadOnly, ConnectionId, LoadedRows, RequestId, ResultId,
    RowIdentity, TableName,
};

use super::format::format_count;

/// The one request a browse may have in flight (docs/PROJECT.md 13.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowseRequest {
    Opening(RequestId),
    LoadingMore(RequestId),
}

impl BrowseRequest {
    pub fn id(&self) -> RequestId {
        match self {
            BrowseRequest::Opening(request) | BrowseRequest::LoadingMore(request) => *request,
        }
    }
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
    }

    pub fn rows_loaded(&mut self, rows: LoadedRows) {
        self.loaded = Some(rows);
        self.request = None;
        self.failure = None;
    }

    pub fn failed(&mut self, message: &str) {
        let opening = matches!(self.request, Some(BrowseRequest::Opening(_)));
        self.request = None;
        self.failure = Some(if opening {
            format!("Could not open the table: {message}")
        } else {
            format!("Could not load more rows: {message}")
        });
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
        more && connected && self.request.is_none()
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
        let reason = self.info.as_ref()?.read_only?;
        Some(match reason {
            BrowseReadOnly::View => "Read-only: this is a view.",
            BrowseReadOnly::VirtualTable => "Read-only: this is a virtual table.",
            BrowseReadOnly::ForeignTable => "Read-only: this is a foreign table.",
            BrowseReadOnly::ReadOnlyConnection => "Read-only: the connection is read-only.",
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
        let Some(loaded) = self.loaded else {
            return "Opening...".to_string();
        };
        let rows = format_count(loaded.count);
        if matches!(self.request, Some(BrowseRequest::LoadingMore(_))) {
            return format!("{rows} rows loaded, loading more...");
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
