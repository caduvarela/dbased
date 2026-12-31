//! Export view models (docs/PROJECT.md 3.3, Part 25): the dialog's choices and the exports in
//! progress or just ended.

use std::path::PathBuf;

use dbased_commands::{
    ConnectionId, CsvOptions, ExportFormat, ExportNote, ExportStatus, RequestId, TabId,
    table_name_parts,
};

use super::format::format_bytes;
use super::parameters::RunValues;

mod kind;

pub use kind::{ExportKind, with_extension};

/// The statement behind a result and where it ran: what an export runs again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultOrigin {
    pub connection: ConnectionId,
    /// Whose schema and settings the statement runs with again.
    pub tab: Option<TabId>,
    pub sql: String,
    /// The values the statement ran with.
    pub values: RunValues,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Delimiter {
    #[default]
    Comma,
    Semicolon,
    Tab,
    Pipe,
}

impl Delimiter {
    pub const ALL: [Delimiter; 4] = [
        Delimiter::Comma,
        Delimiter::Semicolon,
        Delimiter::Tab,
        Delimiter::Pipe,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Delimiter::Comma => crate::i18n::text("export.comma"),
            Delimiter::Semicolon => crate::i18n::text("export.semicolon"),
            Delimiter::Tab => crate::i18n::text("export.tab"),
            Delimiter::Pipe => crate::i18n::text("export.pipe"),
        }
    }

    pub fn character(self) -> char {
        match self {
            Delimiter::Comma => ',',
            Delimiter::Semicolon => ';',
            Delimiter::Tab => '\t',
            Delimiter::Pipe => '|',
        }
    }
}

/// What the export dialog holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportForm {
    pub path: String,
    pub kind: ExportKind,
    pub delimiter: Delimiter,
    pub header: bool,
    pub bom: bool,
    /// The table an `INSERT` writes into, as typed.
    pub table: String,
}

impl ExportForm {
    pub fn new(path: String) -> Self {
        let defaults = CsvOptions::default();
        Self {
            path,
            kind: ExportKind::default(),
            delimiter: Delimiter::default(),
            header: defaults.header,
            bom: defaults.bom,
            table: String::new(),
        }
    }

    /// What the Core is asked to write; `columns` is the result's count, for Excel's limit.
    pub fn format(&self, columns: Option<u32>) -> ExportFormat {
        match self.kind {
            ExportKind::Csv => ExportFormat::Csv(CsvOptions {
                delimiter: self.delimiter.character(),
                header: self.header,
                bom: self.bom,
            }),
            ExportKind::Excel => ExportFormat::Excel {
                header: self.header,
                columns,
            },
            ExportKind::Json => ExportFormat::Json,
            ExportKind::JsonLines => ExportFormat::JsonLines,
            ExportKind::SqlInsert => ExportFormat::SqlInsert {
                table: self.table.trim().to_string(),
            },
        }
    }

