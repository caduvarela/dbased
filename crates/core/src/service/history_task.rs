//! The history has its own task, the only user of its file, so a locked or slow disk never
//! delays a run. It takes jobs in order from one bounded channel (docs/PROJECT.md 20.4).

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use async_channel::Sender;
use dbased_commands::{
    ConnectionId, ConnectionSettings, Endpoint, Event, ExecuteTarget, ExecutionStatus, HistoryId,
    HistoryOutcome, HistoryQuery, HistoryRows, Parameter, Parameters, RequestId, SavedConnection,
    SavedParameter, StatementSpan, quotes_a_secret,
};
use dbased_sql::{Dialect, parameters_in, split_statements};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::ConnectionStore;
use super::error_info::error_info;
use crate::CoreError;
use crate::history::{HistoryStore, NewRun, Retention};

const JOB_CAPACITY: usize = 64;

pub(super) enum HistoryJob {
    Record(Box<NewRun>),
    Search {
        request: RequestId,
        query: HistoryQuery,
    },
    Delete {
        request: RequestId,
        id: HistoryId,
    },
    Clear {
        request: RequestId,
    },
    SetKeeping {
        request: RequestId,
        enabled: bool,
    },
    Count {
        request: RequestId,
        retention: Retention,
    },
    /// New limits. `saved` is how writing them went; the request ends once the entries over
    /// them are gone.
    Retain {
        request: RequestId,
        retention: Retention,
        trim: bool,
        saved: Result<(), CoreError>,
    },
    Rename {
        renamed: SavedConnection,
        new: String,
    },
}

/// The sending side. It never waits.
#[derive(Clone)]
pub(super) struct Recorder {
    jobs: mpsc::Sender<HistoryJob>,
    /// A run did not fit in the channel.
    lost: Arc<AtomicBool>,
}

/// The receiving side, until the task starts.
pub(super) struct HistoryMailbox {
    jobs: mpsc::Receiver<HistoryJob>,
    lost: Arc<AtomicBool>,
}

pub(super) fn channel() -> (Recorder, HistoryMailbox) {
    let (jobs, received) = mpsc::channel(JOB_CAPACITY);
    let lost = Arc::new(AtomicBool::new(false));
    let recorder = Recorder {
        jobs,
        lost: lost.clone(),
    };
    let mailbox = HistoryMailbox {
        jobs: received,
        lost,
    };
    (recorder, mailbox)
}

impl Recorder {
    pub(super) fn record(&self, run: NewRun) {
        if self
            .jobs
            .try_send(HistoryJob::Record(Box::new(run)))
            .is_err()
        {
            self.lost.store(true, Ordering::SeqCst);
        }
    }

    /// False when the job did not fit, or the task is gone.
    pub(super) fn send(&self, job: HistoryJob) -> bool {
        self.jobs.try_send(job).is_ok()
    }
}

/// What the dispatcher knows of a run's entry when it accepts it.
pub(super) struct RunContext {
    connection: SavedConnection,
    database: Option<String>,
    /// The part of the script the entry holds.
    text: Range<usize>,
    /// What the entry keeps of the values.
    parameters: Vec<SavedParameter>,
    /// The values no message of the server may carry into the file.
    secrets: Vec<Parameter>,
}

impl RunContext {
    pub(super) fn new(
        id: ConnectionId,
        settings: &ConnectionSettings,
        script: &str,
        target: ExecuteTarget,
        plan: &[StatementSpan],
    ) -> Self {
        let database = match &settings.endpoint {
            Endpoint::Server(server) => {
                Some(server.database.clone()).filter(|name| !name.is_empty())
            }
            Endpoint::File(file) => file
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
        };
        let text = match target {
            ExecuteTarget::Current { .. } => plan.first().map_or(0..0, |span| span.start..span.end),
            ExecuteTarget::Selection { start, end } => trimmed(script, start..end),
            ExecuteTarget::All => trimmed(script, 0..script.len()),
        };
        Self {
            connection: SavedConnection {
                id,
                name: settings.name.clone(),
            },
            database,
            text,
            parameters: Vec::new(),
            secrets: Vec::new(),
        }
    }

