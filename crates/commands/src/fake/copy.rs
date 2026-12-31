//! Fake copy of a grid selection (docs/PROJECT.md 22.7). The text names its format and size
//! and holds at most `LINES` rows: the real formats are the Core's. Over `TOO_LARGE_OVER` rows
//! is too large, and exactly `HELD_ROWS` stays running until it is cancelled.

use std::ops::Range;

use super::rows::select_row;
use super::{FakeCore, failed};
use crate::{
    CopiedText, CopyFormat, CopyNote, CopyOutcome, CopySelection, EditValue, ErrorKind, Event,
    RequestId, ResultId, RowChange, Value,
};

const LINES: usize = 100;
const TOO_LARGE_OVER: u64 = 100_000;
const HELD_ROWS: u64 = 77_777;

#[derive(Debug, Clone, Copy)]
pub(super) struct PendingCopy {
    request: RequestId,
    result: ResultId,
}

#[cfg(test)]
impl PendingCopy {
    pub(super) fn new(request: RequestId, result: ResultId) -> Self {
        Self { request, result }
    }
}

struct Source {
    rows: u64,
    columns: usize,
    is_browse: bool,
}

impl FakeCore {
    /// The limit a refusal names; the fake refuses by row count whatever it is.
    pub fn set_copy_limit(&mut self, bytes: u64) {
        self.copy_limit_bytes = bytes;
    }

    pub(super) fn copy_rows(
        &mut self,
        request: RequestId,
        result: ResultId,
        selection: &CopySelection,
        format: CopyFormat,
    ) -> Vec<Event> {
        let mut events = self.end_copy();
        let Some(source) = self.copy_source(result) else {
            let message = "unknown result";
            events.push(failed(request, ErrorKind::UnknownResult, message));
            return events;
        };
        if let Err(problem) = check_selection(&source, selection, format) {
            let message = format!("invalid selection: {problem}");
            events.push(failed(request, ErrorKind::InvalidSelection, &message));
            return events;
        }
        let total = selected_rows(selection);
        if total == HELD_ROWS {
            self.pending_copy = Some(PendingCopy { request, result });
            return events;
        }
        let outcome = if total > TOO_LARGE_OVER {
            CopyOutcome::TooLarge {
                limit: self.copy_limit_bytes,
            }
        } else if total == 0 {
            CopyOutcome::Nothing { notes: Vec::new() }
        } else {
            let notes = match format {
                CopyFormat::SqlInsert if !source.is_browse => vec![CopyNote::NoSingleTable],
                _ => Vec::new(),
            };
            CopyOutcome::Ready(CopiedText {
                text: self.copy_text(result, &source, selection, format),
                rows: total,
                notes,
            })
        };
        events.push(Event::RowsCopied { request, outcome });
        events
    }

    pub(super) fn cancel_copy(&mut self, request: RequestId) -> Vec<Event> {
        match self.pending_copy {
            Some(pending) if pending.request == request => self.end_copy(),
            _ => Vec::new(),
        }
    }

    pub(super) fn cancel_copy_of(&mut self, result: ResultId) -> Vec<Event> {
        match self.pending_copy {
            Some(pending) if pending.result == result => self.end_copy(),
            _ => Vec::new(),
        }
    }

    /// Closing a result, however it happens, cancels the copy reading it.
    pub(super) fn cancel_orphaned_copy(&mut self) -> Vec<Event> {
        match self.pending_copy {
            Some(pending) if self.copy_source(pending.result).is_none() => self.end_copy(),
            _ => Vec::new(),
        }
    }

    fn end_copy(&mut self) -> Vec<Event> {
        let Some(pending) = self.pending_copy.take() else {
            return Vec::new();
        };
        vec![Event::RowsCopied {
            request: pending.request,
            outcome: CopyOutcome::Cancelled,
        }]
    }

    fn copy_source(&self, result: ResultId) -> Option<Source> {
        if let Some((rows, columns)) = self.browsing.size(result) {
            return Some(Source {
                rows,
                columns,
                is_browse: true,
            });
        }
        let state = self.results.get(&result)?;
        Some(Source {
            rows: state.rows,
            columns: state.columns,
            is_browse: false,
        })
    }

