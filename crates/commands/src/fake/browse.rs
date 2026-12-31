//! Fake table browse and row editing (docs/PROJECT.md 13.10). Typed cell values script the
//! outcome of an apply: `conflict`, `duplicate`, `fail` and `lost` (a commit whose answer
//! never came).

use std::collections::{HashMap, HashSet};

use super::browse_filter::{PendingOpen, Terms};
use super::browse_tables::{FakeTable, KeyedRow, Shape, TableData};
use super::{FakeCore, error_info, failed, guard, unknown_connection};
use crate::{
    ApplyOutcome, BrowseColumn, BrowseEnd, BrowseId, BrowseInfo, CellEdit, ChangeCounts,
    ChangeKind, ChangeRejection, ChangeSet, ConnectionId, ConnectionState, DatabaseError,
    EditValue, ErrorInfo, ErrorKind, Event, KeyMode, LimitKey, LoadedRows, RequestId, ResultId,
    RowChange, RowFilter, RowIdentity, SortKey, TableName, Value, sorted_order,
};

/// Rows per portion (docs/PROJECT.md 2.4).
pub const BROWSE_PORTION: usize = 200;

pub(super) struct BrowseCount {
    pub connection: ConnectionId,
    pub rows: Option<u64>,
}

struct Browse {
    connection: ConnectionId,
    name: TableName,
    table: FakeTable,
    result: ResultId,
    rows: Vec<KeyedRow>,
    end: BrowseEnd,
    in_flight: Option<RequestId>,
    stale: bool,
    sort: Option<SortKey>,
    filter: Option<RowFilter>,
    terms: Terms,
}

impl Browse {
    fn loaded(&self) -> LoadedRows {
        LoadedRows {
            count: self.rows.len() as u64,
            end: self.end,
        }
    }

    /// Appends up to `count` rows after the last buffered one.
    fn load(&mut self, data: &TableData, count: usize) {
        // @NOTE: one row more than asked tells whether the table goes on.
        let mut rows = match self.sort {
            Some(key) => sorted_rows(data, &self.terms, key, self.rows.len(), count + 1),
            None => {
                let last = self.rows.last().map(|row| row.key);
                self.terms.rows_after(data, last, count + 1)
            }
        };
        self.end = if rows.len() > count {
            BrowseEnd::MoreAvailable
        } else {
            BrowseEnd::EndOfTable
        };
        rows.truncate(count);
        self.rows.append(&mut rows);
    }
}

/// The rows the server would give for an `ORDER BY` with an `OFFSET`.
fn sorted_rows(
    data: &TableData,
    terms: &Terms,
    key: SortKey,
    skip: usize,
    count: usize,
) -> Vec<KeyedRow> {
    let all = terms.rows_after(data, None, usize::MAX);
    let values: Vec<Vec<Value>> = all.iter().map(|row| row.values.clone()).collect();
    let arrived: Vec<u32> = (0..all.len() as u32).collect();
    let by = Some((key.column as usize, key.direction));
    sorted_order(&values, by, &arrived)
        .into_iter()
        .skip(skip)
        .take(count)
        .filter_map(|position| all.get(position as usize).cloned())
        .collect()
}

#[derive(Default)]
pub(super) struct BrowseStore {
    browses: HashMap<BrowseId, Browse>,
    pub(super) pending: HashMap<BrowseId, PendingOpen>,
    // @NOTE: only tables that were opened; the overlay outlives the browses that wrote it.
    tables: HashMap<(ConnectionId, FakeTable), TableData>,
}

impl BrowseStore {
    /// The window of a browse buffer, or `None` when `result` belongs to no browse.
    pub fn window(&self, result: ResultId, start: u64, count: u32) -> Option<Vec<Vec<Value>>> {
        let browse = self
            .browses
            .values()
            .find(|browse| browse.result == result)?;
        let rows = browse
            .rows
            .iter()
            .skip(usize::try_from(start).unwrap_or(usize::MAX))
            .take(count as usize)
            .map(|row| row.values.clone())
            .collect();
        Some(rows)
    }

    /// The loaded rows and the columns of a browse buffer.
    pub fn size(&self, result: ResultId) -> Option<(u64, usize)> {
        let browse = self
            .browses
            .values()
            .find(|browse| browse.result == result)?;
        let columns = browse.table.shape().columns.len();
        Some((browse.rows.len() as u64, columns))
    }

