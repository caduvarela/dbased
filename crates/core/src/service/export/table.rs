//! Export of the table of a browse, with its filter and order (docs/PROJECT.md 33.1). The
//! statement is DBased's own, so it goes through the driver with bound values, never `UserSql`.

use std::path::PathBuf;
use std::sync::Arc;

use async_channel::Sender;
use dbased_commands::{
    ColumnMeta, ColumnReadOnly, DatabaseKind, Event, ExportFormat, ExportStatus, RequestId,
    ResultId, SortKey,
};
use tokio_util::sync::CancellationToken;

use super::encode::SqlForms;
use super::streamer::{Counts, Streamer};
use super::writer::FileWriter;
use super::{Finished, SINK_CAPACITY, Target, terminal, to_file};
use crate::browse::{PageCursor, TableShape};
use crate::service::copy::{SourceTarget, TargetColumn};
use crate::{CoreError, Driver, RowSink, RowSinkMessage};

/// One accepted `ExportBrowse` request.
pub(in crate::service) struct TableExportJob {
    pub(in crate::service) request: RequestId,
    pub(in crate::service) shape: Arc<TableShape>,
    pub(in crate::service) sort: Option<SortKey>,
    pub(in crate::service) path: PathBuf,
    pub(in crate::service) format: ExportFormat,
    pub(in crate::service) kind: DatabaseKind,
    /// Cancelled by `CancelExport`, a disconnect or shutdown.
    pub(in crate::service) token: CancellationToken,
    pub(in crate::service) events: Sender<Event>,
}

/// Runs the export and returns its single terminal event, as `run_export` does.
pub(in crate::service) async fn run_table_export(
    driver: Arc<dyn Driver>,
    job: TableExportJob,
) -> Event {
    terminal(job.request, export(&driver, &job).await)
}

async fn export(driver: &Arc<dyn Driver>, job: &TableExportJob) -> Result<Finished, CoreError> {
    if job.token.is_cancelled() {
        return Ok(Finished::cancelled_before_start());
    }
    let target = Target {
        path: &job.path,
        request: job.request,
        format: &job.format,
        forms: SqlForms {
            kind: job.kind,
            dialect: driver.edit_dialect(),
        },
    };
    to_file(target, |writer| stream_to_file(driver, job, writer)).await
}

async fn stream_to_file(
    driver: &Arc<dyn Driver>,
    job: &TableExportJob,
    writer: FileWriter,
) -> Result<(ExportStatus, Counts), CoreError> {
    // @NOTE: a write failure ends the read through this child; it writes nothing, so it is
    // always safe to stop.
    let stop = job.token.child_token();
    let (sink, mut receiver) = RowSink::channel(SINK_CAPACITY);
    let mut streamer = Streamer::new(job.request, job.events.clone(), writer, Some(stop.clone()))
        .naming_the_table(source_of(&job.shape));
    let cursor = PageCursor::first(job.sort);
    let reading = async {
        let columns = column_metadata(&job.shape, job.request);
        sink.send(RowSinkMessage::Columns(columns)).await?;
        driver.stream_browse(&job.shape, &cursor, sink, &stop).await
    };
    // @NOTE: join, never select: the read runs to its end, and its end closes the sink.
    let (read, ()) = tokio::join!(reading, streamer.run(&mut receiver));
    let streamed = streamer.finish(matches!(read, Ok(true))).await;
    let status = if read? {
        ExportStatus::Completed
    } else {
        ExportStatus::Cancelled
    };
    Ok((status, streamed?))
}

/// The columns as an export of a query has them: typed by what decodes their values, which for
/// a domain is its base type.
fn column_metadata(shape: &TableShape, request: RequestId) -> Vec<ColumnMeta> {
    let result = ResultId {
        request,
        statement: 0,
    };
    shape
        .info(result)
        .columns
        .into_iter()
        .zip(&shape.columns)
        .map(|(column, known)| ColumnMeta {
            type_name: known.decode_type.clone(),
            ..column.meta
        })
        .collect()
}

fn source_of(shape: &TableShape) -> SourceTarget {
    let columns = shape
        .columns
        .iter()
        .map(|column| TargetColumn {
            name: column.name.clone(),
            generated: column.read_only == Some(ColumnReadOnly::Generated),
            identity_always: column.read_only == Some(ColumnReadOnly::IdentityAlways),
        })
        .collect();
    SourceTarget {
        table: shape.table.clone(),
        columns,
    }
}
