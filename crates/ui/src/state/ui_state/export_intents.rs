use std::path::PathBuf;

use dbased_commands::{Command, CsvOptions, ExportFormat, RequestId, ResultId, SessionState};
use dbased_sql::is_clearly_read_only;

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
            .connection_dialect(origin.connection)
            .is_some_and(|dialect| is_clearly_read_only(&origin.sql, dialect));
        // @NOTE: the write check also catches what reads as a comment, so the Core never
        // refuses an export that was not asked about.
        let unconfirmed = self.write_needs_confirmation(origin.connection, &origin.sql);
        let mut risks = Vec::new();
        let in_transaction = origin
            .tab
            .and_then(|tab| self.tabs.get(tab))
            .is_some_and(|tab| tab.session == SessionState::InTransaction);
        if in_transaction {
            risks.push(crate::i18n::text("export.open_transaction"));
        }
        if !read_only || unconfirmed {
            risks.push(crate::i18n::text("export.not_read_only"));
        }
        if replaces_file {
            risks.push(crate::i18n::text("export.replaces"));
        }
        risks
    }

    pub fn start_export(
        &mut self,
        origin: ResultOrigin,
        path: PathBuf,
        options: CsvOptions,
        confirmed: bool,
    ) -> (RequestId, Command) {
        let request = self.ids.request();
        self.exports.start(request, path.clone());
        let command = Command::Export {
            request,
            connection: origin.connection,
            tab: origin.tab,
            sql: origin.sql,
            path,
            format: ExportFormat::Csv(options),
            confirmed,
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
