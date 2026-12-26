//! Fake CSV export: the statement picks the outcome like an execution does, and no file is
//! ever written.

use dbased_sql::split_statements;

use super::script::{Cue, dialect_of, parse_cue, resolve_statements};
use super::{FakeCore, error_info, failed, guard, unknown_connection};
use crate::{
    ConnectionId, ConnectionState, CsvOptions, DatabaseError, ErrorInfo, ErrorKind, Event,
    ExecuteTarget, ExportStatus, RequestId,
};

// @NOTE: an invented row width, only so the byte counts the UI shows are not zero.
const FAKE_BYTES_PER_ROW: u64 = 16;

impl FakeCore {
    pub(super) fn export_csv(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        sql: &str,
        options: CsvOptions,
        confirmed: bool,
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
        if !is_valid_delimiter(options.delimiter) {
            return vec![failed(
                request,
                ErrorKind::Configuration,
                "the delimiter must be one ASCII character",
            )];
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
        requests
            .into_iter()
            .flat_map(|request| self.cancel_export(request))
            .collect()
    }
}

fn is_valid_delimiter(delimiter: char) -> bool {
    delimiter.is_ascii() && !matches!(delimiter, '"' | '\r' | '\n')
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
        },
    ]
}

fn cancelled_export(request: RequestId) -> Event {
    Event::ExportFinished {
        request,
        status: ExportStatus::Cancelled,
        rows_written: 0,
        bytes_written: 0,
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