    /// Frees a browse whose `BrowseMore` of `request` never answered.
    pub(super) fn stop_reading(&mut self, request: RequestId) -> bool {
        let reading = self
            .browses
            .values_mut()
            .find(|browse| browse.in_flight == Some(request));
        reading.is_some_and(|browse| browse.in_flight.take().is_some())
    }

    /// The table and columns of a browse buffer.
    pub(super) fn columns_of(&self, result: ResultId) -> Option<(TableName, Vec<BrowseColumn>)> {
        let browse = self
            .browses
            .values()
            .find(|browse| browse.result == result)?;
        Some((browse.name.clone(), browse.table.shape().columns))
    }

    fn pending_of(&self, connection: ConnectionId) -> Vec<BrowseId> {
        let mut ids: Vec<BrowseId> = self
            .pending
            .iter()
            .filter(|(_, pending)| pending.connection == connection)
            .map(|(id, _)| *id)
            .collect();
        ids.sort();
        ids
    }

    fn ids_of(&self, connection: ConnectionId) -> Vec<BrowseId> {
        let mut ids: Vec<BrowseId> = self
            .browses
            .iter()
            .filter(|(_, browse)| browse.connection == connection)
            .map(|(id, _)| *id)
            .collect();
        ids.sort();
        ids
    }

    /// Removes a browse; a request it still has in flight ends as failed.
    fn close(&mut self, id: BrowseId, reason: &str) -> Option<Event> {
        let request = self.browses.remove(&id)?.in_flight?;
        Some(failed(request, ErrorKind::UnknownBrowse, reason))
    }
}

/// The browse, unless it is unknown or has a request in flight. Takes the map alone so the
/// table overlays stay borrowable.
fn idle(
    browses: &mut HashMap<BrowseId, Browse>,
    id: BrowseId,
) -> Result<&mut Browse, (ErrorKind, &'static str)> {
    let Some(browse) = browses.get_mut(&id) else {
        return Err((ErrorKind::UnknownBrowse, "unknown browse"));
    };
    if browse.stale {
        return Err((
            ErrorKind::StaleBrowse,
            "the browse is out of date; refresh it",
        ));
    }
    if browse.in_flight.is_some() {
        return Err((ErrorKind::BrowseBusy, "the browse is busy"));
    }
    Ok(browse)
}

impl FakeCore {
    pub(super) fn open_browse(
        &mut self,
        request: RequestId,
        id: BrowseId,
        connection: ConnectionId,
        name: TableName,
        filter: Option<RowFilter>,
    ) -> Vec<Event> {
        let portion = self.limits.count(LimitKey::RowsPerLoad);
        let Some(known) = self.connections.iter().find(|known| known.id == connection) else {
            return vec![unknown_connection(request)];
        };
        if known.state != ConnectionState::Connected {
            return vec![not_open(request)];
        }
        let Some(table) = FakeTable::find(known.settings.kind(), &name) else {
            return vec![missing_table(request)];
        };
        let kind = known.settings.kind();
        let Some(terms) = Terms::check(filter.as_ref(), &table.shape().columns) else {
            let message = "the filter does not fit the table";
            return vec![failed(request, ErrorKind::InvalidFilter, message)];
        };
        // @NOTE: a reload of the same rows keeps the order it had.
        let replaced = self.browsing.browses.get(&id);
        let sort = replaced
            .filter(|old| old.connection == connection && old.name == name && old.filter == filter)
            .and_then(|old| old.sort);
        let mut events: Vec<Event> = self
            .browsing
            .close(id, "the browse was replaced")
            .into_iter()
            .chain(self.browsing.end_pending(id, ErrorKind::UnknownBrowse))
            .collect();
        events.extend(self.cancel_counts_of_browse(id));
        if table == FakeTable::Sleep && !terms.is_empty() {
            let pending = PendingOpen {
                request,
                connection,
            };
            self.browsing.pending.insert(id, pending);
            return events;
        }
        let result = ResultId {
            request,
            statement: 0,
        };
        let mut browse = Browse {
            connection,
            name,
            table,
            result,
            rows: Vec::new(),
            end: BrowseEnd::EndOfTable,
            in_flight: None,
            stale: false,
            sort,
            filter,
            terms,
        };
        let data = self
            .browsing
            .tables
            .entry((connection, table))
            .or_insert_with(|| TableData::new(table));
        browse.load(data, portion);
        let Shape {
            columns,
            identity,
            read_only,
        } = table.shape();
        events.push(Event::BrowseOpened {
            request,
            browse: id,
            info: BrowseInfo {
                result,
                columns,
                identity,
                read_only,
                // @NOTE: the statistics are of the whole table.
                row_estimate: table.row_estimate(kind).filter(|_| browse.terms.is_empty()),
                sort,
            },
            rows: browse.loaded(),
        });
        self.browsing.browses.insert(id, browse);
        events
    }

