use std::path::PathBuf;

use dbased_commands::{
    BrowseId, Command, ExportFormat, RequestId, ResultId, SessionState, SettingValue, SettingsTable,
};
use dbased_sql::is_clearly_read_only;

use super::UiState;
use crate::state::export::{ExportKind, ResultOrigin};

const FORMAT_KEY: &str = "export_format";

/// The table name the dialog asked for, to fill in an `INSERT`.
#[derive(Debug)]
pub(super) struct TableLookup {
    request: RequestId,
    /// `None` until the Core answers; then the name, if one table is certain.
    answer: Option<Option<String>>,
}

/// User intents about export (docs/PROJECT.md 3.3, Part 25).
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
        format: ExportFormat,
        confirmed: bool,
    ) -> (RequestId, Command) {
        let request = self.ids.request();
        self.exports.start(request, path.clone());
        self.exports.ran_on(request, origin.connection, origin.tab);
        let command = Command::Export {
            parameters: origin.values.to_parameters(),
            request,
            connection: origin.connection,
            tab: origin.tab,
            sql: origin.sql,
            path,
            format,
            confirmed,
        };
        (request, command)
    }

    /// Writes every row of a table tab, with its filter, to a file.
    pub fn start_table_export(
        &mut self,
        browse: BrowseId,
        path: PathBuf,
        format: ExportFormat,
    ) -> (RequestId, Command) {
        let request = self.ids.request();
        self.exports.start(request, path.clone());
        let command = Command::ExportBrowse {
            request,
            browse,
            path,
            format,
        };
        (request, command)
    }

    /// Remembers `kind` for the next dialog; `None` when it is already the one kept.
    pub fn remember_export_format(&mut self, kind: ExportKind) -> Option<Command> {
        if self.export_format == kind {
            return None;
        }
        self.export_format = kind;
        let request = self.ids.request();
        self.setting_saves.insert(request);
        Some(Command::SaveSetting {
            request,
            table: SettingsTable::General,
            key: FORMAT_KEY.to_string(),
            value: SettingValue::Text(kind.name().to_string()),
        })
    }

    pub fn ask_source_table(&mut self, result: ResultId) -> (RequestId, Command) {
        let request = self.ids.request();
        self.table_lookup = Some(TableLookup {
            request,
            answer: None,
        });
        (request, Command::LoadSourceTable { request, result })
    }

    /// The answer to `request`, once there is one.
    pub fn source_table(&self, request: RequestId) -> Option<Option<&str>> {
        let lookup = self.table_lookup.as_ref()?;
        if lookup.request != request {
            return None;
        }
        lookup.answer.as_ref().map(Option::as_deref)
    }

    pub(super) fn source_table_loaded(&mut self, request: RequestId, table: Option<String>) {
        let asked = self.table_lookup.as_mut();
        if let Some(lookup) = asked.filter(|lookup| lookup.request == request) {
            lookup.answer = Some(table);
        }
    }

    /// True when `request` was the lookup, which then ends without a name.
    pub fn end_table_lookup(&mut self, request: RequestId) -> bool {
        let pending = self
            .table_lookup
            .as_ref()
            .is_some_and(|lookup| lookup.request == request && lookup.answer.is_none());
        if pending {
            self.source_table_loaded(request, None);
        }
        pending
    }

    pub fn cancel_export(&mut self, request: RequestId) -> Vec<Command> {
        if !self.exports.cancelling(request) {
            return Vec::new();
        }
        vec![Command::CancelExport { request }]
    }
}