    /// Adds the values of the names the entry's text holds.
    pub(super) fn with_parameters(
        mut self,
        parameters: &Parameters,
        script: &str,
        dialect: Dialect,
    ) -> Self {
        let Parameters::Values(values) = parameters else {
            return self;
        };
        let text = script.get(self.text.clone()).unwrap_or_default();
        let named: HashSet<&str> = split_statements(text, dialect)
            .iter()
            .flat_map(|statement| {
                let statement = statement.text(text);
                parameters_in(statement, dialect)
                    .into_iter()
                    .map(|marker| marker.name(statement))
            })
            .collect();
        let used = |value: &&Parameter| named.contains(value.name.as_str());
        self.parameters = values.iter().filter(used).map(Parameter::saved).collect();
        self.secrets = values
            .iter()
            .filter(used)
            .filter(|value| value.secret)
            .cloned()
            .collect();
        self
    }

    fn without_secrets(&self, message: String) -> String {
        match quotes_a_secret(&message, &self.secrets) {
            true => String::new(),
            false => message,
        }
    }
}

fn trimmed(script: &str, range: Range<usize>) -> Range<usize> {
    let text = script.get(range.clone()).unwrap_or_default();
    let start = range.start + (text.len() - text.trim_start().len());
    start..start + text.trim().len()
}

/// What the tab learns while a run goes on.
#[derive(Default)]
pub(super) struct RunTrace {
    /// The connection's database, or where a MySQL `USE` had moved the tab.
    database: Option<String>,
    started: Option<(i64, Instant)>,
    /// A run that sent nothing is not recorded.
    pub(super) sent: bool,
    /// Of the last statement that succeeded.
    pub(super) rows: Option<HistoryRows>,
    /// The database's message for the statement that failed.
    pub(super) message: String,
}

impl RunTrace {
    pub(super) fn start(moved_to: Option<&str>) -> Self {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        let ran_at_ms = since.map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        });
        Self {
            database: moved_to.map(str::to_owned),
            started: Some((ran_at_ms, Instant::now())),
            ..Self::default()
        }
    }

    /// The entry of a run that has ended, if it has one.
    pub(super) fn finish(
        self,
        context: &RunContext,
        script: &str,
        dialect: Dialect,
        statements: usize,
        status: &ExecutionStatus,
    ) -> Option<NewRun> {
        let (ran_at_ms, started) = self.started?;
        if !self.sent {
            return None;
        }
        let outcome = match status {
            ExecutionStatus::Completed => HistoryOutcome::Completed,
            ExecutionStatus::StoppedOnError { statement } => HistoryOutcome::Failed {
                statement: statement + 1,
                message: context.without_secrets(self.message),
            },
            ExecutionStatus::Aborted { statement, error } => HistoryOutcome::Failed {
                statement: statement + 1,
                message: context.without_secrets(error.message.clone()),
            },
            ExecutionStatus::Cancelled { statement } => HistoryOutcome::Cancelled {
                statement: statement + 1,
            },
        };
        let completed = outcome == HistoryOutcome::Completed;
        Some(NewRun {
            sql: script.get(context.text.clone())?.to_owned(),
            dialect,
            ran_at_ms,
            connection: context.connection.clone(),
            database: self.database.or_else(|| context.database.clone()),
            statements: u32::try_from(statements).unwrap_or(u32::MAX),
            elapsed: started.elapsed(),
            rows: self.rows.filter(|_| completed && statements == 1),
            outcome,
            parameters: context.parameters.clone(),
        })
    }
}

struct HistoryTask {
    store: HistoryStore,
    config: Arc<ConnectionStore>,
    events: Sender<Event>,
    /// The `[history] keep` last read, for when the file cannot be.
    keeping: bool,
}

/// Ends when every sender is dropped, after every job they had sent.
pub(super) async fn run_history(
    mailbox: HistoryMailbox,
    store: HistoryStore,
    config: Arc<ConnectionStore>,
    events: Sender<Event>,
) {
    let HistoryMailbox { mut jobs, lost } = mailbox;
    let mut task = HistoryTask {
        store,
        config,
        events,
        keeping: true,
    };
    let mut held = None;
    loop {
        let job = match held.take() {
            Some(job) => job,
            None => match jobs.recv().await {
                Some(job) => job,
                None => break,
            },
        };
        if lost.swap(false, Ordering::SeqCst) {
            task.store.mark_lost();
        }
        match job {
            // @NOTE: the runs already waiting are written in the same transaction.
            HistoryJob::Record(run) => {
                let mut runs = vec![*run];
                while let Ok(job) = jobs.try_recv() {
                    match job {
                        HistoryJob::Record(run) => runs.push(*run),
                        other => {
                            held = Some(other);
                            break;
                        }
                    }
                }
                task.record(runs).await;
            }
            job => task.run(job).await,
        }
    }
    task.store.close().await;
}