    pub(super) fn browse_more(&mut self, request: RequestId, id: BrowseId) -> Vec<Event> {
        let portion = self.limits.count(LimitKey::RowsPerLoad);
        let connected = self.browse_is_connected(id);
        let browse = match idle(&mut self.browsing.browses, id) {
            Ok(browse) => browse,
            Err((kind, message)) => return vec![failed(request, kind, message)],
        };
        if !connected {
            return vec![not_open(request)];
        }
        if browse.table == FakeTable::Sleep {
            browse.in_flight = Some(request);
            return Vec::new();
        }
        let Some(data) = self.browsing.tables.get(&(browse.connection, browse.table)) else {
            return vec![missing_table(request)];
        };
        browse.load(data, portion);
        vec![Event::BrowseRows {
            request,
            browse: id,
            rows: browse.loaded(),
        }]
    }

    pub(super) fn sort_browse(
        &mut self,
        request: RequestId,
        id: BrowseId,
        sort: Option<SortKey>,
    ) -> Vec<Event> {
        let portion = self.limits.count(LimitKey::RowsPerLoad);
        let connected = self.browse_is_connected(id);
        let browse = match idle(&mut self.browsing.browses, id) {
            Ok(browse) => browse,
            Err((kind, message)) => return vec![failed(request, kind, message)],
        };
        if !connected {
            return vec![not_open(request)];
        }
        let columns = browse.table.shape().columns.len();
        if sort.is_some_and(|key| key.column as usize >= columns) {
            return vec![failed(
                request,
                ErrorKind::InvalidSelection,
                "no such column",
            )];
        }
        let Some(data) = self.browsing.tables.get(&(browse.connection, browse.table)) else {
            return vec![missing_table(request)];
        };
        let reload = browse.rows.len().max(portion);
        let result = browse.result;
        browse.sort = sort;
        browse.rows.clear();
        browse.load(data, reload);
        let rows = browse.loaded();
        let mut events = self.cancel_copy_of(result);
        events.push(Event::BrowseSorted {
            request,
            browse: id,
            sort,
            rows,
        });
        events
    }

    pub(super) fn close_browse(&mut self, id: BrowseId) -> Vec<Event> {
        let mut events: Vec<Event> = self
            .browsing
            .close(id, "the browse was closed")
            .into_iter()
            .chain(self.browsing.end_pending(id, ErrorKind::UnknownBrowse))
            .collect();
        events.extend(self.cancel_counts_of_browse(id));
        events
    }

    /// The table of a browse to count; no rows for the one whose queries never end.
    pub(super) fn browse_to_count(
        &self,
        id: BrowseId,
    ) -> Result<BrowseCount, (ErrorKind, &'static str)> {
        let Some(browse) = self.browsing.browses.get(&id) else {
            return Err((ErrorKind::UnknownBrowse, "unknown browse"));
        };
        if browse.stale {
            return Err((
                ErrorKind::StaleBrowse,
                "the browse is out of date; refresh it",
            ));
        }
        if !self.browse_is_connected(id) {
            return Err((ErrorKind::Connection, "the connection is not open"));
        }
        let data = self.browsing.tables.get(&(browse.connection, browse.table));
        let rows = data
            .filter(|_| browse.table != FakeTable::Sleep)
            .map(|data| browse.terms.rows_after(data, None, usize::MAX).len() as u64);
        Ok(BrowseCount {
            connection: browse.connection,
            rows,
        })
    }

    pub(super) fn preview_changes(
        &mut self,
        request: RequestId,
        id: BrowseId,
        changes: &ChangeSet,
    ) -> Vec<Event> {
        let browse = match idle(&mut self.browsing.browses, id) {
            Ok(browse) => browse,
            Err((kind, message)) => return vec![failed(request, kind, message)],
        };
        if let Err(message) = validate(browse, changes) {
            return vec![failed(request, ErrorKind::InvalidChange, message)];
        }
        vec![Event::ChangesPreview {
            request,
            browse: id,
            sql: preview_sql(browse, changes),
        }]
    }

