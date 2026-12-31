//! Copies of a grid selection in the dispatcher (docs/PROJECT.md 22.6). One runs at a time:
//! only one text can end up on the clipboard. The table of a result is asked for here too.

use dbased_commands::{CopyFormat, CopySelection, Event, RequestId, ResultId};
use tokio_util::sync::CancellationToken;

use super::{Completion, Dispatcher, TaskRole, blocking};
use crate::CoreError;
use crate::service::copy::column_origins;
use crate::service::copy::{CopyJob, Origin, ROWS_PER_READ, ResultSource, find_table, run_copy};
use crate::service::error_info::error_info;

pub(super) struct RunningCopy {
    request: RequestId,
    token: CancellationToken,
}

impl Dispatcher {
    /// The most text one copy may hold, read for every copy.
    fn copy_limit_bytes(&self) -> u64 {
        self.limits.copy_bytes()
    }

    pub(super) async fn copy_rows(
        &mut self,
        request: RequestId,
        result: ResultId,
        selection: CopySelection,
        format: CopyFormat,
    ) {
        self.stop_copy();
        let held = match self.results.copy_source(result) {
            Ok(Some(held)) => held,
            Ok(None) => return self.fail(request, &CoreError::UnknownResult).await,
            Err(error) => return self.fail(request, &error).await,
        };
        let mut job = CopyJob {
            rows: held.rows,
            source: held.source,
            selection,
            format,
            limit: self.copy_limit_bytes(),
            rows_per_read: ROWS_PER_READ,
            token: held.token.clone(),
            table: None,
        };
        self.copying = Some(RunningCopy {
            request,
            token: held.token,
        });
        let events = self.events.clone();
        self.spawn_task(TaskRole::Request(request), async move {
            if job.format == CopyFormat::SqlInsert {
                job.table = find_table(&job.source, &job.selection.columns).await;
            }
            let terminal = match blocking(move || run_copy(&job)).await {
                Ok(outcome) => Event::RowsCopied { request, outcome },
                Err(error) => Event::RequestFailed {
                    request,
                    error: error_info(&error),
                },
            };
            events.send(terminal).await.ok();
            Completion::Done
        });
    }

    pub(super) async fn load_source_table(&mut self, request: RequestId, result: ResultId) {
        let held = match self.results.copy_source(result) {
            Ok(Some(held)) => held,
            Ok(None) => return self.fail(request, &CoreError::UnknownResult).await,
            Err(error) => return self.fail(request, &error).await,
        };
        let events = self.events.clone();
        self.spawn_task(TaskRole::Request(request), async move {
            let table = source_table_text(&held.source).await;
            events
                .send(Event::SourceTableLoaded { request, table })
                .await
                .ok();
            Completion::Done
        });
    }

    pub(super) async fn load_column_origins(&mut self, request: RequestId, result: ResultId) {
        let held = match self.results.copy_source(result) {
            Ok(Some(held)) => held,
            Ok(None) => return self.fail(request, &CoreError::UnknownResult).await,
            Err(error) => return self.fail(request, &error).await,
        };
        let events = self.events.clone();
        self.spawn_task(TaskRole::Request(request), async move {
            let event = match column_origins(&held.source).await {
                Ok(origins) => Event::ColumnOriginsLoaded { request, origins },
                Err(error) => Event::RequestFailed {
                    request,
                    error: error_info(&error),
                },
            };
            events.send(event).await.ok();
            Completion::Done
        });
    }

    /// A no-op for a copy that is not the running one.
    pub(super) fn cancel_copy(&mut self, request: RequestId) {
        if self
            .copying
            .as_ref()
            .is_some_and(|copy| copy.request == request)
        {
            self.stop_copy();
        }
    }

    pub(super) fn stop_copy(&mut self) {
        if let Some(copy) = self.copying.take() {
            copy.token.cancel();
        }
    }
}

/// `schema.name`, as an `INSERT` export takes it.
async fn source_table_text(source: &ResultSource) -> Option<String> {
    let table = match &source.origin {
        Origin::Table(shape) => shape.table.clone(),
        Origin::Query(_) => {
            let all: Vec<u32> = (0..).take(source.columns.len()).collect();
            find_table(source, &all).await?.table
        }
    };
    // @NOTE: a dot inside a name would be read as the separator, so it is not offered.
    let typable = !table.schema.contains('.') && !table.name.contains('.');
    typable.then(|| format!("{}.{}", table.schema, table.name))
}
