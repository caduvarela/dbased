//! Fake query history: entries in memory, kept by the rules of the real Core
//! (docs/PROJECT.md 20.1, 20.3, 20.5). Its clock only moves when something runs.

use std::sync::Arc;
use std::time::Duration;

use dbased_sql::{Dialect, may_hold_password};

use super::parameters::used_by;
use super::script::{ScriptStatement, dialect_of};
use super::{FakeCore, Running, failed};
use crate::{
    ConnectionId, DatabaseKind, Endpoint, ErrorKind, Event, ExecuteTarget, ExecutionStatus,
    HistoryCursor, HistoryEntry, HistoryId, HistoryNotice, HistoryOutcome, HistoryPage,
    HistoryProblem, HistoryQuery, HistoryRows, LimitKey, Limits, LocalTime, Parameter,
    ParameterKind, Parameters, RequestId, ResultStatus, SavedConnection, SavedParameter,
    SavedParameterText, SavedValue, StorageProblem, TabId, quotes_a_secret,
};

/// 2026-12-26 09:00, taking the fake's local time for UTC.
const START_MS: i64 = 1_798_275_600_000;
const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;
const RUN_TIME: Duration = Duration::from_millis(5);

const PAGE_ENTRIES: usize = 100;
const PAGE_BYTES: usize = 1024 * 1024;
const SEARCH_CHARACTERS: usize = 500;
const MESSAGE_CHARACTERS: usize = 1_000;

/// What is known of a run when it starts.
pub(super) struct Draft {
    sql: String,
    dialect: Dialect,
    connection: SavedConnection,
    database: Option<String>,
    statements: u32,
    ran_at_ms: i64,
    parameters: Vec<SavedParameter>,
    // @NOTE: no message quoting one of these is kept, like the real history.
    secrets: Vec<Parameter>,
}

struct Kept {
    /// `ran_at` is written from `ran_at_ms` when a page is answered.
    entry: HistoryEntry,
    ran_at_ms: i64,
}

impl Kept {
    fn position(&self) -> (i64, HistoryId) {
        (self.ran_at_ms, self.entry.id)
    }
}

pub(super) struct HistoryState {
    entries: Vec<Kept>,
    keeping: bool,
    failing: bool,
    notice: Option<HistoryNotice>,
    last_id: i64,
    now_ms: i64,
}

impl Default for HistoryState {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            keeping: true,
            failing: false,
            notice: None,
            last_id: 0,
            now_ms: START_MS,
        }
    }
}

impl HistoryState {
    /// Adds a run, or updates the entry of the same text, connection and database.
    fn keep(&mut self, mut new: HistoryEntry, ran_at_ms: i64) {
        let repeated = self.entries.iter_mut().find(|kept| {
            kept.entry.sql == new.sql
                && kept.entry.connection == new.connection
                && kept.entry.database == new.database
        });
        if let Some(kept) = repeated {
            new.id = kept.entry.id;
            new.run_count = kept.entry.run_count.saturating_add(1);
            *kept = Kept {
                entry: new,
                ran_at_ms,
            };
            return;
        }
        self.last_id += 1;
        new.id = HistoryId(self.last_id);
        self.entries.push(Kept {
            entry: new,
            ran_at_ms,
        });
    }