    pub(super) fn apply_changes(
        &mut self,
        request: RequestId,
        id: BrowseId,
        changes: &ChangeSet,
        confirmed: bool,
    ) -> Vec<Event> {
        let portion = self.limits.count(LimitKey::RowsPerLoad);
        if !confirmed && self.browse_asks_before_writing(id) {
            return vec![guard::Refusal::UNCONFIRMED.into_event(request)];
        }
        let connected = self.browse_is_connected(id);
        let browse = match idle(&mut self.browsing.browses, id) {
            Ok(browse) => browse,
            Err((kind, message)) => return vec![failed(request, kind, message)],
        };
        if !connected {
            return vec![not_open(request)];
        }
        if let Err(message) = validate(browse, changes) {
            return vec![failed(request, ErrorKind::InvalidChange, message)];
        }
        let key = (browse.connection, browse.table);
        let Some(data) = self.browsing.tables.get_mut(&key) else {
            return vec![missing_table(request)];
        };
        let result = browse.result;
        let outcome = if loses_the_answer(changes) {
            browse.stale = true;
            ApplyOutcome::Unknown {
                error: error_info(ErrorKind::Connection, "the connection was lost"),
            }
        } else {
            apply(browse, data, changes, portion)
        };
        // @NOTE: an apply reloads the buffer, so a copy of the old rows ends first.
        let mut events = match outcome {
            ApplyOutcome::Applied { .. } => self.cancel_copy_of(result),
            _ => Vec::new(),
        };
        events.push(Event::ChangesApplied {
            request,
            browse: id,
            outcome,
        });
        events
    }

    fn browse_asks_before_writing(&self, id: BrowseId) -> bool {
        self.browsing
            .browses
            .get(&id)
            .and_then(|browse| {
                let owner = browse.connection;
                self.connections.iter().find(|known| known.id == owner)
            })
            .is_some_and(|known| known.settings.confirm_writes)
    }

    /// Loaded rows stay readable after a disconnect; only requests in flight end.
    pub(super) fn interrupt_browses_of(&mut self, connection: ConnectionId) -> Vec<Event> {
        let mut events = Vec::new();
        for id in self.browsing.ids_of(connection) {
            let in_flight = self
                .browsing
                .browses
                .get_mut(&id)
                .and_then(|browse| browse.in_flight.take());
            events.extend(in_flight.map(not_open));
        }
        for id in self.browsing.pending_of(connection) {
            events.extend(self.browsing.end_pending(id, ErrorKind::Connection));
        }
        events
    }

    pub(super) fn invalidate_browses_of(&mut self, connection: ConnectionId) -> Vec<Event> {
        let mut events = Vec::new();
        for id in self.browsing.ids_of(connection) {
            if let Some(browse) = self.browsing.browses.get_mut(&id) {
                browse.stale = true;
                events.push(Event::BrowseStale { browse: id });
            }
        }
        // @NOTE: another database has its own rows.
        self.browsing
            .tables
            .retain(|(owner, _), _| *owner != connection);
        events
    }

    /// For a deleted connection: its browses and what they wrote are gone.
    pub(super) fn close_browses_of(&mut self, connection: ConnectionId) -> Vec<Event> {
        let mut events = Vec::new();
        for id in self.browsing.pending_of(connection) {
            events.extend(self.browsing.end_pending(id, ErrorKind::UnknownBrowse));
        }
        for id in self.browsing.ids_of(connection) {
            events.extend(self.browsing.close(id, "the connection was deleted"));
            events.push(Event::BrowseClosed { browse: id });
        }
        self.browsing
            .tables
            .retain(|(owner, _), _| *owner != connection);
        events
    }

    fn browse_is_connected(&self, id: BrowseId) -> bool {
        let Some(browse) = self.browsing.browses.get(&id) else {
            return false;
        };
        self.connections
            .iter()
            .any(|known| known.id == browse.connection && known.state == ConnectionState::Connected)
    }
}

