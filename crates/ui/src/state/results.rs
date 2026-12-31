use dbased_commands::{
    ColumnMeta, RequestId, ResultId, ResultOutcome, ResultStatus, SortKey, TabId,
};

use super::{export::ResultOrigin, total::Total};

/// Where "Load all" stands when it has a question to ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadAll {
    /// Reading up to the limit, to ask about the rest after.
    ReadingToLimit,
    Asking,
}

/// The order the loaded rows of a result are shown in (docs/PROJECT.md 32.5).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResultOrder {
    /// The one the rows are in; `None` is the order they arrived in.
    pub sort: Option<SortKey>,
    /// The request on its way and what it asks for.
    pub sorting: Option<(RequestId, Option<SortKey>)>,
    /// The runs and the loaded rows the last request covered; other ones ask again.
    pub covered: (u64, u64),
    /// How many times the rows moved, so the grid knows when its cached ones are stale.
    pub reorders: u64,
}

impl ResultOrder {
    /// What the header marks: what was asked for, before it is done.
    pub fn marked(&self) -> Option<SortKey> {
        self.sorting.map_or(self.sort, |(_, sort)| sort)
    }
}

/// One result set as the UI tracks it. Rows are not here: the grid pulls them in windows.
#[derive(Debug, Clone, PartialEq)]
pub struct ResultModel {
    pub id: ResultId,
    pub tab: TabId,
    /// The `N` of "Result N", counted from 1.
    pub number: u32,
    pub columns: Vec<ColumnMeta>,
    pub rows_buffered: u64,
    /// Unknown only if the execution that produced it was not tracked.
    pub origin: Option<ResultOrigin>,
    /// Made by a run that asked for another result tab, so a plain run leaves it.
    pub kept: bool,
    /// `None` while the statement is still running.
    pub outcome: Option<ResultOutcome>,
    /// The `LoadMore` that is running.
    pub loading: Option<RequestId>,
    /// Why the last one did not bring rows.
    pub load_failure: Option<String>,
    /// Set after a load that failed or was cancelled, so scrolling does not try it again.
    pub scroll_blocked: bool,
    /// How many times every row was replaced, so the grid knows when its rows are stale.
    pub replaced: u64,
    /// It stopped with more rows at least once.
    pub had_more: bool,
    /// Whether the statement can be counted; read once, as it can be long.
    pub countable: bool,
    pub total: Total,
    pub order: ResultOrder,
    pub load_all: Option<LoadAll>,
    /// Set while the load on its way is one of "Load all", not a single page.
    pub loading_all: bool,
}

impl ResultModel {
    pub fn new(id: ResultId, tab: TabId, columns: Vec<ColumnMeta>) -> Self {
        Self {
            id,
            tab,
            number: id.statement + 1,
            columns,
            rows_buffered: 0,
            origin: None,
            kept: false,
            outcome: None,
            loading: None,
            load_failure: None,
            scroll_blocked: false,
            replaced: 0,
            had_more: false,
            countable: false,
            total: Total::NotCounted,
            order: ResultOrder::default(),
            load_all: None,
            loading_all: false,
        }
    }

    /// There are rows left that `LoadMore` can bring.
    pub fn has_more_rows(&self) -> bool {
        matches!(
            self.status(),
            Some(ResultStatus::Paused | ResultStatus::MoreRows)
        )
    }

    /// Whether an exact count would say more than the rows on screen.
    pub fn can_be_counted(&self) -> bool {
        let cut = self.status() == Some(ResultStatus::Truncated);
        self.countable && self.loading.is_none() && (cut || self.has_more_rows())
    }

    pub fn status(&self) -> Option<ResultStatus> {
        self.outcome.as_ref().map(|outcome| outcome.status)
    }

    /// Rows can be moved once they stopped arriving.
    pub fn can_be_sorted(&self) -> bool {
        self.outcome.is_some() && self.loading.is_none() && self.has_grid()
    }

    /// The order speaks of the loaded rows only, and the statement had more.
    pub fn sorts_a_part(&self) -> bool {
        let part = self.status() != Some(ResultStatus::Completed);
        self.order.marked().is_some() && part
    }

    /// Rows that arrived after the last request are not in their places yet.
    pub fn needs_sorting_again(&self) -> bool {
        let covered = (self.replaced, self.row_count());
        let behind = self.order.sort.is_some() && self.order.covered != covered;
        behind && self.order.sorting.is_none() && self.can_be_sorted()
    }

    /// Statements without columns (DDL, errors, cancelled starts) show a message, not a grid.
    pub fn has_grid(&self) -> bool {
        !self.columns.is_empty()
    }

