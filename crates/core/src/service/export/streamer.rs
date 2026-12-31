//! Reads the rows of the export's statement, hands them to the writer in batches and reports
//! progress.

use std::sync::{Arc, Weak};

use async_channel::Sender;
use dbased_commands::{ColumnMeta, Event, ExportFormat, ExportNote, RequestId, Value};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::PROGRESS_INTERVAL;
use super::encode::SqlForms;
use super::writer::{FileWriter, ToWriter};
use crate::service::copy::{Origin, QueryOrigin, ResultSource, SourceTarget, find_table};
use crate::{ColumnSource, CoreError, Driver, RowSinkMessage};

/// What a batch is sent at, whichever comes first.
const BATCH_BYTES: usize = 64 * 1024;
const BATCH_ROWS: usize = 1_024;

pub(super) struct Counts {
    pub rows: u64,
    pub bytes: u64,
    pub has_columns: bool,
    pub notes: Vec<ExportNote>,
}

/// What an `INSERT` needs to find the table its columns come from.
pub(super) struct TableLookup {
    pub statement: Arc<str>,
    pub forms: SqlForms,
    pub driver: Weak<dyn Driver>,
}

pub(super) struct Streamer {
    request: RequestId,
    events: Sender<Event>,
    writer: FileWriter,
    /// Cancels the statement when the file cannot be written; absent when it may write data.
    on_write_failure: Option<CancellationToken>,
    /// Only for an `INSERT`.
    lookup: Option<TableLookup>,
    /// The table of an export of one table, which needs no lookup.
    table: Option<SourceTarget>,
    /// Held until the first row, because the sources arrive after them.
    columns: Option<Vec<ColumnMeta>>,
    sources: Vec<Option<ColumnSource>>,
    batch: Vec<Vec<Value>>,
    batch_bytes: usize,
    rows: u64,
    has_columns: bool,
    write_failed: bool,
    last_progress: Option<Instant>,
}

impl Streamer {
    pub fn new(
        request: RequestId,
        events: Sender<Event>,
        writer: FileWriter,
        on_write_failure: Option<CancellationToken>,
    ) -> Self {
        Self {
            request,
            events,
            writer,
            on_write_failure,
            lookup: None,
            table: None,
            columns: None,
            sources: Vec::new(),
            batch: Vec::new(),
            batch_bytes: 0,
            rows: 0,
            has_columns: false,
            write_failed: false,
            last_progress: None,
        }
    }

    pub fn looking_up_the_table(mut self, format: &ExportFormat, lookup: TableLookup) -> Self {
        if matches!(format, ExportFormat::SqlInsert { .. }) {
            self.lookup = Some(lookup);
        }
        self
    }

    pub fn naming_the_table(mut self, table: SourceTarget) -> Self {
        self.table = Some(table);
        self
    }

    /// Reads until the outcome. After a write failure it keeps reading and discarding, so the
    /// driver is never blocked on a full sink while the statement drains.
    pub async fn run(&mut self, receiver: &mut mpsc::Receiver<RowSinkMessage>) {
        while let Some(message) = receiver.recv().await {
            match message {
                RowSinkMessage::Columns(columns) => self.hold(columns),
                RowSinkMessage::Origins(sources) => self.sources = sources,
                RowSinkMessage::Row(row) => self.append(row).await,
                RowSinkMessage::Outcome(_) => return,
                // @NOTE: an export asks for no portion.
                RowSinkMessage::Paused => {}
            }
        }
    }

    fn hold(&mut self, columns: Vec<ColumnMeta>) {
        if columns.is_empty() || self.has_columns {
            return;
        }
        self.has_columns = true;
        self.columns = Some(columns);
    }

    async fn begin(&mut self) {
        let Some(columns) = self.columns.take() else {
            return;
        };
        let found = match self.table.take() {
            Some(table) => Some(table),
            None => self.find_table(&columns).await,
        };
        self.send(ToWriter::Begin(columns, found)).await;
    }

    async fn find_table(&mut self, columns: &[ColumnMeta]) -> Option<SourceTarget> {
        let lookup = self.lookup.take()?;
        let source = ResultSource {
            columns: columns.to_vec(),
            kind: lookup.forms.kind,
            dialect: lookup.forms.dialect,
            origin: Origin::Query(QueryOrigin {
                statement: lookup.statement,
                sources: std::mem::take(&mut self.sources),
                driver: Some(lookup.driver),
            }),
        };
        let all: Vec<u32> = (0..).take(columns.len()).collect();
        find_table(&source, &all).await
    }

    async fn append(&mut self, row: Vec<Value>) {
        if self.write_failed {
            return;
        }
        self.begin().await;
        self.batch_bytes = self.batch_bytes.saturating_add(size_of_row(&row));
        self.batch.push(row);
        self.rows += 1;
        if self.batch_bytes >= BATCH_BYTES || self.batch.len() >= BATCH_ROWS {
            self.flush().await;
        }
        self.report_progress();
    }

    async fn flush(&mut self) {
        if self.batch.is_empty() {
            return;
        }
        let batch = std::mem::take(&mut self.batch);
        self.batch_bytes = 0;
        self.send(ToWriter::Rows(batch)).await;
    }

    async fn send(&mut self, message: ToWriter) {
        if self.write_failed || self.writer.send(message).await {
            return;
        }
        // @NOTE: the writer stopped on an error, which surfaces in `finish`.
        self.write_failed = true;
        if let Some(stop) = &self.on_write_failure {
            stop.cancel();
        }
    }

    /// First rows at once, then at most every 100 ms; dropped when the event channel is full.
    fn report_progress(&mut self) {
        let now = Instant::now();
        let due = self
            .last_progress
            .is_none_or(|last| now.duration_since(last) >= PROGRESS_INTERVAL);
        if !due {
            return;
        }
        self.last_progress = Some(now);
        self.events
            .try_send(Event::ExportProgress {
                request: self.request,
                rows_written: self.rows,
                bytes_written: self.writer.bytes(),
            })
            .ok();
    }

    /// Sends the tail, completes the file if the statement did, and waits for the writer.
    pub async fn finish(mut self, completed: bool) -> Result<Counts, CoreError> {
        if completed {
            self.begin().await;
            self.flush().await;
            self.send(ToWriter::Finish).await;
        }
        let (notes, bytes) = self.writer.finish().await?;
        Ok(Counts {
            rows: self.rows,
            bytes,
            has_columns: self.has_columns,
            notes,
        })
    }
}

/// About what a row takes in memory.
pub(super) fn size_of_row(row: &[Value]) -> usize {
    row.iter()
        .map(|value| {
            let held = match value {
                Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => 0,
                Value::Bytes(bytes) => bytes.len(),
                Value::Decimal(text)
                | Value::Text(text)
                | Value::Timestamp(text)
                | Value::Date(text)
                | Value::Time(text)
                | Value::Uuid(text)
                | Value::Json(text)
                | Value::Unknown(text) => text.len(),
            };
            std::mem::size_of::<Value>() + held
        })
        .sum()
}