    fn page(&self, query: &HistoryQuery) -> HistoryPage {
        let text: String = query.text.chars().take(SEARCH_CHARACTERS).collect();
        // @NOTE: like SQLite's `LIKE`, only ASCII letters ignore case.
        let words: Vec<String> = text
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        let after = query.after.map(|cursor| (cursor.ran_at_ms, cursor.id));
        let mut matching: Vec<&Kept> = self
            .entries
            .iter()
            .filter(|kept| after.is_none_or(|after| kept.position() < after))
            .filter(|kept| {
                let connection = query.connection.as_ref();
                connection.is_none_or(|wanted| *wanted == kept.entry.connection)
            })
            .filter(|kept| {
                let sql = kept.entry.sql.to_ascii_lowercase();
                words.iter().all(|word| sql.contains(word.as_str()))
            })
            .collect();
        matching.sort_by_key(|kept| std::cmp::Reverse(kept.position()));

        let mut bytes = 0;
        let mut entries = Vec::new();
        let mut last = None;
        for kept in &matching {
            bytes += entry_size(&kept.entry);
            let full = entries.len() == PAGE_ENTRIES || bytes > PAGE_BYTES;
            if full && !entries.is_empty() {
                break;
            }
            let mut entry = kept.entry.clone();
            entry.ran_at = local_time(kept.ran_at_ms);
            entries.push(entry);
            last = Some(HistoryCursor {
                ran_at_ms: kept.ran_at_ms,
                id: kept.entry.id,
            });
        }
        let next = last.filter(|_| entries.len() < matching.len());
        let connections = match query.after {
            None => self.connections(),
            Some(_) => Vec::new(),
        };
        HistoryPage {
            entries,
            next,
            connections,
            now: local_time(self.now_ms),
            notice: self.notice.clone(),
        }
    }

    /// How many of the newest entries are within every history limit.
    fn fitting(&self, limits: &Limits) -> usize {
        let age_ms = i64::try_from(limits.history_age().as_millis()).unwrap_or(i64::MAX);
        let oldest_ms = self.now_ms.saturating_sub(age_ms);
        let mut newest: Vec<&Kept> = self.entries.iter().collect();
        newest.sort_by_key(|kept| std::cmp::Reverse(kept.position()));
        let mut bytes = 0;
        newest
            .into_iter()
            .take(limits.count(LimitKey::HistoryEntries))
            .take_while(|kept| {
                bytes += u64::try_from(entry_size(&kept.entry)).unwrap_or(u64::MAX);
                kept.ran_at_ms >= oldest_ms && bytes <= limits.history_bytes()
            })
            .count()
    }

    /// Every connection with entries, the latest used first.
    fn connections(&self) -> Vec<SavedConnection> {
        let mut newest: Vec<&Kept> = self.entries.iter().collect();
        newest.sort_by_key(|kept| std::cmp::Reverse(kept.position()));
        let mut connections: Vec<SavedConnection> = Vec::new();
        for kept in newest {
            if !connections.contains(&kept.entry.connection) {
                connections.push(kept.entry.connection.clone());
            }
        }
        connections
    }
}

impl FakeCore {
    pub(super) fn keep_parameter_sample(&mut self) {
        let text = |text: &str| SavedParameterText {
            text: text.to_owned(),
            kind: ParameterKind::Automatic,
        };
        let value = |name: &str, value| SavedParameter {
            name: name.to_owned(),
            value,
        };
        let sql = "select * from orders\nwhere customer_id = :customer_id and status in (:status)\n  and (:since is null or created_at > :since) and token = :api_token";
        let ran_at_ms = START_MS - MINUTE_MS;
        let mut entry = completed(sql, saved_connection(1, "Local Postgres"), ran_at_ms);
        entry.rows = Some(HistoryRows::Returned(12));
        entry.parameters = vec![
            value(":customer_id", Some(SavedValue::One(text("42")))),
            value(
                ":status",
                Some(SavedValue::Many(vec![text("late"), text("paid")])),
            ),
            value(":since", Some(SavedValue::Null)),
            value(":api_token", None),
        ];
        self.history.keep(entry, ran_at_ms);
    }

    /// How many entries the history limits of `limits` would delete.
    pub(super) fn history_over(&self, limits: &Limits) -> u64 {
        let over = self.history.entries.len() - self.history.fitting(limits);
        u64::try_from(over).unwrap_or(u64::MAX)
    }

    pub(super) fn trim_history(&mut self) {
        let kept = self.history.fitting(&self.limits);
        let entries = &mut self.history.entries;
        entries.sort_by_key(|kept| std::cmp::Reverse(kept.position()));
        entries.truncate(kept);
    }