    /// The statement to run again, once a result with rows has ended without failing.
    pub fn exportable_origin(&self) -> Option<&ResultOrigin> {
        let ended_well = matches!(
            self.status(),
            Some(
                ResultStatus::Completed
                    | ResultStatus::Truncated
                    | ResultStatus::Cancelled
                    | ResultStatus::Paused
                    | ResultStatus::MoreRows
            )
        );
        if !ended_well || !self.has_grid() {
            return None;
        }
        self.origin.as_ref()
    }

    /// Rows the grid may ask for.
    pub fn row_count(&self) -> u64 {
        match &self.outcome {
            Some(outcome) if self.loading.is_some() => {
                outcome.rows_received.max(self.rows_buffered)
            }
            Some(outcome) => outcome.rows_received,
            None => self.rows_buffered,
        }
    }

    /// 1-based, as shown to the user.
    pub fn title(&self) -> String {
        tr!("result.title", number = self.number)
    }

    /// The few words the tab row has room for.
    pub fn status_line(&self) -> String {
        let Some(outcome) = self.outcome.as_ref().filter(|_| self.loading.is_none()) else {
            return tr_count!("result.running", self.row_count());
        };
        let rows = outcome.rows_received;
        // @NOTE: a count no larger than what is loaded is of other data than these rows.
        let total = self.total.counted().filter(|total| total.rows > rows);
        match outcome.status {
            ResultStatus::Completed => self.completed_line(outcome, rows),
            ResultStatus::Truncated => match total {
                Some(total) => loaded_of(rows, total.rows),
                None => tr_count!("result.rows", rows),
            },
            ResultStatus::Cancelled => tr_count!("result.cancelled_after", rows),
            ResultStatus::Failed => tr!("result.failed"),
            ResultStatus::Paused | ResultStatus::MoreRows => match total {
                Some(total) => loaded_of(rows, total.rows),
                None => tr_count!("result.more_rows", rows),
            },
        }
    }

    fn completed_line(&self, outcome: &ResultOutcome, rows: u64) -> String {
        if self.had_more && rows > 1 {
            return tr_count!("result.all_rows", rows);
        }
        if self.has_grid() {
            return tr_count!("result.rows", rows);
        }
        match outcome.rows_affected {
            Some(affected) => tr_count!("result.affected", affected),
            None => tr!("result.ok"),
        }
    }

    /// What is too long for the tab row, if there is anything to add to it.
    pub fn notice(&self) -> Option<String> {
        if let Some(failure) = &self.load_failure {
            return Some(tr!("totals.load_failed", message = failure));
        }
        if let Total::Failed(failure) = &self.total {
            return Some(tr!("totals.count_failed", message = failure));
        }
        let outcome = self.outcome.as_ref()?;
        match outcome.status {
            ResultStatus::Truncated => Some(tr!("result.truncated_notice")),
            ResultStatus::Failed => failed_line(outcome),
            _ => None,
        }
    }
}

fn loaded_of(loaded: u64, total: u64) -> String {
    let loaded = super::format_count(loaded);
    tr_count!("result.loaded_of", total, loaded = loaded)
}

fn failed_line(outcome: &ResultOutcome) -> Option<String> {
    let error = outcome.error.as_ref()?;
    if let Some(failure) = &outcome.failure {
        let message = crate::i18n::error_message(failure);
        return Some(tr!("result.failed_plain", message = message));
    }
    let line = match error.position {
        Some(position) => tr!(
            "result.failed_at",
            message = error.message,
            sqlstate = error.sqlstate,
            position = position
        ),
        None => tr!(
            "result.failed_with",
            message = error.message,
            sqlstate = error.sqlstate
        ),
    };
    Some(line)
}

#[cfg(test)]
mod tests {
    use dbased_commands::{
        ConnectionId, DatabaseError, ErrorInfo, ErrorKind, NetworkCause, RequestId,
    };

    use super::*;

    fn model(columns: usize) -> ResultModel {
        let columns = (0..columns)
            .map(|index| ColumnMeta {
                name: format!("c{index}"),
                type_name: "text".to_string(),
                nullable: None,
            })
            .collect();
        ResultModel::new(
            ResultId {
                request: RequestId(1),
                statement: 1,
            },
            TabId(1),
            columns,
        )
    }

    fn outcome(status: ResultStatus, rows: u64) -> ResultOutcome {
        ResultOutcome {
            status,
            rows_received: rows,
            rows_affected: None,
            partial: false,
            error: None,
            cancel_error: None,
            failure: None,
            transaction_rolled_back: false,
        }
    }