impl HistoryTask {
    async fn record(&mut self, runs: Vec<NewRun>) {
        // @NOTE: read before each write, so another copy or a hand edit stops it at once.
        self.keeping = self.config.keeps_history().unwrap_or(self.keeping);
        if !self.keeping {
            return;
        }
        // @NOTE: the reason only; SQLite's messages never hold the bound values.
        if let Err(error) = self.store.record(runs).await {
            eprintln!("the history was not saved: {error}");
        }
    }

    async fn run(&mut self, job: HistoryJob) {
        let event = match job {
            HistoryJob::Record(run) => return self.record(vec![*run]).await,
            HistoryJob::Rename { renamed, new } => {
                if let Err(error) = self.store.rename(&renamed, &new).await {
                    eprintln!("the history kept the old connection name: {error}");
                }
                return;
            }
            HistoryJob::Search { request, query } => match self.store.search(&query).await {
                Ok(page) => Event::HistoryLoaded { request, page },
                Err(error) => failed(request, &error),
            },
            HistoryJob::Delete { request, id } => answer(request, self.store.delete(id).await),
            HistoryJob::Clear { request } => answer(request, self.store.clear().await),
            HistoryJob::Count { request, retention } => {
                match self.store.count_over(retention).await {
                    Ok(entries) => Event::HistoryOverLimits { request, entries },
                    Err(error) => failed(request, &error),
                }
            }
            HistoryJob::Retain {
                request,
                retention,
                trim,
                saved,
            } => {
                self.store.retain(retention);
                let trimmed = match trim {
                    true => self.store.trim().await,
                    false => Ok(()),
                };
                answer(request, saved.and(trimmed))
            }
            HistoryJob::SetKeeping { request, enabled } => {
                answer(request, self.set_keeping(enabled).await)
            }
        };
        self.events.send(event).await.ok();
    }

    /// The setting is written first: when only the deletion fails, the history is off.
    async fn set_keeping(&mut self, enabled: bool) -> Result<(), CoreError> {
        let config = self.config.clone();
        tokio::task::spawn_blocking(move || config.set_history_keep(enabled))
            .await
            .map_err(|error| {
                CoreError::Internal(format!("saving the setting failed: {error}"))
            })??;
        self.keeping = enabled;
        if enabled || !self.store.has_directory() {
            return Ok(());
        }
        self.store.clear().await
    }
}

fn answer(request: RequestId, outcome: Result<(), CoreError>) -> Event {
    match outcome {
        Ok(()) => Event::RequestCompleted { request },
        Err(error) => failed(request, &error),
    }
}

fn failed(request: RequestId, error: &CoreError) -> Event {
    Event::RequestFailed {
        request,
        error: error_info(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> NewRun {
        NewRun {
            sql: "select 1".to_owned(),
            dialect: Dialect::Postgres,
            ran_at_ms: 0,
            connection: SavedConnection {
                id: ConnectionId(1),
                name: "shop".to_owned(),
            },
            database: None,
            statements: 1,
            elapsed: std::time::Duration::ZERO,
            rows: None,
            outcome: HistoryOutcome::Completed,
            parameters: Vec::new(),
        }
    }

    #[test]
    fn a_full_channel_loses_the_run_and_remembers_it() {
        let (recorder, mailbox) = channel();

        for _ in 0..JOB_CAPACITY {
            recorder.record(run());
        }
        assert!(!mailbox.lost.load(Ordering::SeqCst));
        recorder.record(run());

        assert!(mailbox.lost.load(Ordering::SeqCst));
    }

    #[test]
    fn a_sqlite_run_names_the_file_and_trims_the_selection() {
        let file = dbased_commands::FileEndpoint {
            path: std::path::PathBuf::from("data").join("local.sqlite"),
            read_only: false,
        };
        let settings = ConnectionSettings::new("local", Endpoint::File(file));
        let script = "  select 1;  ";
        let target = ExecuteTarget::Selection {
            start: 0,
            end: script.len(),
        };

        let context = RunContext::new(ConnectionId(1), &settings, script, target, &[]);

        assert_eq!(context.database.as_deref(), Some("local.sqlite"));
        assert_eq!(&script[context.text], "select 1;");
    }
}
