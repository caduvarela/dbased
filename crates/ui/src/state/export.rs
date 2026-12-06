//! CSV export view models (docs/PROJECT.md 3.3): the dialog's choices and the exports in
//! progress or just ended.

use std::path::PathBuf;

use dbased_commands::{ConnectionId, CsvOptions, ExportStatus, RequestId};

use super::{
    format::{format_bytes, format_count},
    read_only::is_clearly_read_only,
};

/// The statement behind a result and where it ran: what an export runs again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultOrigin {
    pub connection: ConnectionId,
    pub sql: String,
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
            Delimiter::Comma => "Comma",
            Delimiter::Semicolon => "Semicolon",
            Delimiter::Tab => "Tab",
            Delimiter::Pipe => "Pipe",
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
    pub delimiter: Delimiter,
    pub header: bool,
    pub bom: bool,
}

impl ExportForm {
    pub fn new(path: String) -> Self {
        let defaults = CsvOptions::default();
        Self {
            path,
            delimiter: Delimiter::default(),
            header: defaults.header,
            bom: defaults.bom,
        }
    }

    pub fn options(&self) -> CsvOptions {
        CsvOptions {
            delimiter: self.delimiter.character(),
            header: self.header,
            bom: self.bom,
        }
    }

    /// The destination, or why it cannot be used.
    pub fn target(&self) -> Result<PathBuf, &'static str> {
        let text = self.path.trim();
        if text.is_empty() {
            return Err("Choose where to save the file.");
        }
        let path = PathBuf::from(text);
        // @NOTE: a relative path would depend on where the application was started.
        if !path.is_absolute() {
            return Err("Enter an absolute path.");
        }
        if path.file_name().is_none() || text.ends_with(std::path::MAIN_SEPARATOR) {
            return Err("The path must name a file.");
        }
        Ok(path)
    }
}

/// What the user has to accept before an export starts; empty when there is nothing to.
pub fn export_risks(sql: &str, replaces_file: bool) -> Vec<&'static str> {
    let mut risks = Vec::new();
    if !is_clearly_read_only(sql) {
        risks.push("This statement is not clearly read-only. Running it again may change data.");
    }
    if replaces_file {
        risks.push("The file already exists and will be replaced.");
    }
    risks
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
}

impl ExportJob {
    pub fn is_active(&self) -> bool {
        matches!(self.phase, ExportPhase::Running | ExportPhase::Cancelling)
    }

    pub fn message(&self) -> String {
        let path = self.path.display();
        let rows = format_count(self.rows_written);
        let bytes = format_bytes(self.bytes_written);
        match &self.phase {
            ExportPhase::Running => format!("Exporting to {path}: {rows} rows, {bytes}"),
            ExportPhase::Cancelling => format!("Cancelling the export to {path}..."),
            ExportPhase::Completed => format!("Exported {rows} rows ({bytes}) to {path}"),
            ExportPhase::Cancelled => {
                format!("Export to {path} cancelled; the partial file was removed")
            }
            ExportPhase::Failed(reason) => format!("Export to {path} failed: {reason}"),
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
        });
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
    ) {
        let Some(job) = self.active_mut(request) else {
            return;
        };
        job.rows_written = rows_written;
        job.bytes_written = bytes_written;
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
