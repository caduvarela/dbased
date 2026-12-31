//! Fake export: the statement picks the outcome like an execution does, and no file is ever
//! written.

use dbased_sql::split_statements;

use super::script::{Cue, dialect_of, parse_cue, resolve_statements};
use super::{FakeCore, error_info, failed, guard, parameters, unknown_connection};
use crate::{
    ConnectionId, ConnectionState, DatabaseError, EXCEL_MAX_COLUMNS, ErrorInfo, ErrorKind, Event,
    ExecuteTarget, ExportFormat, ExportStatus, Parameters, RequestId, ResultId, table_name_parts,
};

// @NOTE: an invented row width, only so the byte counts the UI shows are not zero.
const FAKE_BYTES_PER_ROW: u64 = 16;

impl FakeCore {
    /// What `LoadSourceTable` answers for every result.
    pub fn set_source_table(&mut self, table: Option<String>) {
        self.source_table = table;
    }

    pub(super) fn load_source_table(&self, request: RequestId, result: ResultId) -> Vec<Event> {
        if !self.results.contains_key(&result) {
            return vec![failed(request, ErrorKind::UnknownResult, "unknown result")];
        }
        let table = self.source_table.clone();
        vec![Event::SourceTableLoaded { request, table }]
    }

    pub(super) fn export(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        sql: &str,
        format: &ExportFormat,
        (confirmed, parameters): (bool, &Parameters),
    ) -> Vec<Event> {
        let Some(known) = self.connections.iter().find(|known| known.id == connection) else {
            return vec![unknown_connection(request)];
        };
        let dialect = dialect_of(known.settings.kind());
        let statements = split_statements(sql, dialect);
        let texts = statements.iter().map(|statement| statement.text(sql));
        if let Some(refusal) = guard::refusal(&known.settings, confirmed, texts) {
            return vec![refusal.into_event(request)];
        }
        let texts = statements.iter().map(|statement| statement.text(sql));
        if let Some(event) = parameters::refusal(request, parameters, dialect, texts) {
            return vec![event];
        }
        if known.state != ConnectionState::Connected {
            return vec![failed(
                request,
                ErrorKind::Connection,
                "the connection is not open",
            )];
        }
        let statements = resolve_statements(sql, ExecuteTarget::All, known.settings.kind());
        let [statement] = statements.as_slice() else {
            let failure = if statements.is_empty() {
                failed(request, ErrorKind::EmptyScript, "nothing to execute")
            } else {
                failed(
                    request,
                    ErrorKind::Unsupported,
                    "an export runs exactly one statement",
                )
            };
            return vec![failure];
        };
        if let Some((kind, problem)) = format_problem(format) {
            return vec![failed(request, kind, problem)];
        }
        match parse_cue(&statement.text) {
            // @NOTE: exports are uncapped, so the result cap of an execution does not apply.
            Cue::Select { rows } => completed_export(request, rows),
            Cue::Fail { position } => vec![syntax_error(request, position)],
            Cue::Sleep => {
                self.exports.insert(request, connection);
                Vec::new()
            }
            Cue::Other => vec![failed(
                request,
                ErrorKind::Unsupported,
                "the statement returns no rows",
            )],
        }
    }

    /// The export of a table: the rows of its browse, or none for the one that never ends.
    pub(super) fn export_rows(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        rows: Option<u64>,
        format: &ExportFormat,
    ) -> Vec<Event> {
        if let Some((kind, problem)) = format_problem(format) {
            return vec![failed(request, kind, problem)];
        }
        match rows {
            Some(rows) => completed_export(request, rows),
            None => {
                self.exports.insert(request, connection);
                Vec::new()
            }
        }
    }

    pub(super) fn cancel_export(&mut self, request: RequestId) -> Vec<Event> {
        match self.exports.remove(&request) {
            Some(_) => vec![cancelled_export(request)],
            None => Vec::new(),
        }
    }

    pub(super) fn cancel_exports_of(&mut self, connection: ConnectionId) -> Vec<Event> {
        let mut requests: Vec<RequestId> = self
            .exports
            .iter()
            .filter(|(_, owner)| **owner == connection)
            .map(|(request, _)| *request)
            .collect();
        requests.sort_by_key(|request| request.0);
        let exports: Vec<Event> = requests
            .into_iter()
            .flat_map(|request| self.cancel_export(request))
            .collect();
        let counts = self.cancel_counts_of(connection);
        exports.into_iter().chain(counts).collect()
    }
}

fn format_problem(format: &ExportFormat) -> Option<(ErrorKind, &'static str)> {
    let configuration = |problem| Some((ErrorKind::Configuration, problem));
    match format {
        ExportFormat::Csv(options)
            if !options.delimiter.is_ascii() || matches!(options.delimiter, '"' | '\r' | '\n') =>
        {
            configuration("the delimiter must be one ASCII character")
        }
        ExportFormat::Excel {
            columns: Some(columns),
            ..
        } if *columns > EXCEL_MAX_COLUMNS => {
            Some((ErrorKind::Unsupported, "Excel holds at most 16,384 columns"))
        }
        ExportFormat::SqlInsert { table } if table_name_parts(table).is_none() => {
            configuration("the table name is empty")
        }
        _ => None,
    }
}

fn completed_export(request: RequestId, rows: u64) -> Vec<Event> {
    let bytes = rows.saturating_mul(FAKE_BYTES_PER_ROW);
    vec![
        Event::ExportProgress {
            request,
            rows_written: rows,
            bytes_written: bytes,
        },
        Event::ExportFinished {
            request,
            status: ExportStatus::Completed,
            rows_written: rows,
            bytes_written: bytes,
            notes: Vec::new(),
        },
    ]
}

fn cancelled_export(request: RequestId) -> Event {
    Event::ExportFinished {
        request,
        status: ExportStatus::Cancelled,
        rows_written: 0,
        bytes_written: 0,
        notes: Vec::new(),
    }
}

fn syntax_error(request: RequestId, position: u32) -> Event {
    let database = DatabaseError {
        sqlstate: "42601".to_string(),
        message: "syntax error".to_string(),
        detail: None,
        hint: None,
        position: Some(position),
    };
    Event::RequestFailed {
        request,
        error: ErrorInfo {
            database: Some(database),
            ..error_info(ErrorKind::Database, "syntax error")
        },
    }
}