/// The checks of docs/PROJECT.md 13.6 step 1.
fn validate(browse: &Browse, changes: &ChangeSet) -> Result<(), &'static str> {
    let shape = browse.table.shape();
    if shape.read_only.is_some() {
        return Err("the browse is read-only");
    }
    let has_identity = shape.identity != RowIdentity::None;
    match changes.key {
        KeyMode::Identity if !has_identity => return Err("the table has no row identity"),
        KeyMode::AllColumns if has_identity => {
            return Err("the all-columns key is only for tables without a row identity");
        }
        _ => {}
    }
    if changes.changes.is_empty() {
        return Err("the change set is empty");
    }
    let mut named_rows = HashSet::new();
    for change in &changes.changes {
        let (row, cells, is_insert) = match change {
            RowChange::Update { row, cells } => (Some(*row), cells.as_slice(), false),
            RowChange::Insert { cells } => (None, cells.as_slice(), true),
            RowChange::Delete { row } => (Some(*row), [].as_slice(), false),
        };
        if let Some(row) = row {
            if row >= browse.rows.len() as u64 {
                return Err("the row is not loaded");
            }
            if !named_rows.insert(row) {
                return Err("a row is named twice");
            }
        }
        if matches!(change, RowChange::Update { .. }) && cells.is_empty() {
            return Err("an update names no cells");
        }
        let mut named_columns = HashSet::new();
        for cell in cells {
            if !named_columns.insert(cell.column) {
                return Err("a column is named twice in one change");
            }
            let column = shape.columns.get(cell.column as usize);
            if column.is_none_or(|column| column.read_only.is_some()) {
                return Err("the column is not editable");
            }
            if cell.value == EditValue::Default && !is_insert {
                return Err("only a new row can take the default");
            }
        }
    }
    Ok(())
}

/// Positions in the change set: deletes, then updates, then inserts (docs/PROJECT.md 13.5).
fn execution_order(changes: &[RowChange]) -> Vec<usize> {
    let rank = |change: &RowChange| match change {
        RowChange::Delete { .. } => 0,
        RowChange::Update { .. } => 1,
        RowChange::Insert { .. } => 2,
    };
    let mut order: Vec<usize> = (0..changes.len()).collect();
    order.sort_by_key(|index| changes.get(*index).map(rank));
    order
}

fn loses_the_answer(changes: &ChangeSet) -> bool {
    changes.changes.iter().any(|change| {
        let (RowChange::Update { cells, .. } | RowChange::Insert { cells }) = change else {
            return false;
        };
        cells
            .iter()
            .any(|cell| matches!(&cell.value, EditValue::Text(text) if text == "lost"))
    })
}

/// All or nothing: every change is checked before the first one is written.
fn apply(
    browse: &mut Browse,
    data: &mut TableData,
    changes: &ChangeSet,
    portion: usize,
) -> ApplyOutcome {
    let order = execution_order(&changes.changes);
    let ordered = || {
        order
            .iter()
            .filter_map(|index| Some((*index, changes.changes.get(*index)?)))
    };
    for (index, change) in ordered() {
        if let Some(reason) = rejection(browse, data, change) {
            return ApplyOutcome::RolledBack {
                change: Some(index as u32),
                reason,
            };
        }
    }
    let mut counts = ChangeCounts::default();
    for (_, change) in ordered() {
        match change {
            RowChange::Delete { row } => {
                if let Some(key) = key_of(browse, *row) {
                    data.delete(key);
                    counts.record(ChangeKind::Delete);
                }
            }
            RowChange::Update { row, cells } => {
                if let Some(key) = key_of(browse, *row) {
                    data.update(key, &assignments(cells));
                    counts.record(ChangeKind::Update);
                }
            }
            RowChange::Insert { cells } => {
                data.insert(&assignments(cells));
                counts.record(ChangeKind::Insert);
            }
        }
    }
    // @NOTE: the reload covers what was loaded, and at least the first portion.
    let reload = browse.rows.len().max(portion);
    browse.rows.clear();
    browse.load(data, reload);
    ApplyOutcome::Applied {
        counts,
        rows: Some(browse.loaded()),
        reload_error: None,
    }
}

fn key_of(browse: &Browse, row: u64) -> Option<u64> {
    let index = usize::try_from(row).ok()?;
    browse.rows.get(index).map(|row| row.key)
}

fn assignments(cells: &[CellEdit]) -> Vec<(u32, EditValue)> {
    cells
        .iter()
        .map(|cell| (cell.column, cell.value.clone()))
        .collect()
}

