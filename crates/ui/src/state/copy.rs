//! Copying a grid selection (docs/PROJECT.md 22.3, 22.4): what is asked of the Core, which
//! answer still counts and what the strip says about it.

use std::ops::Range;

use dbased_commands::{
    CellEdit, CopyFormat, CopyNote, CopyOutcome, CopySelection, RequestId, ResultId, RowChange,
};

use super::{Extent, GridSelection, RowRef, staging::StagedChanges};

#[cfg(test)]
mod tests;
mod texts;

pub use texts::{copy_line, copy_problem, selection_text};

/// The Core reads a selection; new rows exist only here, so their values go along.
pub fn copy_selection(
    selection: &GridSelection,
    extent: Extent,
    new_rows: usize,
    staging: Option<&StagedChanges>,
) -> CopySelection {
    let columns: Vec<u32> = selection
        .column_ranges(extent)
        .into_iter()
        .flatten()
        .map(|column| column as u32)
        .collect();
    let grid_rows = selection.row_ranges(extent);
    let rows: Vec<Range<u64>> = grid_rows
        .iter()
        .map(|range| {
            let start = range.start.saturating_sub(new_rows) as u64;
            let end = range.end.saturating_sub(new_rows) as u64;
            start..end
        })
        .filter(|range| !range.is_empty())
        .collect();
    let staged = staging.map_or_else(Vec::new, |staging| {
        let pinned = grid_rows
            .iter()
            .flat_map(|range| range.start.min(new_rows)..range.end.min(new_rows));
        let inserted = pinned.map(|row| RowChange::Insert {
            cells: staged_cells(staging, RowRef::New(row), &columns),
        });
        let edited = staging
            .edited_rows()
            .filter(|row| rows.iter().any(|range| range.contains(row)));
        let updated = edited.filter_map(|row| {
            let cells = staged_cells(staging, RowRef::Loaded(row), &columns);
            (!cells.is_empty()).then_some(RowChange::Update { row, cells })
        });
        inserted.chain(updated).collect()
    });
    CopySelection {
        rows,
        columns,
        staged,
    }
}

fn staged_cells(staging: &StagedChanges, row: RowRef, columns: &[u32]) -> Vec<CellEdit> {
    columns
        .iter()
        .filter_map(|column| {
            let value = staging.value(row, *column)?.clone();
            Some(CellEdit {
                column: *column,
                value,
            })
        })
        .collect()
}

/// Where the copy of one selection stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyStatus {
    /// Asked for, and too recent to be worth saying.
    Waiting,
    Copying,
    Done {
        rows: u64,
        columns: usize,
        format: CopyFormat,
        bytes: u64,
        notes: Vec<CopyNote>,
    },
    TooLarge {
        limit: u64,
    },
    Nothing {
        notes: Vec<CopyNote>,
    },
    Failed(String),
}

#[derive(Debug)]
struct Report {
    request: RequestId,
    result: ResultId,
    /// The report goes away when the grid selects something else.
    selection: GridSelection,
    format: CopyFormat,
    columns: usize,
    status: CopyStatus,
}

/// The latest copy, for every grid: a newer one cancels the one before.
#[derive(Debug)]
pub struct CopyModel {
    /// What `Ctrl+Shift+C` highlights, until the app closes.
    pub last_format: CopyFormat,
    latest: Option<Report>,
}

impl Default for CopyModel {
    fn default() -> Self {
        Self {
            last_format: CopyFormat::TextWithHeaders,
            latest: None,
        }
    }
}

impl CopyModel {
    pub fn start(
        &mut self,
        request: RequestId,
        result: ResultId,
        selection: GridSelection,
        format: CopyFormat,
        columns: usize,
    ) {
        self.latest = Some(Report {
            request,
            result,
            selection,
            format,
            columns,
            status: CopyStatus::Waiting,
        });
    }

    /// Forgets the latest copy, and returns its request if the Core still works on it.
    pub fn forget(&mut self) -> Option<RequestId> {
        let report = self.latest.take()?;
        report.pending().then_some(report.request)
    }

    pub fn status(&self, result: ResultId, selection: &GridSelection) -> Option<&CopyStatus> {
        let report = self.latest.as_ref()?;
        (report.result == result && report.selection == *selection).then_some(&report.status)
    }

    /// The latest copy: its request, the result it reads and where it stands.
    pub fn latest(&self) -> Option<(RequestId, ResultId, &CopyStatus)> {
        let report = self.latest.as_ref()?;
        Some((report.request, report.result, &report.status))
    }

    /// The result the request copies from, if it is the one still waited for.
    pub fn waited_result(&self, request: RequestId) -> Option<ResultId> {
        let report = self.latest.as_ref()?;
        (report.request == request && report.pending()).then_some(report.result)
    }

    pub fn taking_long(&mut self, request: RequestId) -> bool {
        match self.waiting_for(request) {
            Some(report) => {
                report.status = CopyStatus::Copying;
                true
            }
            None => false,
        }
    }

    /// Takes the Core's answer, and returns the text for the clipboard. A late answer, after a
    /// newer copy, changes nothing.
    pub fn answered(&mut self, request: RequestId, outcome: CopyOutcome) -> Option<String> {
        let report = self.waiting_for(request)?;
        let (status, text) = match outcome {
            CopyOutcome::Ready(copied) => {
                let status = CopyStatus::Done {
                    rows: copied.rows,
                    columns: report.columns,
                    format: report.format,
                    bytes: copied.text.len() as u64,
                    notes: copied.notes,
                };
                (status, Some(copied.text))
            }
            CopyOutcome::Nothing { notes } => (CopyStatus::Nothing { notes }, None),
            CopyOutcome::TooLarge { limit } => (CopyStatus::TooLarge { limit }, None),
            CopyOutcome::Cancelled => {
                self.latest = None;
                return None;
            }
        };
        report.status = status;
        text
    }

    pub fn failed(&mut self, request: RequestId, message: String) -> bool {
        match self.waiting_for(request) {
            Some(report) => {
                report.status = CopyStatus::Failed(message);
                true
            }
            None => false,
        }
    }

    fn waiting_for(&mut self, request: RequestId) -> Option<&mut Report> {
        self.latest
            .as_mut()
            .filter(|report| report.request == request && report.pending())
    }
}

impl Report {
    fn pending(&self) -> bool {
        matches!(self.status, CopyStatus::Waiting | CopyStatus::Copying)
    }
}
