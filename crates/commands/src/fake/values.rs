//! `FetchValue` and `SaveValue` (docs/PROJECT.md 23.8), answered from the computed rows.
//! Nothing is written: what was saved is kept for the tests.

use std::path::PathBuf;

use super::rows::select_row;
use super::{FakeCore, failed};
use crate::{
    ErrorKind, Event, RequestId, ResultId, SaveSource, SaveTarget, Value, ValuePart, stored_bytes,
};

/// A `FetchValue` of this row is answered only by `release_values`.
pub const WAITING_ROW: u64 = 77;

#[derive(Default)]
pub(super) struct ValueState {
    waiting: Vec<Event>,
    saved: Vec<(SaveTarget, Vec<u8>)>,
}

impl FakeCore {
    /// The answers held back for `WAITING_ROW`.
    pub fn release_values(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.values.waiting)
    }

    /// What was saved, in order.
    pub fn saved_values(&self) -> &[(SaveTarget, Vec<u8>)] {
        &self.values.saved
    }

    pub(super) fn fetch_value(
        &mut self,
        request: RequestId,
        result: ResultId,
        cell: (u64, u32),
        limit: u64,
    ) -> Vec<Event> {
        let value = match self.stored_cell(result, cell) {
            Ok(value) => value,
            Err(kind) => return vec![refused(request, kind)],
        };
        let limit = limit.min(self.limits.viewer_load_all_bytes());
        let part = ValuePart::of(&value, limit);
        let answer = Event::ValueLoaded { request, part };
        if cell.0 == WAITING_ROW {
            self.values.waiting.push(answer);
            return Vec::new();
        }
        vec![answer]
    }

    pub(super) fn save_value(
        &mut self,
        request: RequestId,
        source: SaveSource,
        target: SaveTarget,
    ) -> Vec<Event> {
        let bytes = match source {
            SaveSource::Bytes(bytes) => bytes.to_vec(),
            SaveSource::Cell {
                result,
                row,
                column,
            } => {
                let value = match self.stored_cell(result, (row, column)) {
                    Ok(value) => value,
                    Err(kind) => return vec![refused(request, kind)],
                };
                match stored_bytes(&value) {
                    Some(bytes) => bytes.into_owned(),
                    None => return vec![refused(request, ErrorKind::InvalidSelection)],
                }
            }
        };
        let path = match &target {
            SaveTarget::File(path) => path.clone(),
            SaveTarget::Opened { name, kind } => {
                PathBuf::from("opened").join(format!("{name}.{}", kind.extension()))
            }
        };
        let written = bytes.len() as u64;
        self.values.saved.push((target, bytes));
        vec![Event::ValueSaved {
            request,
            path,
            bytes: written,
        }]
    }

    fn stored_cell(&self, result: ResultId, cell: (u64, u32)) -> Result<Value, ErrorKind> {
        let (row, column) = cell;
        let column = column as usize;
        let values = match self.browsing.window(result, row, 1) {
            Some(mut rows) => rows.pop(),
            None => {
                let state = self.results.get(&result).ok_or(ErrorKind::UnknownResult)?;
                (row < state.rows).then(|| select_row(state.row_at(row), state.columns))
            }
        };
        values
            .and_then(|values| values.get(column).cloned())
            .ok_or(ErrorKind::InvalidSelection)
    }
}

fn refused(request: RequestId, kind: ErrorKind) -> Event {
    failed(request, kind, "the value cannot be read")
}
