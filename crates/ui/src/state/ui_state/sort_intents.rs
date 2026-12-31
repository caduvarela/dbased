//! Sorting a table on the server and the loaded rows of a result (docs/PROJECT.md 32.5).

use dbased_commands::{BrowseId, Command, ErrorInfo, LoadedRows, RequestId, ResultId, SortKey};

use super::UiState;
use crate::state::browse::BrowseRequest;

impl UiState {
    /// Orders the loaded rows of a result, or with `None` puts them back as they arrived.
    pub fn sort_result(&mut self, result: ResultId, sort: Option<SortKey>) -> Vec<Command> {
        let Some(model) = self.results.get(&result) else {
            return Vec::new();
        };
        if !model.can_be_sorted() {
            self.show_notice(tr!("sort.wait"));
            return Vec::new();
        }
        let request = self.ids.request();
        let Some(model) = self.results.get_mut(&result) else {
            return Vec::new();
        };
        model.order.sorting = Some((request, sort));
        model.order.covered = (model.replaced, model.row_count());
        vec![Command::SortResult {
            request,
            result,
            sort,
        }]
    }

    /// Asks again when rows arrived after the result was sorted.
    pub fn sort_new_rows(&mut self, result: ResultId) -> Vec<Command> {
        let model = self.results.get(&result);
        match model.filter(|model| model.needs_sorting_again()) {
            Some(model) => {
                let sort = model.order.sort;
                self.sort_result(result, sort)
            }
            None => Vec::new(),
        }
    }

    /// Reads a table again in another order. Staged edits stand for rows by their place, so
    /// with any pending the order stays.
    pub fn sort_browse(&mut self, id: BrowseId, sort: Option<SortKey>) -> Vec<Command> {
        let Some(browse) = self.browses.get(id) else {
            return Vec::new();
        };
        let readable = browse.info.is_some() && browse.stale.is_none() && !browse.is_busy();
        if !readable {
            return Vec::new();
        }
        if !browse.staging.is_empty() {
            self.refuse_sort_of_staged_rows();
            return Vec::new();
        }
        let request = self.ids.request();
        let Some(browse) = self.browses.get_mut(id) else {
            return Vec::new();
        };
        browse.request = Some(BrowseRequest::Sorting(request, sort));
        browse.failure = None;
        vec![Command::SortBrowse {
            request,
            browse: id,
            sort,
        }]
    }

    pub fn refuse_sort_of_staged_rows(&mut self) {
        self.show_notice(tr!("sort.staged"));
    }

    pub(super) fn browse_sorted(
        &mut self,
        request: RequestId,
        id: BrowseId,
        sort: Option<SortKey>,
        rows: LoadedRows,
    ) {
        let Some(browse) = self.browses.get_mut(id) else {
            return;
        };
        let waited = browse.request.is_some_and(|known| known.id() == request);
        if waited {
            browse.sorted(sort, rows);
        }
    }

    pub(super) fn result_sorted(
        &mut self,
        request: RequestId,
        result: ResultId,
        sort: Option<SortKey>,
    ) {
        let Some(model) = self.results.get_mut(&result) else {
            return;
        };
        if model
            .order
            .sorting
            .is_some_and(|(known, _)| known == request)
        {
            model.order.sorting = None;
            model.order.sort = sort;
            model.order.reorders += 1;
        }
    }

    /// True when `request` was the sort of a result, which keeps the order it had.
    pub(super) fn result_sort_failed(&mut self, request: RequestId, error: &ErrorInfo) -> bool {
        let waiting = self.results.values_mut().find(|model| {
            let sorting = model.order.sorting;
            sorting.is_some_and(|(known, _)| known == request)
        });
        let Some(model) = waiting else {
            return false;
        };
        model.order.sorting = None;
        let message = crate::i18n::error_message(error);
        self.show_notice(tr!("sort.could_not", message = message));
        true
    }
}