    #[test]
    fn a_result_with_more_rows_does_not_look_complete() {
        let mut result = model(1);
        for status in [ResultStatus::Paused, ResultStatus::MoreRows] {
            result.outcome = Some(outcome(status, 1_000));

            assert_eq!(result.status_line(), "1,000+ rows");
            assert!(result.notice().is_none());
        }
    }

    #[test]
    fn a_running_result_follows_the_progress() {
        let mut result = model(2);
        result.rows_buffered = 1_500;
        assert!(result.outcome.is_none());
        assert_eq!(result.row_count(), 1_500);
        assert_eq!(result.status_line(), "1,500 rows...");
    }

    #[test]
    fn a_finished_result_uses_the_final_row_count() {
        let mut result = model(2);
        result.rows_buffered = 10;
        result.outcome = Some(outcome(ResultStatus::Completed, 12));
        assert_eq!(result.row_count(), 12);
        assert_eq!(result.status_line(), "12 rows");
    }

    #[test]
    fn only_an_ended_result_with_rows_can_be_exported() {
        let origin = ResultOrigin {
            connection: ConnectionId(1),
            tab: None,
            sql: "select 1".to_string(),
            values: crate::state::RunValues::AS_WRITTEN,
        };
        let mut result = model(1);
        result.origin = Some(origin.clone());
        assert_eq!(result.exportable_origin(), None);
        result.outcome = Some(outcome(ResultStatus::Truncated, 1));
        assert_eq!(result.exportable_origin(), Some(&origin));
        result.outcome = Some(outcome(ResultStatus::Failed, 0));
        assert_eq!(result.exportable_origin(), None);

        let mut without_columns = model(0);
        without_columns.origin = Some(origin);
        without_columns.outcome = Some(outcome(ResultStatus::Completed, 0));
        assert_eq!(without_columns.exportable_origin(), None);
    }

    #[test]
    fn titles_are_one_based() {
        assert_eq!(model(1).title(), "Result 2");
    }

    #[test]
    fn statements_without_columns_say_what_they_changed() {
        let mut result = model(0);
        let mut done = outcome(ResultStatus::Completed, 0);
        done.rows_affected = Some(3);
        result.outcome = Some(done);
        assert!(!result.has_grid());
        assert_eq!(result.status_line(), "OK, 3 rows affected");
    }

    #[test]
    fn a_failure_of_the_connection_is_said_from_its_kind_without_a_sqlstate() {
        let lost = ErrorKind::SshLost(NetworkCause::TimedOut);
        let mut failed = outcome(ResultStatus::Failed, 0);
        failed.error = Some(DatabaseError {
            sqlstate: String::new(),
            message: "SSH: the SSH connection was lost: connection timed out".to_string(),
            detail: None,
            hint: None,
            position: None,
        });
        failed.failure = Some(Box::new(ErrorInfo {
            kind: lost,
            message: "SSH: the SSH connection was lost".to_string(),
            database: None,
            identity: None,
        }));

        crate::i18n::set_locale(crate::i18n::PORTUGUESE);
        let line = failed_line(&failed);
        crate::i18n::set_locale(crate::i18n::ENGLISH);

        assert_eq!(
            line.as_deref(),
            Some("Falhou: A conexão SSH foi perdida: o tempo de conexão esgotou")
        );
    }

    #[test]
    fn truncated_and_cancelled_results_say_so() {
        let mut result = model(1);
        result.outcome = Some(outcome(ResultStatus::Truncated, 5_000_000));
        assert_eq!(result.status_line(), "5,000,000 rows");
        assert_eq!(
            result.notice().as_deref(),
            Some(
                "Truncated at the row or memory limit (Settings > Limits): only the first rows were loaded."
            )
        );
        result.outcome = Some(outcome(ResultStatus::Cancelled, 40));
        assert_eq!(result.status_line(), "Cancelled after 40 rows");
        assert_eq!(result.notice(), None);
    }

    #[test]
    fn a_failure_names_the_error_and_position() {
        let mut result = model(0);
        let mut failed = outcome(ResultStatus::Failed, 0);
        failed.error = Some(DatabaseError {
            sqlstate: "42601".to_string(),
            message: "syntax error".to_string(),
            detail: None,
            hint: None,
            position: Some(6),
        });
        result.outcome = Some(failed);
        assert_eq!(result.status_line(), "Failed");
        assert_eq!(
            result.notice().as_deref(),
            Some("Failed: syntax error (SQLSTATE 42601, position 6)")
        );
    }
}
