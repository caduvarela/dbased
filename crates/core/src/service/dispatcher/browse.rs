//! Table browse and row editing in the dispatcher (docs/PROJECT.md 13.1, 13.4 to 13.8). The
//! dispatcher owns every `BrowseEntry`; the database work runs in spawned tasks that hand their
//! results back as a `BrowseCompletion`.

use std::sync::Arc;

use dbased_commands::CoreSentence;
use dbased_commands::{
    ApplyOutcome, BrowseEnd, BrowseId, ChangeSet, ConnectionId, DatabaseKind, Event, LimitKey,
    LoadedRows, RequestId, ResultId, RowFilter, SortDirection, SortKey, TableName, Value,
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::{Completion, Dispatcher, TaskRole};
use crate::browse::{
    ApplyReport, BrowseRow, EditDialect, EditPlan, LoadedRow, PageCursor, TableShape, check_filter,
    plan_changes, render_preview, validate_changes,
};
use crate::service::copy::{Origin, ResultSource};
use crate::service::error_info::error_info;
use crate::service::results::ResultRows;
use crate::{CoreError, Driver, SessionLimits, TableRef};

pub(super) struct BrowseEntry {
    pub(super) connection: ConnectionId,
    generation: u64,
    shape: Arc<TableShape>,
    dialect: &'static dyn EditDialect,
    /// The driver's own caps, above the user's.
    ceiling: SessionLimits,
    limits: SessionLimits,
    result: ResultId,
    rows: ResultRows,
    // @NOTE: SQLite `rowid` identity only; parallel to `rows`.
    rowids: Vec<i64>,
    cursor: PageCursor,
    sort: Option<SortKey>,
    /// As it was asked for, to tell a refresh from another filter.
    filter: Option<RowFilter>,
    end: BrowseEnd,
    bytes: usize,
    busy: bool,
    // @NOTE: set when the buffer stopped reflecting the database, so nothing is read or
    // written on the strength of it again (13.1).
    stale: bool,
    // @NOTE: resolves when a running apply has finished, so a disconnect can wait for it (13.1).
    applying: Option<oneshot::Receiver<()>>,
}

/// A running `OpenBrowse`, `BrowseMore` or `SortBrowse`, which `CancelBrowse` can stop.
pub(super) struct BrowseRead {
    stop: CancellationToken,
    cancelled: bool,
}

/// An `OpenBrowse` still describing or loading its first portion.
pub(super) struct PendingOpen {
    generation: u64,
    connection: ConnectionId,
    kind: DatabaseKind,
}

/// Rows read from a table, with where to read on.
pub(super) struct Loaded {
    rows: Vec<BrowseRow>,
    cursor: PageCursor,
    more: bool,
}

pub(super) struct Opened {
    shape: TableShape,
    filter: Option<RowFilter>,
    sort: Option<SortKey>,
    dialect: &'static dyn EditDialect,
    limits: SessionLimits,
    loaded: Loaded,
}

pub(super) struct Applied {
    report: ApplyReport,
    // @NOTE: `None` when nothing was committed, so there was nothing to reload.
    reload: Option<Result<Loaded, CoreError>>,
}

pub(super) enum BrowseWork {
    Opened(Result<Opened, CoreError>),
    More(Result<Loaded, CoreError>),
    Sorted(Option<SortKey>, Result<Loaded, CoreError>),
    Applied(Result<Applied, CoreError>),
}

pub(super) struct BrowseCompletion {
    request: RequestId,
    browse: BrowseId,
    generation: u64,
    work: BrowseWork,
}

impl BrowseWork {
    /// What a cancelled read comes to, whatever the server answered meanwhile.
    fn cancelled(self) -> Self {
        let cancelled = CoreError::BrowseCancelled;
        match self {
            Self::Opened(_) => Self::Opened(Err(cancelled)),
            Self::More(_) => Self::More(Err(cancelled)),
            Self::Sorted(sort, _) => Self::Sorted(sort, Err(cancelled)),
            Self::Applied(applied) => Self::Applied(applied),
        }
    }
}

impl BrowseEntry {
    fn count(&self) -> u64 {
        self.rows
            .read()
            .map_or(0, |rows| u64::try_from(rows.len()).unwrap_or(u64::MAX))
    }

    /// Whether the browse can take another request.
    fn available(&self) -> Result<(), CoreError> {
        if self.stale {
            return Err(CoreError::StaleBrowse);
        }
        if self.busy {
            return Err(CoreError::BrowseBusy);
        }
        Ok(())
    }

    fn loaded(&self) -> LoadedRows {
        LoadedRows {
            count: self.count(),
            end: self.end,
        }
    }

    /// The row as the browse loaded it: the Core's own copy, never the UI's (13.4).
    fn loaded_row(&self, index: u64) -> Option<LoadedRow> {
        let position = usize::try_from(index).ok()?;
        let rows = self.rows.read().ok()?;
        let values = rows.get(position)?.clone();
        let rowid = self.rowids.get(position).copied();
        Some(LoadedRow { values, rowid })
    }

    fn plan(&self, changes: &ChangeSet) -> Result<EditPlan, CoreError> {
        let loaded = |index: u64| self.loaded_row(index);
        validate_changes(self.dialect, &self.shape, changes, self.count(), &loaded)?;
        plan_changes(self.dialect, &self.shape, changes, &loaded)
    }

    /// Empties the buffer for a reload; the `ResultId` stays.
    fn reset(&mut self) -> Result<(), CoreError> {
        self.rows
            .write()
            .map_err(|_| CoreError::Internal("a result buffer lock was poisoned".to_owned()))?
            .clear();
        self.rowids.clear();
        self.bytes = 0;
        self.cursor = PageCursor::first(self.sort);
        self.end = BrowseEnd::EndOfTable;
        Ok(())
    }

    /// Appends a portion, stopping at the 2.3 caps (13.1).
    fn absorb(&mut self, loaded: Loaded) -> Result<(), CoreError> {
        let Loaded { rows, cursor, more } = loaded;
        let mut buffer = self
            .rows
            .write()
            .map_err(|_| CoreError::Internal("a result buffer lock was poisoned".to_owned()))?;
        let mut capped = false;
        for row in rows {
            let size = estimated_size(&row.values);
            let rows_full = u64::try_from(buffer.len()).unwrap_or(u64::MAX) >= self.limits.max_rows;
            let bytes_full =
                !buffer.is_empty() && self.bytes.saturating_add(size) > self.limits.max_bytes;
            if rows_full || bytes_full {
                capped = true;
                break;
            }
            self.bytes = self.bytes.saturating_add(size);
            buffer.push(row.values);
            if let Some(rowid) = row.rowid {
                self.rowids.push(rowid);
            }
        }
        let full = u64::try_from(buffer.len()).unwrap_or(u64::MAX) >= self.limits.max_rows;
        self.end = if capped || (more && full) {
            BrowseEnd::CapReached
        } else if more {
            BrowseEnd::MoreAvailable
        } else {
            BrowseEnd::EndOfTable
        };
        self.cursor = cursor;
        Ok(())
    }
}

/// Approximate in-memory size of a row, for the memory cap (2.3).
fn estimated_size(row: &[Value]) -> usize {
    row.iter()
        .map(|value| {
            std::mem::size_of::<Value>()
                + match value {
                    Value::Decimal(text)
                    | Value::Text(text)
                    | Value::Timestamp(text)
                    | Value::Date(text)
                    | Value::Time(text)
                    | Value::Uuid(text)
                    | Value::Json(text)
                    | Value::Unknown(text) => text.len(),
                    Value::Bytes(bytes) => bytes.len(),
                    Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => 0,
                }
        })
        .sum()
}

/// Reads portions from `cursor` until `target` rows are loaded or the table ends.
async fn load_portions(
    driver: &dyn Driver,
    shape: &TableShape,
    mut cursor: PageCursor,
    target: u64,
    portion: u64,
    stop: &CancellationToken,
) -> Result<Loaded, CoreError> {
    let mut rows: Vec<BrowseRow> = Vec::new();
    let mut more = false;
    loop {
        let loaded = u64::try_from(rows.len()).unwrap_or(u64::MAX);
        let wanted = portion.min(target.saturating_sub(loaded));
        if wanted == 0 {
            // @NOTE: the target is reached; whether the table goes on is what the last page said.
            break;
        }
        let page = driver
            .fetch_browse_page_until(shape, &cursor, wanted, stop)
            .await?;
        rows.extend(page.rows);
        cursor = page.next;
        more = page.more;
        if !more {
            break;
        }
    }
    Ok(Loaded { rows, cursor, more })
}

/// The order a browse had, by the column's name: the table is described anew and may differ.
pub(super) type KeptSort = (String, SortDirection);

/// Puts the filter into the shape, checked, so that every read of the browse follows it.
async fn narrow(
    driver: &dyn Driver,
    dialect: &dyn EditDialect,
    shape: &mut TableShape,
    filter: Option<&RowFilter>,
) -> Result<(), CoreError> {
    let Some(filter) = filter else {
        return Ok(());
    };
    shape.filter = check_filter(dialect, shape, filter)?;
    // @NOTE: the statistics are of the whole table.
    shape.row_estimate = None;
    driver.check_filter(shape).await
}

async fn open_table(
    driver: Arc<dyn Driver>,
    table: TableRef,
    filter: Option<RowFilter>,
    kept: Option<KeptSort>,
    portion: u64,
    stop: CancellationToken,
) -> Result<Opened, CoreError> {
    let dialect = driver
        .edit_dialect()
        .ok_or(CoreError::NotImplemented("table browse"))?;
    let mut shape = driver.describe_table(&table).await?;
    narrow(driver.as_ref(), dialect, &mut shape, filter.as_ref()).await?;
    let sort = kept.and_then(|(name, direction)| {
        let column = shape
            .columns
            .iter()
            .position(|column| column.name == name)?;
        let column = column as u32;
        Some(SortKey { column, direction })
    });
    let start = PageCursor::first(sort);
    let loaded = load_portions(driver.as_ref(), &shape, start, portion, portion, &stop).await?;
    Ok(Opened {
        sort,
        shape,
        filter,
        dialect,
        limits: driver.session_limits(),
        loaded,
    })
}

async fn apply_and_reload(
    driver: Arc<dyn Driver>,
    shape: Arc<TableShape>,
    plan: EditPlan,
    start: PageCursor,
    target: u64,
    portion: u64,
) -> Result<Applied, CoreError> {
    let report = driver.apply_edits(&plan).await?;
    let reload = match report {
        ApplyReport::Committed(_) => {
            // @NOTE: a committed apply is always read back, so nothing stops this.
            let stop = CancellationToken::new();
            Some(load_portions(driver.as_ref(), &shape, start, target, portion, &stop).await)
        }
        ApplyReport::RolledBack { .. } | ApplyReport::Unknown { .. } => None,
    };
    Ok(Applied { report, reload })
}

impl Dispatcher {
    pub(super) fn driver_of(&self, connection: ConnectionId) -> Result<Arc<dyn Driver>, CoreError> {
        self.connections
            .get(&connection)
            .ok_or(CoreError::UnknownConnection)?
            .open_driver()
    }

    /// What an open browse shows, with a token that closing the browse cancels.
    pub(super) fn browse_to_count(
        &mut self,
        browse: BrowseId,
    ) -> Result<(ConnectionId, Arc<TableShape>, CancellationToken), CoreError> {
        let entry = self.browses.get(&browse).ok_or(CoreError::UnknownBrowse)?;
        if entry.stale {
            return Err(CoreError::StaleBrowse);
        }
        let token = self.browse_stops.entry(browse).or_default().child_token();
        Ok((entry.connection, Arc::clone(&entry.shape), token))
    }

    /// The token of one read, which closing the browse cancels too.
    fn start_read(&mut self, request: RequestId, browse: BrowseId) -> CancellationToken {
        let stop = self.browse_stops.entry(browse).or_default().child_token();
        let read = BrowseRead {
            stop: stop.clone(),
            cancelled: false,
        };
        self.browse_reads.insert(request, read);
        stop
    }

    /// Whether the user cancelled the read that just ended.
    fn end_read(&mut self, request: RequestId) -> bool {
        self.browse_reads
            .remove(&request)
            .is_some_and(|read| read.cancelled)
    }

    /// Stops a read on the server; its request fails once it has ended.
    pub(super) fn cancel_browse(&mut self, request: RequestId) {
        if let Some(read) = self.browse_reads.get_mut(&request) {
            read.cancelled = true;
            read.stop.cancel();
        }
    }

    /// The table, filter and order of an open browse.
    pub(super) fn browse_to_export(
        &self,
        browse: BrowseId,
    ) -> Result<(ConnectionId, Arc<TableShape>, Option<SortKey>), CoreError> {
        let entry = self.browses.get(&browse).ok_or(CoreError::UnknownBrowse)?;
        if entry.stale {
            return Err(CoreError::StaleBrowse);
        }
        Ok((entry.connection, Arc::clone(&entry.shape), entry.sort))
    }

    pub(super) async fn open_browse(
        &mut self,
        request: RequestId,
        browse: BrowseId,
        connection: ConnectionId,
        table: TableName,
        filter: Option<RowFilter>,
    ) {
        let driver = match self.driver_of(connection) {
            Ok(driver) => driver,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        let Some(entry) = self.connections.get(&connection) else {
            return self.fail(request, &CoreError::UnknownConnection).await;
        };
        let kind = entry.settings.kind();
        self.next_generation += 1;
        let generation = self.next_generation;
        let table = TableRef {
            schema: table.schema,
            name: table.name,
        };
        let kept = self.kept_sort(browse, connection, &table, filter.as_ref());
        self.drop_browse(browse);
        self.opening.insert(
            browse,
            PendingOpen {
                generation,
                connection,
                kind,
            },
        );
        let stop = self.start_read(request, browse);
        let portion = self.limits.get(LimitKey::RowsPerLoad);
        let task = async move {
            let work =
                BrowseWork::Opened(open_table(driver, table, filter, kept, portion, stop).await);
            Completion::Browse(BrowseCompletion {
                request,
                browse,
                generation,
                work,
            })
        };
        self.spawn_task(
            TaskRole::Browse {
                request,
                browse,
                generation,
                applying: false,
            },
            task,
        );
    }

    /// The order to keep when a browse is replaced by one of the same table and filter.
    fn kept_sort(
        &self,
        browse: BrowseId,
        connection: ConnectionId,
        table: &TableRef,
        filter: Option<&RowFilter>,
    ) -> Option<KeptSort> {
        let entry = self.browses.get(&browse)?;
        let same_rows = entry.shape.table == *table && entry.filter.as_ref() == filter;
        if entry.connection != connection || !same_rows {
            return None;
        }
        let sort = entry.sort?;
        let column = entry.shape.columns.get(sort.column as usize)?;
        Some((column.name.clone(), sort.direction))
    }

    /// Reads the rows again in another order, as many as were loaded; the old ones stay until
    /// the new are here, so a refused order changes nothing.
    pub(super) async fn sort_browse(
        &mut self,
        request: RequestId,
        browse: BrowseId,
        sort: Option<SortKey>,
    ) {
        let Some(entry) = self.browses.get(&browse) else {
            self.fail(request, &CoreError::UnknownBrowse).await;
            return;
        };
        if let Err(error) = entry.available() {
            self.fail(request, &error).await;
            return;
        }
        if sort.is_some_and(|key| key.column as usize >= entry.shape.columns.len()) {
            let error = CoreError::InvalidSelection(CoreSentence::NoSuchCell.english());
            self.fail(request, &error).await;
            return;
        }
        let driver = match self.driver_of(entry.connection) {
            Ok(driver) => driver,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        let portion = self.limits.get(LimitKey::RowsPerLoad);
        let limits = SessionLimits::from(&self.limits).within(entry.ceiling);
        let target = entry.count().max(portion).min(limits.max_rows);
        let shape = entry.shape.clone();
        let generation = entry.generation;
        let stop = self.start_read(request, browse);
        let Some(entry) = self.browses.get_mut(&browse) else {
            return;
        };
        entry.busy = true;
        entry.limits = limits;
        let task = async move {
            let start = PageCursor::first(sort);
            let loaded =
                load_portions(driver.as_ref(), &shape, start, target, portion, &stop).await;
            Completion::Browse(BrowseCompletion {
                request,
                browse,
                generation,
                work: BrowseWork::Sorted(sort, loaded),
            })
        };
        self.spawn_task(
            TaskRole::Browse {
                request,
                browse,
                generation,
                applying: false,
            },
            task,
        );
    }

    async fn complete_sort(
        &mut self,
        request: RequestId,
        browse: BrowseId,
        generation: u64,
        (sort, loaded): (Option<SortKey>, Result<Loaded, CoreError>),
    ) {
        if loaded.is_ok()
            && let Some(entry) = self.browses.get(&browse)
        {
            self.results.cancel_copies(entry.result);
        }
        let Some(entry) = self.live_browse(browse, generation) else {
            self.fail(request, &CoreError::UnknownBrowse).await;
            return;
        };
        entry.busy = false;
        let installed = loaded.and_then(|loaded| {
            entry.sort = sort;
            entry.reset()?;
            entry.absorb(loaded)
        });
        match installed {
            Ok(()) => {
                let rows = entry.loaded();
                self.emit(Event::BrowseSorted {
                    request,
                    browse,
                    sort,
                    rows,
                })
                .await;
            }
            Err(error) => self.fail(request, &error).await,
        }
    }

    pub(super) async fn browse_more(&mut self, request: RequestId, browse: BrowseId) {
        let Some(entry) = self.browses.get_mut(&browse) else {
            self.fail(request, &CoreError::UnknownBrowse).await;
            return;
        };
        if let Err(error) = entry.available() {
            self.fail(request, &error).await;
            return;
        }
        let connection = entry.connection;
        let driver = match self.driver_of(connection) {
            Ok(driver) => driver,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        let Some(entry) = self.browses.get_mut(&browse) else {
            return;
        };
        if entry.end != BrowseEnd::MoreAvailable {
            let rows = entry.loaded();
            self.emit(Event::BrowseRows {
                request,
                browse,
                rows,
            })
            .await;
            return;
        }
        entry.busy = true;
        entry.limits = SessionLimits::from(&self.limits).within(entry.ceiling);
        let portion = self.limits.get(LimitKey::RowsPerLoad);
        let shape = entry.shape.clone();
        let cursor = entry.cursor.clone();
        let generation = entry.generation;
        let stop = self.start_read(request, browse);
        let task = async move {
            let work = BrowseWork::More(
                load_portions(driver.as_ref(), &shape, cursor, portion, portion, &stop).await,
            );
            Completion::Browse(BrowseCompletion {
                request,
                browse,
                generation,
                work,
            })
        };
        self.spawn_task(
            TaskRole::Browse {
                request,
                browse,
                generation,
                applying: false,
            },
            task,
        );
    }

    pub(super) fn close_browse(&mut self, browse: BrowseId) {
        self.opening.remove(&browse);
        self.drop_browse(browse);
    }

    fn drop_browse(&mut self, browse: BrowseId) {
        self.stop_browse(browse);
        if let Some(entry) = self.browses.remove(&browse) {
            self.results.release(entry.result);
        }
    }

    fn stop_browse(&mut self, browse: BrowseId) {
        if let Some(stop) = self.browse_stops.remove(&browse) {
            stop.cancel();
        }
    }

    /// Stops what the connection's browses are reading, which would hold its pool open.
    pub(super) fn stop_browses_of(&mut self, connection: ConnectionId) {
        let opening = self
            .opening
            .iter()
            .filter(|(_, pending)| pending.connection == connection)
            .map(|(id, _)| *id);
        let open = self
            .browses
            .iter()
            .filter(|(_, entry)| entry.connection == connection)
            .map(|(id, _)| *id);
        let reading: Vec<BrowseId> = opening.chain(open).collect();
        for browse in reading {
            self.stop_browse(browse);
        }
    }

    /// The connection now points elsewhere: what its browses loaded belongs to another
    /// database (13.1). Opens still loading are dropped with them.
    pub(super) async fn invalidate_browses_of(&mut self, connection: ConnectionId) {
        self.opening
            .retain(|_, pending| pending.connection != connection);
        let mut ids: Vec<BrowseId> = Vec::new();
        for (id, entry) in &mut self.browses {
            if entry.connection == connection {
                entry.stale = true;
                ids.push(*id);
            }
        }
        ids.sort();
        for browse in ids {
            self.emit(Event::BrowseStale { browse }).await;
        }
    }

    /// The connection was deleted: its browses are gone (13.1).
    pub(super) async fn close_browses_of(&mut self, connection: ConnectionId) {
        self.stop_browses_of(connection);
        self.opening
            .retain(|_, pending| pending.connection != connection);
        let mut ids: Vec<BrowseId> = self
            .browses
            .iter()
            .filter(|(_, entry)| entry.connection == connection)
            .map(|(id, _)| *id)
            .collect();
        ids.sort();
        for browse in ids {
            self.drop_browse(browse);
            self.emit(Event::BrowseClosed { browse }).await;
        }
    }

    /// What resolves when the applies running on `connection` have finished. A disconnect waits
    /// for them before the pool closes and never interrupts one (13.1).
    pub(super) fn apply_waiters_of(
        &mut self,
        connection: ConnectionId,
    ) -> Vec<oneshot::Receiver<()>> {
        self.browses
            .values_mut()
            .filter(|entry| entry.connection == connection)
            .filter_map(|entry| entry.applying.take())
            .collect()
    }

    pub(super) async fn preview_changes(
        &mut self,
        request: RequestId,
        browse: BrowseId,
        changes: ChangeSet,
    ) {
        let Some(entry) = self.browses.get(&browse) else {
            self.fail(request, &CoreError::UnknownBrowse).await;
            return;
        };
        if let Err(error) = entry.available() {
            self.fail(request, &error).await;
            return;
        }
        match entry.plan(&changes) {
            Ok(plan) => {
                let sql = render_preview(entry.dialect, &plan);
                self.emit(Event::ChangesPreview {
                    request,
                    browse,
                    sql,
                })
                .await;
            }
            Err(error) => self.fail(request, &error).await,
        }
    }

    pub(super) async fn apply_changes(
        &mut self,
        request: RequestId,
        browse: BrowseId,
        changes: ChangeSet,
        confirmed: bool,
    ) {
        let Some(entry) = self.browses.get(&browse) else {
            self.fail(request, &CoreError::UnknownBrowse).await;
            return;
        };
        // @NOTE: applying always writes, so there is no statement to judge.
        let asks = self
            .connections
            .get(&entry.connection)
            .is_some_and(|connection| connection.settings.confirm_writes);
        if asks && !confirmed {
            self.fail(request, &CoreError::WriteNotConfirmed).await;
            return;
        }
        if let Err(error) = entry.available() {
            self.fail(request, &error).await;
            return;
        }
        let driver = match self.driver_of(entry.connection) {
            Ok(driver) => driver,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        let plan = match entry.plan(&changes) {
            Ok(plan) => plan,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        let shape = entry.shape.clone();
        let generation = entry.generation;
        // @NOTE: the reload covers what was loaded, and at least the first portion (13.6).
        let portion = self.limits.get(LimitKey::RowsPerLoad);
        let limits = SessionLimits::from(&self.limits).within(entry.ceiling);
        let target = entry.count().max(portion).min(limits.max_rows);
        let (done, applying) = oneshot::channel();
        let Some(entry) = self.browses.get_mut(&browse) else {
            return;
        };
        entry.busy = true;
        entry.limits = limits;
        entry.applying = Some(applying);
        let start = PageCursor::first(entry.sort);
        let task = async move {
            let reload = apply_and_reload(driver, shape, plan, start, target, portion);
            let work = BrowseWork::Applied(reload.await);
            done.send(()).ok();
            Completion::Browse(BrowseCompletion {
                request,
                browse,
                generation,
                work,
            })
        };
        self.spawn_task(
            TaskRole::Browse {
                request,
                browse,
                generation,
                applying: true,
            },
            task,
        );
    }

    pub(super) async fn complete_browse(&mut self, done: BrowseCompletion) {
        let BrowseCompletion {
            request,
            browse,
            generation,
            work,
        } = done;
        let work = if self.end_read(request) {
            work.cancelled()
        } else {
            work
        };
        match work {
            BrowseWork::Opened(opened) => {
                self.complete_open(request, browse, generation, opened)
                    .await;
            }
            BrowseWork::More(loaded) => {
                self.complete_more(request, browse, generation, loaded)
                    .await;
            }
            BrowseWork::Sorted(sort, loaded) => {
                self.complete_sort(request, browse, generation, (sort, loaded))
                    .await;
            }
            BrowseWork::Applied(applied) => {
                self.complete_apply(request, browse, generation, applied)
                    .await;
            }
        }
    }

    async fn complete_open(
        &mut self,
        request: RequestId,
        browse: BrowseId,
        generation: u64,
        opened: Result<Opened, CoreError>,
    ) {
        let current = self
            .opening
            .get(&browse)
            .is_some_and(|pending| pending.generation == generation);
        if !current {
            self.fail(request, &CoreError::UnknownBrowse).await;
            return;
        }
        let Some(pending) = self.opening.remove(&browse) else {
            return;
        };
        let opened = match opened {
            Ok(opened) => opened,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        if let Err(error) = self.install_browse(request, browse, generation, pending, opened) {
            self.fail(request, &error).await;
            return;
        }
        let Some(entry) = self.browses.get(&browse) else {
            return;
        };
        let mut info = entry.shape.info(entry.result);
        info.sort = entry.sort;
        let event = Event::BrowseOpened {
            request,
            browse,
            info,
            rows: entry.loaded(),
        };
        self.emit(event).await;
    }

    fn install_browse(
        &mut self,
        request: RequestId,
        browse: BrowseId,
        generation: u64,
        pending: PendingOpen,
        opened: Opened,
    ) -> Result<(), CoreError> {
        let Opened {
            shape,
            filter,
            sort,
            dialect,
            limits: ceiling,
            loaded,
        } = opened;
        let result = ResultId {
            request,
            statement: 0,
        };
        let rows = self.results.create_browse(result)?;
        let shape = Arc::new(shape);
        let columns = shape.info(result).columns;
        let source = ResultSource {
            columns: columns.into_iter().map(|column| column.meta).collect(),
            kind: pending.kind,
            dialect: Some(dialect),
            origin: Origin::Table(Arc::clone(&shape)),
        };
        self.results.describe(result, source);
        let mut entry = BrowseEntry {
            connection: pending.connection,
            generation,
            shape,
            dialect,
            ceiling,
            limits: SessionLimits::from(&self.limits).within(ceiling),
            result,
            rows,
            rowids: Vec::new(),
            cursor: PageCursor::first(sort),
            sort,
            filter,
            end: BrowseEnd::EndOfTable,
            bytes: 0,
            busy: false,
            stale: false,
            applying: None,
        };
        if let Err(error) = entry.absorb(loaded) {
            self.results.release(result);
            return Err(error);
        }
        self.browses.insert(browse, entry);
        Ok(())
    }

    /// The entry a completed request belongs to, unless it was replaced or closed meanwhile.
    fn live_browse(&mut self, browse: BrowseId, generation: u64) -> Option<&mut BrowseEntry> {
        self.browses
            .get_mut(&browse)
            .filter(|entry| entry.generation == generation)
    }

    async fn complete_more(
        &mut self,
        request: RequestId,
        browse: BrowseId,
        generation: u64,
        loaded: Result<Loaded, CoreError>,
    ) {
        let Some(entry) = self.live_browse(browse, generation) else {
            self.fail(request, &CoreError::UnknownBrowse).await;
            return;
        };
        entry.busy = false;
        let absorbed = loaded.and_then(|loaded| entry.absorb(loaded));
        match absorbed {
            Ok(()) => {
                let rows = entry.loaded();
                self.emit(Event::BrowseRows {
                    request,
                    browse,
                    rows,
                })
                .await;
            }
            Err(error) => self.fail(request, &error).await,
        }
    }

    async fn complete_apply(
        &mut self,
        request: RequestId,
        browse: BrowseId,
        generation: u64,
        applied: Result<Applied, CoreError>,
    ) {
        let applied = match applied {
            Ok(applied) => applied,
            Err(error) => {
                if let Some(entry) = self.live_browse(browse, generation) {
                    entry.busy = false;
                }
                self.fail(request, &error).await;
                return;
            }
        };
        // @NOTE: before the reload empties the buffer.
        let reloaded = matches!(applied.reload, Some(Ok(_)));
        if reloaded && let Some(entry) = self.browses.get(&browse) {
            self.results.cancel_copies(entry.result);
        }
        let entry = self.live_browse(browse, generation);
        let outcome = match (applied.report, applied.reload) {
            (ApplyReport::Unknown { message }, _) => {
                if let Some(entry) = entry {
                    entry.busy = false;
                    entry.stale = true;
                }
                unknown_outcome(message)
            }
            (ApplyReport::RolledBack { change, reason }, _) => {
                if let Some(entry) = entry {
                    entry.busy = false;
                }
                ApplyOutcome::RolledBack { change, reason }
            }
            (ApplyReport::Committed(counts), reload) => {
                let (rows, reload_error) = match entry {
                    Some(entry) => {
                        entry.busy = false;
                        install_reload(entry, reload)
                    }
                    // @NOTE: the browse was closed meanwhile; the data is committed all the same.
                    None => (None, None),
                };
                ApplyOutcome::Applied {
                    counts,
                    rows,
                    reload_error,
                }
            }
        };
        self.emit(Event::ChangesApplied {
            request,
            browse,
            outcome,
        })
        .await;
    }

    /// A panicked browse task still owes its request a terminal event and its entry a clean-up.
    /// One that was applying may have committed before it died.
    pub(super) async fn browse_task_failed(
        &mut self,
        request: RequestId,
        browse: BrowseId,
        generation: u64,
        applying: bool,
    ) {
        self.end_read(request);
        if let Some(entry) = self.live_browse(browse, generation) {
            entry.busy = false;
            entry.stale |= applying;
        }
        if applying {
            let outcome = unknown_outcome("the apply stopped unexpectedly".to_owned());
            self.emit(Event::ChangesApplied {
                request,
                browse,
                outcome,
            })
            .await;
            return;
        }
        if self
            .opening
            .get(&browse)
            .is_some_and(|pending| pending.generation == generation)
        {
            self.opening.remove(&browse);
        }
        let error = CoreError::Internal("a background task panicked".into());
        self.fail(request, &error).await;
    }
}

fn unknown_outcome(message: String) -> ApplyOutcome {
    ApplyOutcome::Unknown {
        error: error_info(&CoreError::Connection(message)),
    }
}

/// Replaces the buffer with the reloaded rows. A failed reload keeps the old buffer and says
/// why (13.6 step 5).
fn install_reload(
    entry: &mut BrowseEntry,
    reload: Option<Result<Loaded, CoreError>>,
) -> (Option<LoadedRows>, Option<dbased_commands::ErrorInfo>) {
    let reloaded = match reload {
        Some(Ok(loaded)) => entry.reset().and_then(|()| entry.absorb(loaded)),
        Some(Err(error)) => Err(error),
        None => Err(CoreError::Internal("the reload did not run".to_owned())),
    };
    match reloaded {
        Ok(()) => (Some(entry.loaded()), None),
        Err(error) => (None, Some(error_info(&error))),
    }
}