fn rejection(browse: &Browse, data: &TableData, change: &RowChange) -> Option<ChangeRejection> {
    let (row, cells) = match change {
        RowChange::Update { row, cells } => (Some(*row), cells.as_slice()),
        RowChange::Insert { cells } => (None, cells.as_slice()),
        RowChange::Delete { row } => (Some(*row), [].as_slice()),
    };
    let gone = row
        .and_then(|row| key_of(browse, row))
        .is_some_and(|key| data.row(key).is_none());
    if gone {
        return Some(ChangeRejection::Conflict { matched: 0 });
    }
    // @NOTE: a delete matches the whole loaded row, so a value changed elsewhere refuses it.
    let changed = matches!(change, RowChange::Delete { .. })
        && row
            .and_then(|row| usize::try_from(row).ok())
            .and_then(|row| browse.rows.get(row))
            .is_some_and(|loaded| data.row(loaded.key).as_ref() != Some(&loaded.values));
    if changed {
        return Some(ChangeRejection::Conflict { matched: 0 });
    }
    cells.iter().find_map(|cell| {
        let EditValue::Text(text) = &cell.value else {
            return None;
        };
        match text.as_str() {
            "conflict" => Some(ChangeRejection::Conflict { matched: 0 }),
            "duplicate" => Some(ChangeRejection::Conflict { matched: 2 }),
            "fail" => Some(ChangeRejection::Database(constraint_violation())),
            _ => None,
        }
    })
}

fn constraint_violation() -> DatabaseError {
    DatabaseError {
        sqlstate: "23514".to_string(),
        message: "check constraint violated".to_string(),
        detail: None,
        hint: None,
        position: None,
    }
}

/// Readable and deterministic, not any server's dialect: rows are named by buffer index.
fn preview_sql(browse: &Browse, changes: &ChangeSet) -> String {
    let table = format!("{}.{}", browse.name.schema, browse.name.name);
    let columns = browse.table.shape().columns;
    let name_of = |cell: &CellEdit| {
        columns
            .get(cell.column as usize)
            .map_or("?", |column| column.meta.name.as_str())
            .to_string()
    };
    let mut lines = vec!["BEGIN;".to_string()];
    for index in execution_order(&changes.changes) {
        let Some(change) = changes.changes.get(index) else {
            continue;
        };
        let statement = match change {
            RowChange::Delete { row } => format!("DELETE FROM {table} WHERE row = {row};"),
            RowChange::Update { row, cells } => {
                let assigned: Vec<String> = cells
                    .iter()
                    .map(|cell| format!("{} = {}", name_of(cell), literal(&cell.value)))
                    .collect();
                format!(
                    "UPDATE {table} SET {} WHERE row = {row};",
                    assigned.join(", ")
                )
            }
            RowChange::Insert { cells } => insert_sql(&table, cells, name_of),
        };
        lines.push(format!("{statement} -- expects 1 row"));
    }
    lines.push("COMMIT;".to_string());
    lines.join("\n")
}

fn insert_sql(table: &str, cells: &[CellEdit], name_of: impl Fn(&CellEdit) -> String) -> String {
    let (names, values): (Vec<String>, Vec<String>) = cells
        .iter()
        .filter(|cell| cell.value != EditValue::Default)
        .map(|cell| (name_of(cell), literal(&cell.value)))
        .unzip();
    if names.is_empty() {
        return format!("INSERT INTO {table} DEFAULT VALUES;");
    }
    format!(
        "INSERT INTO {table} ({}) VALUES ({});",
        names.join(", "),
        values.join(", ")
    )
}

fn literal(value: &EditValue) -> String {
    match value {
        EditValue::Text(text) => format!("'{}'", text.replace('\'', "''")),
        EditValue::Null => "NULL".to_string(),
        EditValue::Default => "DEFAULT".to_string(),
    }
}

pub(super) fn not_open(request: RequestId) -> Event {
    failed(request, ErrorKind::Connection, "the connection is not open")
}

pub(super) fn missing_table(request: RequestId) -> Event {
    let message = "the table does not exist";
    let database = DatabaseError {
        sqlstate: "42P01".to_string(),
        message: message.to_string(),
        detail: None,
        hint: None,
        position: None,
    };
    Event::RequestFailed {
        request,
        error: ErrorInfo {
            database: Some(database),
            ..error_info(ErrorKind::Database, message)
        },
    }
}
