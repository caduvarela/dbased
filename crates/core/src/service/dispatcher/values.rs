//! `FetchValue` and `SaveValue` (docs/PROJECT.md 23.8). The cell is copied under the read
//! lock and worked on in a blocking thread, so a running query keeps appending.

use dbased_commands::CoreSentence;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use dbased_commands::{Event, RequestId, ResultId, SaveSource, SaveTarget, ValuePart};

use super::{Completion, Dispatcher, TaskRole, blocking};
use crate::CoreError;
use crate::files::{Access, replace_atomically};
use crate::opened_files::OpenedFiles;
use crate::service::error_info::error_info;
use crate::service::results::{ResultRows, stored_cell, value_part};

impl Dispatcher {
    pub(super) async fn fetch_value(
        &mut self,
        request: RequestId,
        result: ResultId,
        cell: (u64, u32),
        limit: u64,
    ) {
        let rows = match self.results.rows(result) {
            Ok(rows) => rows,
            Err(error) => return self.fail(request, &error).await,
        };
        let limit = limit.min(self.limits.viewer_load_all_bytes());
        self.answer(request, move || {
            let part: ValuePart = value_part(&rows, cell, limit)?;
            Ok(Event::ValueLoaded { request, part })
        });
    }

    pub(super) async fn save_value(
        &mut self,
        request: RequestId,
        source: SaveSource,
        target: SaveTarget,
    ) {
        let source = match source {
            SaveSource::Bytes(bytes) => Source::Bytes(bytes),
            SaveSource::Cell {
                result,
                row,
                column,
            } => match self.results.rows(result) {
                Ok(rows) => Source::Cell(rows, (row, column)),
                Err(error) => return self.fail(request, &error).await,
            },
        };
        let opened = self.opened.clone();
        self.answer(request, move || {
            let bytes = source.bytes()?;
            let path = write(&opened, target, &bytes).map_err(storage)?;
            Ok(Event::ValueSaved {
                request,
                path,
                bytes: bytes.len() as u64,
            })
        });
    }

    /// Runs `work` in a blocking thread and sends the terminal event of `request`.
    pub(super) fn answer(
        &mut self,
        request: RequestId,
        work: impl FnOnce() -> Result<Event, CoreError> + Send + 'static,
    ) {
        let events = self.events.clone();
        self.spawn_task(TaskRole::Request(request), async move {
            let terminal = blocking(work)
                .await
                .unwrap_or_else(|error| Event::RequestFailed {
                    request,
                    error: error_info(&error),
                });
            events.send(terminal).await.ok();
            Completion::Done
        });
    }
}

enum Source {
    Cell(ResultRows, (u64, u32)),
    Bytes(Arc<[u8]>),
}

impl Source {
    fn bytes(self) -> Result<Arc<[u8]>, CoreError> {
        match self {
            Self::Bytes(bytes) => Ok(bytes),
            Self::Cell(rows, cell) => stored_cell(&rows, cell),
        }
    }
}

fn write(opened: &OpenedFiles, target: SaveTarget, bytes: &[u8]) -> io::Result<PathBuf> {
    match target {
        SaveTarget::File(path) => {
            replace_atomically(&path, bytes, Access::Unchanged)?;
            Ok(path)
        }
        SaveTarget::Opened { name, kind } => opened.write(&name, kind, bytes),
    }
}

fn storage(error: io::Error) -> CoreError {
    CoreError::Storage(format!(
        "{}{error}",
        CoreSentence::ValueNotWritten.english()
    ))
}
