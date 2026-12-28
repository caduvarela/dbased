//! The blocking task that encodes rows and appends them to the file, so disk latency and
//! compression never stall the runtime.

use dbased_commands::CoreSentence;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dbased_commands::{ColumnMeta, ExportFormat, ExportNote, Value};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::encode::{FileEncoder, SqlForms, encoder_for};
use crate::CoreError;
use crate::service::copy::SourceTarget;

/// Batches in flight between the reader and the writer; this bounds memory.
const BATCHES_IN_FLIGHT: usize = 4;

pub(super) enum ToWriter {
    Begin(Vec<ColumnMeta>, Option<SourceTarget>),
    Rows(Vec<Vec<Value>>),
    /// The statement completed. Without it the file is left unfinished, to be removed.
    Finish,
}

pub(super) struct FileWriter {
    batches: Option<mpsc::Sender<ToWriter>>,
    task: JoinHandle<Result<Vec<ExportNote>, CoreError>>,
    bytes: Arc<AtomicU64>,
}

impl FileWriter {
    /// Fails when the format cannot be written at all.
    pub fn start(
        file: std::fs::File,
        format: &ExportFormat,
        forms: SqlForms,
    ) -> Result<Self, CoreError> {
        let bytes = Arc::new(AtomicU64::new(0));
        // @NOTE: a second handle, because the encoder owns the one it writes to.
        let synced = file.try_clone().map_err(|error| {
            CoreError::Storage(format!(
                "{}{error}",
                CoreSentence::CreateExportFile.english()
            ))
        })?;
        let output = Box::new(Counted {
            file,
            bytes: bytes.clone(),
        });
        let encoder = encoder_for(format, forms, output)?;
        Ok(Self::run(encoder, synced, bytes))
    }

    pub(super) fn run(
        mut encoder: Box<dyn FileEncoder>,
        synced: std::fs::File,
        bytes: Arc<AtomicU64>,
    ) -> Self {
        let (batches, mut incoming) = mpsc::channel(BATCHES_IN_FLIGHT);
        let task = tokio::task::spawn_blocking(move || {
            while let Some(message) = incoming.blocking_recv() {
                match message {
                    ToWriter::Begin(columns, found) => encoder.begin(&columns, found.as_ref())?,
                    ToWriter::Rows(rows) => {
                        rows.into_iter().try_for_each(|row| encoder.row(row))?;
                    }
                    ToWriter::Finish => {
                        let notes = encoder.finish()?;
                        synced.sync_all().map_err(|error| {
                            CoreError::Storage(format!(
                                "{}{error}",
                                CoreSentence::WriteExportFile.english()
                            ))
                        })?;
                        return Ok(notes);
                    }
                }
            }
            Ok(Vec::new())
        });
        Self {
            batches: Some(batches),
            task,
            bytes,
        }
    }

    /// `false` once the writer task has stopped, which only happens after it failed.
    pub async fn send(&self, message: ToWriter) -> bool {
        match &self.batches {
            Some(batches) => batches.send(message).await.is_ok(),
            None => false,
        }
    }

    /// Bytes of the file so far.
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    /// Waits for the task; returns its notes and the bytes written.
    pub async fn finish(mut self) -> Result<(Vec<ExportNote>, u64), CoreError> {
        self.batches.take();
        let notes = match self.task.await {
            Ok(result) => result?,
            Err(error) => {
                return Err(CoreError::Internal(format!(
                    "the export writer failed: {error}"
                )));
            }
        };
        Ok((notes, self.bytes.load(Ordering::Relaxed)))
    }

    pub async fn abandon(self) {
        self.finish().await.ok();
    }
}

struct Counted {
    file: std::fs::File,
    bytes: Arc<AtomicU64>,
}

impl Write for Counted {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let written = self.file.write(buffer)?;
        self.bytes.fetch_add(written as u64, Ordering::Relaxed);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}
