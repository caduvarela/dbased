//! The fake's portions (docs/PROJECT.md 26.1): a `select <n>` longer than one stops there.
//! Opt-in, so that whoever asks for a big result to look at still gets all of it.

use super::{FakeCore, MAX_ROWS, failed};
use crate::{
    DatabaseKind, ErrorKind, Event, LimitKey, RequestId, ResultId, ResultOutcome, ResultStatus,
    TabId,
};

/// The portion a script runs with.
#[derive(Debug, Clone, Copy)]
pub(super) struct Portion {
    pub(super) rows: u64,
    /// Whether the last statement may stay open.
    pub(super) keeps_open: bool,
}

/// What a `select <total>` delivers when `wanted` rows of it are asked for.
pub(super) fn delivered(total: u64, wanted: u64, stays_open: bool) -> (ResultStatus, u64) {
    let cap = total.min(MAX_ROWS);
    if wanted < cap {
        let status = if stays_open {
            ResultStatus::Paused
        } else {
            ResultStatus::MoreRows
        };
        return (status, wanted);
    }
    if total > MAX_ROWS {
        return (ResultStatus::Truncated, cap);
    }
    (ResultStatus::Completed, cap)
}

pub(super) fn finished(result: ResultId, status: ResultStatus, rows: u64) -> Event {
    Event::ResultFinished {
        result,
        outcome: ResultOutcome {
            status,
            rows_received: rows,
            rows_affected: None,
            partial: status != ResultStatus::Completed,
            error: None,
            cancel_error: None,
            transaction_rolled_back: false,
        },
    }
}

impl FakeCore {
    /// A fake that loads results in portions of `rows_per_query`, like the real Core.
    pub fn portioned(mut self) -> Self {
        self.portions = true;
        self
    }

    /// Time never passes here, so a test ends a pause by saying its time is over.
    pub fn expire_pause(&mut self, tab: TabId) -> Vec<Event> {
        self.end_pause(tab)
    }

    pub(super) fn portion_of(&self, kind: DatabaseKind) -> Option<Portion> {
        self.portions.then(|| Portion {
            rows: self.limits.get(LimitKey::RowsPerQuery),
            keeps_open: kind != DatabaseKind::Sqlite,
        })
    }

    pub(super) fn end_pause(&mut self, tab: TabId) -> Vec<Event> {
        let paused = self
            .results
            .iter_mut()
            .find(|(_, state)| state.tab == tab && state.paused);
        let Some((result, state)) = paused else {
            return Vec::new();
        };
        state.paused = false;
        vec![Event::PauseEnded { result: *result }]
    }

    pub(super) fn release_result(&mut self, result: ResultId) -> Vec<Event> {
        self.results.remove(&result);
        Vec::new()
    }

    pub(super) fn load_more(
        &mut self,
        request: RequestId,
        tab: TabId,
        result: ResultId,
        rows: Option<u64>,
    ) -> Vec<Event> {
        let Some(state) = self.tabs.get(&tab) else {
            return vec![failed(request, ErrorKind::UnknownTab, "unknown tab")];
        };
        if state.running.is_some() {
            let message = "the tab is already running";
            return vec![failed(request, ErrorKind::TabBusy, message)];
        }
        let kind = self.connection_kind(state.connection);
        let known = self.results.get(&result);
        let Some(known) = known.filter(|known| known.tab == tab && known.rows < known.total) else {
            return vec![failed(request, ErrorKind::UnknownResult, "unknown result")];
        };
        let was_open = known.paused;
        let (total, loaded) = (known.total, known.rows);
        let more = rows.unwrap_or_else(|| self.limits.get(LimitKey::RowsPerQuery));
        let keeps_open = kind != Some(DatabaseKind::Sqlite);
        let (status, count) = delivered(total, loaded.saturating_add(more), keeps_open);

        let mut events = Vec::new();
        if !was_open {
            events.extend(self.end_pause(tab));
        }
        let Some(known) = self.results.get_mut(&result) else {
            return events;
        };
        known.rows = count;
        known.paused = status == ResultStatus::Paused;
        if !was_open {
            let columns = super::select_columns(known.columns);
            events.push(Event::RowsReplaced { result, columns });
        }
        events.push(Event::ResultProgress {
            result,
            rows_buffered: count,
        });
        events.push(finished(result, status, count));
        events.push(Event::RequestCompleted { request });
        events
    }
}
