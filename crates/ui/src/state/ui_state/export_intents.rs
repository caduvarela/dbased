use std::path::PathBuf;

use dbased_commands::{Command, CsvOptions, RequestId, ResultId};

use super::UiState;
use crate::state::export::ResultOrigin;

/// User intents about CSV export (docs/PROJECT.md 3.3).
impl UiState {
    /// What exporting `result` would run; `None` when it has nothing to export.
    pub fn export_origin(&self, result: ResultId) -> Option<&ResultOrigin> {
        self.result(result)?.exportable_origin()
    }

    pub fn start_export(
        &mut self,
        origin: ResultOrigin,
        path: PathBuf,
        options: CsvOptions,
    ) -> (RequestId, Command) {
        let request = self.ids.request();
        self.exports.start(request, path.clone());
        let command = Command::ExportCsv {
            request,
            connection: origin.connection,
            sql: origin.sql,
            path,
            options,
        };
        (request, command)
    }

    pub fn cancel_export(&mut self, request: RequestId) -> Vec<Command> {
        if !self.exports.cancelling(request) {
            return Vec::new();
        }
        vec![Command::CancelExport { request }]
    }
}
