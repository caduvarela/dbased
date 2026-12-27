//! Loading more of a result and counting rows (docs/PROJECT.md 26).

use dbased_commands::{
    BrowseId, Command, ConnectionState, CountOutcome, CountTarget, LimitKey, RequestId, ResultId,
    ResultStatus, TabId,
};
use dbased_sql::is_countable;

use super::UiState;
use crate::state::{results::ResultModel, tabs::Activity, total::Total};

/// The portions offered beside the setting's own.
const PORTION_CHOICES: [u64; 3] = [200, 1_000, 10_000];

impl UiState {
    /// The rows one "Load more" of this tab brings.
    pub fn portion_rows(&self, tab: TabId) -> u64 {
        let chosen = self.tabs.get(tab).and_then(|tab| tab.portion_rows);
        chosen.unwrap_or_else(|| self.limits.get(LimitKey::RowsPerQuery))
    }

    pub fn portion_choices(&self) -> Vec<u64> {
        let mut choices = PORTION_CHOICES.to_vec();
        choices.push(self.limits.get(LimitKey::RowsPerQuery));
        choices.sort_unstable();
        choices.dedup();
        choices
    }

    /// Whether the tab and its connection can take a `LoadMore` of this result now.
    pub fn can_load_more(&self, result: ResultId) -> bool {
        let Some(model) = self.results.get(&result) else {
            return false;
        };
        let Some(tab) = self.tabs.get(model.tab) else {
            return false;
        };
        let connected = self.connections.state_of(Some(tab.connection));
        model.has_more_rows()
            && model.loading.is_none()
            && !tab.activity.is_busy()
            && connected == Some(ConnectionState::Connected)
    }

    /// Whether reaching the end of the grid loads: only while the statement is open, since
    /// otherwise it would run again.
    pub fn scroll_loads_more(&self, result: ResultId) -> bool {
        let paused = self.results.get(&result).is_some_and(|model| {
            model.status() == Some(ResultStatus::Paused) && !model.scroll_blocked
        });
        paused && self.can_load_more(result)
    }

    /// Loads one portion, of `rows` when the user picked a size, which the tab keeps.
    pub fn load_more_result(&mut self, result: ResultId, rows: Option<u64>) -> Vec<Command> {
        if !self.can_load_more(result) {
            return Vec::new();
        }
        let request = self.ids.request();
        let Some(model) = self.results.get_mut(&result) else {
            return Vec::new();
        };
        let tab_id = model.tab;
        model.loading = Some(request);
        model.load_failure = None;
        model.scroll_blocked = false;
        model.rows_buffered = model.outcome.as_ref().map_or(0, |o| o.rows_received);
        let mut commands = Vec::new();
        if let Some(tab) = self.tabs.get_mut(tab_id) {
            tab.activity = Activity::Running(request);
            if let Some(rows) = rows
                && tab.portion_rows != Some(rows)
            {
                tab.portion_rows = Some(rows);
                commands.push(Command::SetPortionRows {
                    tab: tab_id,
                    rows: Some(rows),
                });
            }
        }
        commands.push(Command::LoadMore {
            request,
            tab: tab_id,
            result,
            rows: Some(self.portion_rows(tab_id)),
        });
        commands
    }

    /// True when `request` was a `LoadMore`, which is over now.
    pub(super) fn load_ended(&mut self, request: RequestId, failure: Option<String>) -> bool {
        let Some(model) = self
            .results
            .values_mut()
            .find(|model| model.loading == Some(request))
        else {
            return false;
        };
        model.loading = None;
        model.scroll_blocked |= failure.is_some();
        model.load_failure = failure;
        if let Some(tab) = self.tabs.by_request_mut(request) {
            tab.activity = Activity::Idle;
        }
        true
    }

    /// A cancelled load must not start again by itself at the end of the grid.
    pub(super) fn block_scroll_loading(&mut self, request: RequestId) {
        let loading = self
            .results
            .values_mut()
            .filter(|model| model.loading == Some(request));
        for model in loading {
            model.scroll_blocked = true;
        }
    }

    pub(super) fn result_countable(&self, tab: TabId, sql: &str) -> bool {
        let dialect = self.tab_dialect(tab);
        dialect.is_some_and(|dialect| is_countable(sql, dialect))
    }

    pub fn count_result(&mut self, result: ResultId) -> Vec<Command> {
        let request = self.ids.request();
        let Some(model) = self.results.get_mut(&result) else {
            return Vec::new();
        };
        let Some(origin) = model.origin.clone() else {
            return Vec::new();
        };
        let connected = self.connections.state_of(Some(origin.connection));
        let busy = model.total.counting().is_some();
        if busy || !model.can_be_counted() || connected != Some(ConnectionState::Connected) {
            return Vec::new();
        }
        model.total = Total::Counting(request);
        let target = CountTarget::Statement {
            parameters: dbased_commands::Parameters::AsWritten,
            connection: origin.connection,
            tab: origin.tab,
            sql: origin.sql,
        };
        vec![Command::CountRows { request, target }]
    }

    pub fn cancel_result_count(&mut self, result: ResultId) -> Vec<Command> {
        let model = self.results.get_mut(&result);
        model.and_then(cancelled_count).into_iter().collect()
    }

    pub fn count_table(&mut self, browse: BrowseId) -> Vec<Command> {
        if !self.browse_connected(browse) {
            return Vec::new();
        }
        let request = self.ids.request();
        let Some(model) = self.browses.get_mut(browse) else {
            return Vec::new();
        };
        if model.info.is_none() || model.total.counting().is_some() {
            return Vec::new();
        }
        model.total = Total::Counting(request);
        let target = CountTarget::Table { browse };
        vec![Command::CountRows { request, target }]
    }

    /// Forgets the count of a table, stopping one that runs: its rows are about to change.
    pub fn drop_table_count(&mut self, browse: BrowseId) -> Vec<Command> {
        let Some(model) = self.browses.get_mut(browse) else {
            return Vec::new();
        };
        let running = std::mem::take(&mut model.total).counting();
        running
            .map(|request| Command::CancelCount { request })
            .into_iter()
            .collect()
    }

    pub(super) fn rows_counted(&mut self, request: RequestId, outcome: CountOutcome) {
        let total = match outcome {
            CountOutcome::Counted(count) => Total::Counted(count),
            CountOutcome::Cancelled => Total::NotCounted,
        };
        self.end_count(request, total);
    }

    /// True when `request` was a count.
    pub(super) fn count_failed(&mut self, request: RequestId, message: String) -> bool {
        self.end_count(request, Total::Failed(message))
    }

    fn end_count(&mut self, request: RequestId, ended: Total) -> bool {
        let waiting = Some(request);
        let results = self.results.values_mut().map(|model| &mut model.total);
        let browses = self.browses.iter_mut().map(|model| &mut model.total);
        let Some(total) = results
            .chain(browses)
            .find(|total| total.counting() == waiting)
        else {
            return false;
        };
        *total = ended;
        true
    }
}

/// The command that stops the count of a result which is going away.
pub(super) fn cancelled_count(model: &mut ResultModel) -> Option<Command> {
    let request = model.total.counting()?;
    model.total = Total::NotCounted;
    Some(Command::CancelCount { request })
}
