//! Drains a statement's row sink into the result buffer (docs/PROJECT.md 2.3, 26.1).

use async_channel::Sender;
use dbased_commands::{ColumnMeta, Event, ResultId, TabId, Value};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::{BATCH_LIMIT, PROGRESS_INTERVAL, ResultKind, emit};
use crate::service::copy::{Origin, QueryOrigin, ResultSource};
use crate::service::error_info::error_info;
use crate::service::results::{ResultRows, ResultStore, append_rows};
use crate::{ColumnSource, CoreError, RowSinkMessage};

/// Drains the row sink into the result buffer and reports progress.
pub(super) struct Collector {
    events: Sender<Event>,
    results: ResultStore,
    owner: (TabId, u64),
    pub(super) result: ResultId,
    pub(super) kind: ResultKind,
    rows: Option<ResultRows>,
    started: bool,
    pub(super) has_columns: bool,
    pub(super) buffered: u64,
    last_progress: Option<Instant>,
    failure: Option<CoreError>,
    /// Set while the rows of a new run wait to replace the result's.
    staged: Option<Staged>,
}

#[derive(Default)]
struct Staged {
    columns: Vec<ColumnMeta>,
    origins: Vec<Option<ColumnSource>>,
}

impl Collector {
    pub(super) fn new(
        events: Sender<Event>,
        results: ResultStore,
        owner: (TabId, u64),
        result: ResultId,
        kind: ResultKind,
    ) -> Self {
        Self {
            events,
            results,
            owner,
            result,
            kind,
            rows: None,
            started: false,
            has_columns: false,
            buffered: 0,
            last_progress: None,
            failure: None,
            staged: None,
        }
    }

    /// Collects aside and tells the UI nothing until `commit`.
    pub(super) fn staged(
        events: Sender<Event>,
        results: ResultStore,
        owner: (TabId, u64),
        result: ResultId,
        kind: ResultKind,
    ) -> Self {
        Self {
            staged: Some(Staged::default()),
            ..Self::new(events, results, owner, result, kind)
        }
    }

    /// Replaces the result's rows with the staged ones, all at once; later rows join them.
    pub(super) async fn commit(&mut self) -> Result<(), CoreError> {
        self.ensure_started().await;
        let Some(staged) = self.staged.take() else {
            return Ok(());
        };
        let Some(rows) = self.rows.take() else {
            return Ok(());
        };
        let source = self.source(&staged.columns);
        self.rows = self.results.replace(self.result, &rows, source)?;
        self.results.set_sources(self.result, staged.origins);
        let event = Event::RowsReplaced {
            result: self.result,
            columns: staged.columns,
        };
        emit(&self.events, event).await;
        Ok(())
    }

    /// Reads until the outcome or until the sink closes. It keeps reading even after a buffer
    /// failure so the driver is never blocked on a full sink.
    /// Returns `true` when the statement paused, and `false` when it is over.
    pub(super) async fn run(&mut self, receiver: &mut mpsc::Receiver<RowSinkMessage>) -> bool {
        let mut messages = Vec::with_capacity(BATCH_LIMIT);
        loop {
            messages.clear();
            if receiver.recv_many(&mut messages, BATCH_LIMIT).await == 0 {
                return false;
            }
            let mut batch = Vec::new();
            let mut finished = false;
            let mut paused = false;
            for message in messages.drain(..) {
                match message {
                    RowSinkMessage::Columns(columns) => {
                        self.append(&mut batch).await;
                        self.start(columns).await;
                    }
                    RowSinkMessage::Origins(origins) => match &mut self.staged {
                        Some(staged) => staged.origins = origins,
                        None => self.results.set_sources(self.result, origins),
                    },
                    RowSinkMessage::Row(row) => batch.push(row),
                    // @NOTE: nothing follows it until the statement is resumed.
                    RowSinkMessage::Paused => paused = true,
                    RowSinkMessage::Outcome(_) => {
                        finished = true;
                        break;
                    }
                }
            }
            self.append(&mut batch).await;
            if paused {
                return true;
            }
            if finished {
                return false;
            }
        }
    }

    async fn start(&mut self, columns: Vec<ColumnMeta>) {
        if self.started {
            return;
        }
        self.started = true;
        self.has_columns = !columns.is_empty();
        if let Some(staged) = &mut self.staged {
            staged.columns = columns;
            self.rows = Some(ResultRows::default());
            return;
        }
        // @NOTE: the buffer exists before the event, so a FetchRows after it always finds it.
        let (tab, generation) = self.owner;
        match self.results.create(tab, generation, self.result) {
            // @NOTE: `None` means the UI already released this result; rows are then dropped.
            Ok(rows) => self.rows = rows,
            Err(error) => self.failure = Some(error),
        }
        self.results.describe(self.result, self.source(&columns));
        self.events
            .send(Event::ResultStarted {
                result: self.result,
                columns,
            })
            .await
            .ok();
    }

    fn source(&self, columns: &[ColumnMeta]) -> ResultSource {
        ResultSource {
            columns: columns.to_vec(),
            kind: self.kind.kind,
            dialect: self.kind.dialect,
            origin: Origin::Query(QueryOrigin {
                statement: self.kind.statement.clone(),
                sources: Vec::new(),
                driver: self.kind.driver.clone(),
            }),
        }
    }

    pub(super) async fn report_failure(&self) {
        let Some(error) = &self.failure else { return };
        let event = Event::Error {
            error: error_info(error),
        };
        emit(&self.events, event).await;
    }

    /// A failed statement still gets a `ResultStarted`, with empty columns (11.1).
    pub(super) async fn ensure_started(&mut self) {
        self.start(Vec::new()).await;
    }

    async fn append(&mut self, batch: &mut Vec<Vec<Value>>) {
        if batch.is_empty() {
            return;
        }
        self.ensure_started().await;
        let Some(rows) = &self.rows else {
            batch.clear();
            return;
        };
        match append_rows(rows, batch) {
            Ok(buffered) => self.buffered = buffered,
            Err(error) => {
                self.failure = Some(error);
                batch.clear();
                return;
            }
        }
        self.report_progress();
    }

    /// First rows at once, then at most every 100 ms. Dropped when the event channel is full:
    /// the next progress or `ResultFinished` carries the truth.
    fn report_progress(&mut self) {
        if self.staged.is_some() {
            return;
        }
        let now = Instant::now();
        let due = self
            .last_progress
            .is_none_or(|last| now.duration_since(last) >= PROGRESS_INTERVAL);
        if !due {
            return;
        }
        self.last_progress = Some(now);
        self.events
            .try_send(Event::ResultProgress {
                result: self.result,
                rows_buffered: self.buffered,
            })
            .ok();
    }
}