    /// Why the table name cannot be used, when the format needs one.
    pub fn table_problem(&self) -> Option<&'static str> {
        if self.kind != ExportKind::SqlInsert || table_name_parts(&self.table).is_some() {
            return None;
        }
        Some(if self.table.trim().is_empty() {
            crate::i18n::text("export.table_missing")
        } else {
            crate::i18n::text("export.table_incomplete")
        })
    }

    /// The destination, or why it cannot be used.
    pub fn target(&self) -> Result<PathBuf, &'static str> {
        let text = self.path.trim();
        if text.is_empty() {
            return Err(crate::i18n::text("export.choose"));
        }
        let path = PathBuf::from(text);
        // @NOTE: a relative path would depend on where the application was started.
        if !path.is_absolute() {
            return Err(crate::i18n::text("export.absolute"));
        }
        if path.file_name().is_none() || text.ends_with(std::path::is_separator) {
            return Err(crate::i18n::text("export.names_file"));
        }
        Ok(path)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportPhase {
    Running,
    /// `CancelExport` sent; the export still ends with its own terminal event.
    Cancelling,
    Completed,
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportJob {
    pub request: RequestId,
    pub path: PathBuf,
    pub rows_written: u64,
    pub bytes_written: u64,
    pub phase: ExportPhase,
    /// What the file could not say by itself.
    pub notes: Vec<ExportNote>,
    /// Where the statement ran.
    pub source: Option<(ConnectionId, Option<TabId>)>,
}

impl ExportJob {
    pub fn is_active(&self) -> bool {
        matches!(self.phase, ExportPhase::Running | ExportPhase::Cancelling)
    }

    pub fn note_lines(&self) -> Vec<String> {
        self.notes.iter().map(|note| note_line(*note)).collect()
    }

    pub fn message(&self) -> String {
        let path = self.path.display();
        let bytes = format_bytes(self.bytes_written);
        match &self.phase {
            ExportPhase::Running => tr_count!(
                "export.running",
                self.rows_written,
                path = path,
                bytes = bytes
            ),
            ExportPhase::Cancelling => tr!("export.cancelling", path = path),
            ExportPhase::Completed => tr_count!(
                "export.completed",
                self.rows_written,
                path = path,
                bytes = bytes
            ),
            ExportPhase::Cancelled => {
                tr!("export.cancelled", path = path)
            }
            ExportPhase::Failed(reason) => tr!("export.failed", path = path, reason = reason),
        }
    }
}

fn note_line(note: ExportNote) -> String {
    match note {
        ExportNote::ValuesCut(count) => tr_count!("export.values_cut", count),
        ExportNote::GeneratedLeftOut(count) => {
            tr_count!("export.generated_left_out", u64::from(count))
        }
    }
}

/// Exports in the order they started. An ended one stays until dismissed.
#[derive(Debug, Default)]
pub struct ExportsModel {
    jobs: Vec<ExportJob>,
}

impl ExportsModel {
    pub fn jobs(&self) -> &[ExportJob] {
        &self.jobs
    }

    pub fn start(&mut self, request: RequestId, path: PathBuf) {
        self.jobs.push(ExportJob {
            request,
            path,
            rows_written: 0,
            bytes_written: 0,
            phase: ExportPhase::Running,
            notes: Vec::new(),
            source: None,
        });
    }

    pub fn ran_on(&mut self, request: RequestId, connection: ConnectionId, tab: Option<TabId>) {
        if let Some(job) = self.active_mut(request) {
            job.source = Some((connection, tab));
        }
    }

    pub fn progress(&mut self, request: RequestId, rows_written: u64, bytes_written: u64) {
        if let Some(job) = self.active_mut(request) {
            job.rows_written = rows_written;
            job.bytes_written = bytes_written;
        }
    }

    pub fn finished(
        &mut self,
        request: RequestId,
        status: ExportStatus,
        rows_written: u64,
        bytes_written: u64,
        notes: Vec<ExportNote>,
    ) {
        let Some(job) = self.active_mut(request) else {
            return;
        };
        job.rows_written = rows_written;
        job.bytes_written = bytes_written;
        job.notes = notes;
        job.phase = match status {
            ExportStatus::Completed => ExportPhase::Completed,
            ExportStatus::Cancelled => ExportPhase::Cancelled,
        };
    }

    /// False when `request` is not an export in progress.
    pub fn failed(&mut self, request: RequestId, reason: &str) -> bool {
        let Some(job) = self.active_mut(request) else {
            return false;
        };
        job.phase = ExportPhase::Failed(reason.to_string());
        true
    }

    pub fn fail_active(&mut self, reason: &str) {
        for job in self.jobs.iter_mut().filter(|job| job.is_active()) {
            job.phase = ExportPhase::Failed(reason.to_string());
        }
    }

    /// True when the export was running, so a `CancelExport` is due.
    pub fn cancelling(&mut self, request: RequestId) -> bool {
        let Some(job) = self.active_mut(request) else {
            return false;
        };
        if job.phase != ExportPhase::Running {
            return false;
        }
        job.phase = ExportPhase::Cancelling;
        true
    }

    /// Forgets an ended export; one in progress stays, so it can still be cancelled.
    pub fn dismiss(&mut self, request: RequestId) {
        self.jobs
            .retain(|job| job.request != request || job.is_active());
    }

    fn active_mut(&mut self, request: RequestId) -> Option<&mut ExportJob> {
        self.jobs
            .iter_mut()
            .find(|job| job.request == request && job.is_active())
    }
}

#[cfg(test)]
mod tests;
