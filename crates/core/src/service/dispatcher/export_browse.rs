//! `ExportBrowse` (docs/PROJECT.md 33.1). Like any export it outlives the tab's requests and is
//! stopped by `CancelExport`, a disconnect or shutdown.

use std::path::PathBuf;

use dbased_commands::{BrowseId, ExportFormat, RequestId};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::{Completion, Dispatcher, ExportEntry, TaskRole};
use crate::CoreError;
use crate::service::export::{TableExportJob, run_table_export};

impl Dispatcher {
    pub(super) async fn export_browse(
        &mut self,
        request: RequestId,
        browse: BrowseId,
        path: PathBuf,
        format: ExportFormat,
    ) {
        if let Err(error) = self.start_browse_export(request, browse, path, format) {
            self.fail(request, &error).await;
        }
    }

    fn start_browse_export(
        &mut self,
        request: RequestId,
        browse: BrowseId,
        path: PathBuf,
        format: ExportFormat,
    ) -> Result<(), CoreError> {
        if self.exports.contains_key(&request) {
            return Err(CoreError::Internal(
                "the export request id is already running".into(),
            ));
        }
        let (connection, shape, sort) = self.browse_to_export(browse)?;
        let entry = self
            .connections
            .get(&connection)
            .ok_or(CoreError::UnknownConnection)?;
        let kind = entry.settings.kind();
        let driver = entry.open_driver()?;
        let token = CancellationToken::new();
        let (done, finished) = oneshot::channel();
        self.exports.insert(
            request,
            ExportEntry {
                connection,
                token: token.clone(),
                finished,
            },
        );
        let job = TableExportJob {
            request,
            shape,
            sort,
            path,
            format,
            kind,
            token,
            events: self.events.clone(),
        };
        let events = self.events.clone();
        self.spawn_task(TaskRole::Export(request), async move {
            let terminal = run_table_export(driver, job).await;
            events.send(terminal).await.ok();
            done.send(()).ok();
            Completion::ExportEnded { request }
        });
        Ok(())
    }
}