    /// Eight entries over two days, for screenshots; the first connection is Production.
    pub fn with_history() -> Self {
        let mut core = Self::new().marked_production();
        for seed in sample_entries() {
            core.history.keep(seed.0, seed.1);
        }
        core
    }

    /// `count` different entries, one a minute, the newest just before the clock.
    pub fn with_generated_history(count: usize) -> Self {
        let mut core = Self::new();
        let connection = saved_connection(1, "Local Postgres");
        for index in 0..count {
            let age = i64::try_from(count - index).unwrap_or(i64::MAX);
            let ran_at_ms = START_MS.saturating_sub(age.saturating_mul(MINUTE_MS));
            let sql = format!("select * from table_{index}\nwhere id = {index}");
            let entry = completed(&sql, connection.clone(), ran_at_ms);
            core.history.last_id += 1;
            let entry = HistoryEntry {
                id: HistoryId(core.history.last_id),
                ..entry
            };
            core.history.entries.push(Kept { entry, ran_at_ms });
        }
        core
    }

    /// Every search, deletion and clearing fails, as with a full disk.
    pub fn with_failing_history() -> Self {
        let mut core = Self::new();
        core.history.failing = true;
        core
    }

    /// Every page carries `notice`.
    pub fn with_history_notice(mut self, notice: HistoryNotice) -> Self {
        self.history.notice = Some(notice);
        self
    }

    /// The `[history] keep` setting.
    pub fn keeps_history(&self) -> bool {
        self.history.keeping
    }

    pub(super) fn search_history(
        &mut self,
        request: RequestId,
        query: &HistoryQuery,
    ) -> Vec<Event> {
        if self.history.failing {
            return vec![history_failure(request)];
        }
        let page = self.history.page(query);
        vec![Event::HistoryLoaded { request, page }]
    }

    pub(super) fn delete_history_entry(&mut self, request: RequestId, id: HistoryId) -> Vec<Event> {
        if self.history.failing {
            return vec![history_failure(request)];
        }
        self.history.entries.retain(|kept| kept.entry.id != id);
        vec![Event::RequestCompleted { request }]
    }

    pub(super) fn clear_history(&mut self, request: RequestId) -> Vec<Event> {
        if self.history.failing {
            return vec![history_failure(request)];
        }
        self.history.entries.clear();
        vec![Event::RequestCompleted { request }]
    }

    pub(super) fn set_history_keeping(&mut self, request: RequestId, enabled: bool) -> Vec<Event> {
        self.history.keeping = enabled;
        if enabled {
            return vec![Event::RequestCompleted { request }];
        }
        self.clear_history(request)
    }

    pub(super) fn rename_in_history(&mut self, id: ConnectionId, old: &str, new: &str) {
        for kept in &mut self.history.entries {
            let connection = &mut kept.entry.connection;
            if connection.id == id && connection.name == old {
                connection.name = new.to_owned();
            }
        }
    }

    /// Starts the record of a run and moves the clock.
    pub(super) fn history_draft(
        &mut self,
        tab: TabId,
        script: &str,
        (target, parameters): (ExecuteTarget, &Parameters),
        statements: &[ScriptStatement],
    ) -> Option<Draft> {
        let state = self.tabs.get(&tab)?;
        let connection = self
            .connections
            .iter()
            .find(|connection| connection.id == state.connection)?;
        let kind = connection.settings.kind();
        let database = match &connection.settings.endpoint {
            Endpoint::Server(server) => {
                let moved = (kind == DatabaseKind::MySql).then(|| state.search_path.database());
                Some(moved.flatten().unwrap_or(&server.database).to_owned())
            }
            Endpoint::File(file) => file
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
        };
        let sql = match target {
            ExecuteTarget::Current { .. } => statements.first()?.text.as_str(),
            ExecuteTarget::Selection { start, end } => script.get(start..end)?.trim(),
            ExecuteTarget::All => script.trim(),
        };
        let ran_at_ms = self.history.now_ms;
        self.history.now_ms += MINUTE_MS;
        let texts: Vec<&str> = statements
            .iter()
            .map(|statement| statement.text.as_str())
            .collect();
        let used = used_by(parameters, dialect_of(kind), &texts);
        Some(Draft {
            parameters: used.iter().map(Parameter::saved).collect(),
            secrets: used.into_iter().filter(|value| value.secret).collect(),
            sql: sql.to_owned(),
            dialect: dialect_of(kind),
            connection: saved_connection(connection.id.0, &connection.settings.name),
            database,
            statements: u32::try_from(statements.len()).unwrap_or(u32::MAX),
            ran_at_ms,
        })
    }

