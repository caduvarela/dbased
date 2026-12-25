use std::path::PathBuf;

use dbased_commands::{Command, CsvOptions, DatabaseKind, RequestId, ResultId};
use dbased_sql::{Dialect, is_clearly_read_only};

use super::UiState;
use crate::state::export::ResultOrigin;

/// User intents about CSV export (docs/PROJECT.md 3.3).
impl UiState {
    /// What exporting `result` would run; `None` when it has nothing to export.
    pub fn export_origin(&self, result: ResultId) -> Option<&ResultOrigin> {
        self.result(result)?.exportable_origin()
    }

    /// What the user has to accept before an export starts; empty when there is nothing to.
    pub fn export_risks(&self, origin: &ResultOrigin, replaces_file: bool) -> Vec<&'static str> {
        let read_only = self
            .connections
            .get(origin.connection)
            .is_some_and(|connection| {
                is_clearly_read_only(&origin.sql, dialect_of(connection.settings.kind()))
            });
        let mut risks = Vec::new();
        if !read_only {
            risks
                .push("This statement is not clearly read-only. Running it again may change data.");
        }
        if replaces_file {
            risks.push("The file already exists and will be replaced.");
        }
        risks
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

fn dialect_of(kind: DatabaseKind) -> Dialect {
    match kind {
        DatabaseKind::Postgres => Dialect::Postgres,
        DatabaseKind::MySql => Dialect::MySql,
        DatabaseKind::Sqlite => Dialect::Sqlite,
    }
}