    /// New rows first, as the grid shows them, then the loaded ones with their staged values.
    fn copy_text(
        &self,
        result: ResultId,
        source: &Source,
        selection: &CopySelection,
        format: CopyFormat,
    ) -> String {
        let header = format!(
            "{format:?} {}x{}",
            selected_rows(selection),
            selection.columns.len()
        );
        let new_rows = selection.staged.iter().filter_map(|change| match change {
            RowChange::Insert { cells } => Some(
                selection
                    .columns
                    .iter()
                    .map(|column| staged_text(cells, *column).unwrap_or_default())
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        });
        let loaded = selection
            .rows
            .iter()
            .flat_map(Range::clone)
            .map(|row| self.loaded_line(result, source, selection, row));
        let lines = new_rows.chain(loaded).take(LINES);
        std::iter::once(header)
            .chain(lines.map(|cells| cells.join("\t")))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn loaded_line(
        &self,
        result: ResultId,
        source: &Source,
        selection: &CopySelection,
        row: u64,
    ) -> Vec<String> {
        let values = if source.is_browse {
            let window = self.browsing.window(result, row, 1);
            window.and_then(|rows| rows.into_iter().next())
        } else {
            let state = self.results.get(&result);
            let row = state.map_or(row, |state| state.row_at(row));
            Some(select_row(row, source.columns))
        };
        let values = values.unwrap_or_default();
        let edited = selection.staged.iter().find_map(|change| match change {
            RowChange::Update { row: edited, cells } if *edited == row => Some(cells.as_slice()),
            _ => None,
        });
        selection
            .columns
            .iter()
            .map(|column| {
                edited
                    .and_then(|cells| staged_text(cells, *column))
                    .unwrap_or_else(|| {
                        values
                            .get(*column as usize)
                            .map(value_text)
                            .unwrap_or_default()
                    })
            })
            .collect()
    }
}

fn selected_rows(selection: &CopySelection) -> u64 {
    let new_rows = selection
        .staged
        .iter()
        .filter(|change| matches!(change, RowChange::Insert { .. }))
        .count() as u64;
    let loaded: u64 = selection
        .rows
        .iter()
        .map(|range| range.end.saturating_sub(range.start))
        .sum();
    new_rows + loaded
}

/// The same refusals as the Core's.
fn check_selection(
    source: &Source,
    selection: &CopySelection,
    format: CopyFormat,
) -> Result<(), &'static str> {
    if selection.columns.is_empty() {
        return Err("no column is selected");
    }
    let outside = |column: &u32| *column as usize >= source.columns;
    if selection.columns.iter().any(outside) {
        return Err("a column is out of range");
    }
    if format == CopyFormat::SqlInList && selection.columns.len() > 1 {
        return Err("an IN list takes one column");
    }
    let mut end = 0;
    for range in &selection.rows {
        if range.start < end || range.start >= range.end || range.end > source.rows {
            return Err("the rows are out of range or out of order");
        }
        end = range.end;
    }
    for change in &selection.staged {
        let cells = match change {
            RowChange::Insert { cells } => cells,
            RowChange::Update { row, cells } if *row < source.rows => cells,
            RowChange::Update { .. } => return Err("an edited row is out of range"),
            RowChange::Delete { .. } => return Err("a deletion is not a staged value"),
        };
        if cells.iter().any(|cell| outside(&cell.column)) {
            return Err("an edited column is out of range");
        }
    }
    Ok(())
}

fn staged_text(cells: &[crate::CellEdit], column: u32) -> Option<String> {
    let cell = cells.iter().find(|cell| cell.column == column)?;
    Some(match &cell.value {
        EditValue::Text(text) => text.clone(),
        EditValue::Null | EditValue::Default => String::new(),
    })
}

fn value_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(flag) => flag.to_string(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => number.to_string(),
        Value::Bytes(bytes) => bytes.iter().fold("\\x".to_string(), |mut text, byte| {
            text.push_str(&format!("{byte:02x}"));
            text
        }),
        Value::Decimal(text)
        | Value::Text(text)
        | Value::Timestamp(text)
        | Value::Date(text)
        | Value::Time(text)
        | Value::Uuid(text)
        | Value::Json(text)
        | Value::Unknown(text) => text.clone(),
    }
}