    /// Records a run whose events already hold its end.
    pub(super) fn record_finished(&mut self, draft: Option<Draft>, events: &[Event]) {
        let Some(draft) = draft else { return };
        let Some((mut outcome, rows)) = ending_of(events) else {
            return;
        };
        if let HistoryOutcome::Failed { message, .. } = &mut outcome
            && quotes_a_secret(message, &draft.secrets)
        {
            message.clear();
        }
        let rows = rows.filter(|_| draft.statements == 1);
        self.record(draft, outcome, rows);
    }

    pub(super) fn record_cancelled(&mut self, running: &mut Running) {
        let Some(draft) = running.draft.take() else {
            return;
        };
        let statement = running.statement + 1;
        self.record(draft, HistoryOutcome::Cancelled { statement }, None);
    }

    fn record(&mut self, draft: Draft, outcome: HistoryOutcome, rows: Option<HistoryRows>) {
        let excluded = !self.history.keeping
            || entry_bytes(&draft.sql, &draft.parameters) > self.limits.history_entry_bytes()
            || may_hold_password(&draft.sql, draft.dialect);
        if excluded {
            return;
        }
        let entry = HistoryEntry {
            database: draft.database,
            statements: draft.statements,
            rows,
            outcome,
            parameters: draft.parameters,
            ..completed(&draft.sql, draft.connection, draft.ran_at_ms)
        };
        self.history.keep(entry, draft.ran_at_ms);
    }
}

/// What an entry takes: its text and its values.
fn entry_bytes(sql: &str, parameters: &[SavedParameter]) -> usize {
    let values: usize = parameters.iter().map(SavedParameter::bytes).sum();
    sql.len() + values
}

fn entry_size(entry: &HistoryEntry) -> usize {
    entry_bytes(&entry.sql, &entry.parameters)
}

/// The outcome of a finished execution and the rows of its last result.
fn ending_of(events: &[Event]) -> Option<(HistoryOutcome, Option<HistoryRows>)> {
    let mut columns = false;
    let mut rows = None;
    let mut message = String::new();
    for event in events {
        match event {
            Event::ResultStarted { columns: found, .. } => columns = !found.is_empty(),
            Event::ResultFinished { outcome, .. } => {
                let succeeded = matches!(
                    outcome.status,
                    ResultStatus::Completed | ResultStatus::Truncated
                );
                // @NOTE: a portion records no count: the history cannot say "or more".
                rows = if columns {
                    Some(HistoryRows::Returned(outcome.rows_received))
                } else {
                    outcome.rows_affected.map(HistoryRows::Affected)
                }
                .filter(|_| succeeded);
                if let Some(error) = &outcome.error {
                    message = error.message.chars().take(MESSAGE_CHARACTERS).collect();
                }
            }
            Event::ExecutionFinished { status, .. } => {
                let outcome = match status {
                    ExecutionStatus::Completed => HistoryOutcome::Completed,
                    ExecutionStatus::StoppedOnError { statement }
                    | ExecutionStatus::Aborted { statement, .. } => HistoryOutcome::Failed {
                        statement: statement + 1,
                        message,
                    },
                    ExecutionStatus::Cancelled { statement } => HistoryOutcome::Cancelled {
                        statement: statement + 1,
                    },
                };
                return Some((outcome, rows));
            }
            _ => {}
        }
    }
    None
}

