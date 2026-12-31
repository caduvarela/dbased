//! Ordering the loaded rows of a fake result (docs/PROJECT.md 32.5).

use super::rows::select_row;
use super::{FakeCore, ResultState, failed};
use crate::{ErrorKind, Event, RequestId, ResultId, SortKey, Value, sorted_order};

impl ResultState {
    /// The row shown at `place`.
    pub(super) fn row_at(&self, place: u64) -> u64 {
        let known = usize::try_from(place)
            .ok()
            .and_then(|place| self.order.get(place));
        known.copied().unwrap_or(place)
    }
}

impl FakeCore {
    pub(super) fn sort_result(
        &mut self,
        request: RequestId,
        result: ResultId,
        sort: Option<SortKey>,
    ) -> Vec<Event> {
        let Some(state) = self.results.get_mut(&result) else {
            return vec![failed(request, ErrorKind::UnknownResult, "unknown result")];
        };
        if sort.is_some_and(|key| key.column as usize >= state.columns) {
            return vec![failed(
                request,
                ErrorKind::InvalidSelection,
                "no such column",
            )];
        }
        let arrived: Vec<u32> = (0..state.rows).map(|row| row as u32).collect();
        let rows: Vec<Vec<Value>> = (0..state.rows)
            .map(|row| select_row(row, state.columns))
            .collect();
        let by = sort.map(|key| (key.column as usize, key.direction));
        state.order = sorted_order(&rows, by, &arrived)
            .into_iter()
            .map(u64::from)
            .collect();
        let mut events = self.cancel_copy_of(result);
        events.push(Event::ResultSorted {
            request,
            result,
            sort,
        });
        events
    }
}