fn history_failure(request: RequestId) -> Event {
    let problem = HistoryProblem::Storage(StorageProblem::DiskFull);
    let kind = ErrorKind::HistoryStorage(problem);
    failed(request, kind, "storage failure: cannot use the history")
}

fn saved_connection(id: u64, name: &str) -> SavedConnection {
    SavedConnection {
        id: ConnectionId(id),
        name: name.to_owned(),
    }
}

/// A run of one statement that completed, to be changed where it differs.
fn completed(sql: &str, connection: SavedConnection, ran_at_ms: i64) -> HistoryEntry {
    HistoryEntry {
        id: HistoryId(0),
        sql: Arc::from(sql),
        ran_at: local_time(ran_at_ms),
        run_count: 1,
        connection,
        database: Some("dbased".to_owned()),
        statements: 1,
        elapsed: RUN_TIME,
        rows: None,
        outcome: HistoryOutcome::Completed,
        parameters: Vec::new(),
    }
}

fn sample_entries() -> Vec<(HistoryEntry, i64)> {
    let postgres = || saved_connection(1, "Local Postgres");
    let mysql = || saved_connection(2, "Local MySQL");
    let sample = |sql: &str, connection, minutes_ago: i64| {
        let ran_at_ms = START_MS - minutes_ago * MINUTE_MS;
        (completed(sql, connection, ran_at_ms), ran_at_ms)
    };
    let yesterday = DAY_MS / MINUTE_MS;

    let mut late_orders = sample("select * from orders\nwhere status = 'late'", postgres(), 3);
    late_orders.0.run_count = 12;
    late_orders.0.rows = Some(HistoryRows::Returned(1_204));
    late_orders.0.elapsed = Duration::from_millis(35);
    let mut failure = sample("update customers set region = 'north'", mysql(), 17);
    failure.0.outcome = HistoryOutcome::Failed {
        statement: 1,
        message: "Unknown column 'region' in 'field list'".to_owned(),
    };
    let mut cancelled = sample("select * from events order by created_at", postgres(), 44);
    cancelled.0.outcome = HistoryOutcome::Cancelled { statement: 1 };
    cancelled.0.elapsed = Duration::from_secs(12);
    let script = "-- monthly report\nselect count(*) from orders;\nselect sum(total) from orders;\nselect * from refunds;";
    let mut report = sample(script, postgres(), yesterday);
    report.0.statements = 3;
    report.0.elapsed = Duration::from_millis(820);
    let mut count = sample("select count(*) from customers", mysql(), yesterday + 25);
    count.0.rows = Some(HistoryRows::Returned(1));
    let mut deleted = sample(
        "delete from sessions where expires_at < now()",
        saved_connection(9, "Old staging"),
        yesterday + 90,
    );
    deleted.0.rows = Some(HistoryRows::Affected(318));
    let mut migration = sample(
        "alter table orders add column note text;\nupdate orders set note = '';",
        postgres(),
        yesterday + 140,
    );
    migration.0.statements = 2;
    migration.0.outcome = HistoryOutcome::Failed {
        statement: 2,
        message: "relation \"orders\" is locked".to_owned(),
    };
    let mut local = sample(
        "select name from sqlite_schema",
        saved_connection(3, "Local SQLite"),
        yesterday + 200,
    );
    local.0.database = Some("local.sqlite".to_owned());
    local.0.rows = Some(HistoryRows::Returned(6));

    vec![
        local,
        migration,
        deleted,
        count,
        report,
        cancelled,
        failure,
        late_orders,
    ]
}

/// The calendar date of a day counted from 1970-01-01 (the civil-from-days method).
fn local_time(ms: i64) -> LocalTime {
    let day_number = ms.div_euclid(DAY_MS) + 719_468;
    let minutes = ms.rem_euclid(DAY_MS) / MINUTE_MS;
    let era = day_number.div_euclid(146_097);
    let day_of_era = day_number.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    LocalTime {
        year: year as i32,
        month: month as u8,
        day: day as u8,
        hour: (minutes / 60) as u8,
        minute: (minutes % 60) as u8,
    }
}
