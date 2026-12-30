//! One actor per open tab. It owns the tab's session, opened lazily on the first run, and runs
//! one execution at a time (docs/PROJECT.md 9.1, 11.2).

use dbased_commands::CoreSentence;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use async_channel::Sender;
use dbased_commands::{
    ConnectionId, DatabaseError, DatabaseKind, ErrorInfo, Event, ExecuteTarget, ExecutionStatus,
    HistoryRows, Parameters, RequestId, ResultId, ResultOutcome, ResultStatus, SessionResetReason,
    SessionState, StatementSpan, TabId, TransactionInfo, TransactionMode,
};
use dbased_sql::{
    Dialect, RunScope, SchemaChangeTracker, SearchPathChange, SearchPathTracker, SessionTrace,
    ValueRefusal, is_clearly_read_only, statements_in, value_refusal,
};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

mod collector;
mod portions;
mod statement;
mod transaction;
mod upkeep;

use self::collector::Collector;
use self::portions::Paused;
use self::statement::{Driven, OpenStatement};
pub(super) use self::transaction::EndJob;
use self::transaction::Waiting;
use self::upkeep::{LastUse, Next, after_sending};
use super::error_info::{database_error, error_info};
use super::history_task::{Recorder, RunContext, RunTrace};
use super::results::ResultStore;
use crate::browse::EditDialect;
use crate::driver::CancelPatience;
use crate::{
    CloseReason, CoreError, Driver, Portion, Session, SessionContext, SessionHealth, SessionLimits,
    StatementOutcome, StatementStatus, UserSql,
};

const SINK_CAPACITY: usize = 1_024;
const BATCH_LIMIT: usize = 1_024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Shared exception 1 of docs/PROJECT.md 11.2: the request that is running (or about to run) on
/// a tab, with its cancel token. `Cancel` is served from it because the actor is busy inside
/// `execute` and a queued message would arrive too late.
#[derive(Clone, Default)]
pub(super) struct RunningSlot {
    running: Arc<Mutex<Option<(RequestId, CancellationToken)>>>,
    patience: CancelPatience,
}

impl RunningSlot {
    // @NOTE: the slot is a plain `Option`, so a poisoned lock holds no broken invariant.
    fn lock(&self) -> MutexGuard<'_, Option<(RequestId, CancellationToken)>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Claimed by the dispatcher when the execute is accepted, so a second one is rejected
    /// even before the actor picks the first up.
    pub(super) fn begin(
        &self,
        request: RequestId,
        token: CancellationToken,
        cancel_wait: Duration,
    ) -> Result<(), CoreError> {
        let mut running = self.lock();
        if running.is_some() {
            return Err(CoreError::TabBusy);
        }
        self.patience.renew(cancel_wait);
        *running = Some((request, token));
        Ok(())
    }

    pub(super) fn finish(&self) {
        *self.lock() = None;
    }

    /// A no-op when `request` is not the running one.
    pub(super) fn cancel(&self, request: RequestId) {
        if let Some((running, token)) = &*self.lock()
            && *running == request
        {
            token.cancel();
        }
    }

    /// A no-op unless `request` is running and was already cancelled.
    pub(super) fn give_up(&self, request: RequestId) {
        if let Some((running, token)) = &*self.lock()
            && *running == request
            && token.is_cancelled()
        {
            self.patience.give_up();
        }
    }

    pub(super) fn patience(&self) -> CancelPatience {
        self.patience.clone()
    }

    /// Empties the slot and returns the request it held.
    pub(super) fn take(&self) -> Option<RequestId> {
        self.lock().take().map(|(request, _)| request)
    }

    pub(super) fn cancel_current(&self) {
        if let Some((_, token)) = &*self.lock() {
            token.cancel();
        }
    }
}

/// An accepted execute, waiting for its connection or for the tab actor.
pub(super) struct PendingExecute {
    pub(super) request: RequestId,
    pub(super) tab: TabId,
    pub(super) script: String,
    /// Planned by the dispatcher before the slot is claimed (11.2 step 1).
    pub(super) plan: Vec<StatementSpan>,
    pub(super) dialect: Dialect,
    pub(super) token: CancellationToken,
    pub(super) context: RunContext,
    /// The values of the run, kept with each result for a later run of it.
    pub(super) parameters: Arc<Parameters>,
    /// The result caps in force when the run was asked for.
    pub(super) limits: SessionLimits,
    /// The portion of each statement; the last one of the script may stay open (26.1).
    pub(super) portion: Portion,
    pub(super) mode: TransactionMode,
    /// How long the session may stay open unused after this.
    pub(super) idle: Option<Duration>,
    /// How many waiting statements the user agreed this run may save by itself.
    pub(super) allowed_commit: Option<u32>,
}

/// An accepted `LoadMore`.
pub(super) struct MoreJob {
    pub(super) request: RequestId,
    pub(super) result: ResultId,
    pub(super) rows: u64,
    pub(super) token: CancellationToken,
    pub(super) limits: SessionLimits,
    pub(super) pause: Duration,
    pub(super) idle: Option<Duration>,
    pub(super) mode: TransactionMode,
}

impl PendingExecute {
    fn next(&self) -> Next {
        let mut texts = self
            .plan
            .iter()
            .filter_map(|span| self.script.get(span.start..span.end));
        let reads_the_one_before = texts.clone().next().is_some_and(|first| {
            value_refusal(first, self.dialect) == Some(ValueRefusal::ReadsStatementBefore)
        });
        Next {
            only_reads: texts.all(|text| is_clearly_read_only(text, self.dialect)),
            reads_the_one_before,
        }
    }

    /// A request cancelled before its first statement ran ends like one cancelled at
    /// statement 0: `ExecutionStarted`, then `ExecutionFinished(Cancelled)` with no results.
    // @NOTE: the ordering guarantee of 11.1 stays intact and the UI needs no extra case.
    pub(super) fn cancelled_events(&self) -> [Event; 2] {
        let statement = self.plan.first().map_or(0, |span| span.index);
        [
            Event::ExecutionStarted {
                request: self.request,
                tab: self.tab,
                statements: self.plan.clone(),
            },
            Event::ExecutionFinished {
                request: self.request,
                status: ExecutionStatus::Cancelled { statement },
            },
        ]
    }
}

pub(super) enum TabMessage {
    Execute {
        job: PendingExecute,
        driver: Arc<dyn Driver>,
    },
    LoadMore {
        job: MoreJob,
        driver: Arc<dyn Driver>,
    },
    EndTransaction {
        job: EndJob,
    },
    /// The UI let go of a result.
    Released {
        result: ResultId,
    },
    /// Raised by the actor itself.
    PauseExpired,
    /// Likewise: the session holds nothing and was not used for a while.
    IdleExpired,
    /// Answers what the tab's session holds, once the running statement is over.
    ReadContext {
        /// The asker's cancel, which cancels the drain of a paused statement too.
        stop: CancellationToken,
        done: oneshot::Sender<Result<SessionContext, CoreError>>,
    },
    /// Closes the session and keeps the tab. The dispatcher cancels a running statement first.
    ReleaseSession {
        done: oneshot::Sender<()>,
    },
    /// Same, then releases the tab's results, emits `TabClosed` and ends the actor.
    Close {
        done: oneshot::Sender<()>,
    },
}

pub(super) struct TabHandle {
    pub(super) connection: ConnectionId,
    pub(super) messages: mpsc::UnboundedSender<TabMessage>,
    pub(super) running: RunningSlot,
    /// Tells this actor apart from an earlier one that served the same `TabId`.
    pub(super) generation: u64,
    /// The tab's own transaction mode; `None` follows its connection.
    pub(super) mode: Option<TransactionMode>,
    /// Taken by the next run.
    pub(super) allowed_commit: Option<u32>,
    /// The tab's own portion; `None` follows `rows_per_query`.
    pub(super) portion_rows: Option<u64>,
}

/// The handle and the actor's run future; the dispatcher owns the task so it sees a panic.
pub(super) fn new_tab(
    tab: TabId,
    generation: u64,
    connection: ConnectionId,
    events: Sender<Event>,
    results: ResultStore,
    history: Option<Recorder>,
) -> (TabHandle, impl Future<Output = ()> + Send + 'static) {
    let (messages, mailbox) = mpsc::unbounded_channel();
    let running = RunningSlot::default();
    let actor = TabActor {
        tab,
        generation,
        events,
        results,
        running: running.clone(),
        session: None,
        state: SessionState::NotOpen,
        connection,
        schema_changes: SchemaChangeTracker::default(),
        schema_may_have_changed: false,
        search_paths: SearchPathTracker::default(),
        search_path_change: None,
        history,
        current_database: None,
        edit_dialect: None,
        driver: None,
        trace: RunTrace::default(),
        paused: None,
        continuable: HashMap::new(),
        waiting: None,
        reported_transaction: None,
        dialect: Dialect::Postgres,
        trace_left: SessionTrace::Nothing,
        last_use: LastUse::now(),
        idle_limit: None,
    };
    let handle = TabHandle {
        connection,
        messages,
        running,
        generation,
        mode: None,
        allowed_commit: None,
        portion_rows: None,
    };
    (handle, actor.run(mailbox))
}

pub(super) fn dialect_of(kind: DatabaseKind) -> Dialect {
    match kind {
        DatabaseKind::Postgres => Dialect::Postgres,
        DatabaseKind::MySql => Dialect::MySql,
        DatabaseKind::Sqlite => Dialect::Sqlite,
    }
}

struct TabActor {
    tab: TabId,
    generation: u64,
    events: Sender<Event>,
    results: ResultStore,
    running: RunningSlot,
    session: Option<Box<dyn Session>>,
    state: SessionState,
    connection: ConnectionId,
    schema_changes: SchemaChangeTracker,
    /// Set while an execution runs; reported once when it ends (docs/PROJECT.md 4.2).
    schema_may_have_changed: bool,
    search_paths: SearchPathTracker,
    /// A change of search path not reported yet (15.3).
    search_path_change: Option<SearchPathChange>,
    /// `None` when nothing is recorded.
    history: Option<Recorder>,
    /// Where a MySQL `USE` moved the session.
    current_database: Option<String>,
    /// The SQL forms of the driver that ran last, for copying its results.
    edit_dialect: Option<&'static dyn EditDialect>,
    /// That driver, to name the tables of its results later.
    driver: Option<Weak<dyn Driver>>,
    /// What the running execution leaves for the history.
    trace: RunTrace,
    /// The statement kept open, which owns the session meanwhile.
    paused: Option<Paused>,
    /// The results with more rows, and what runs them again.
    continuable: HashMap<ResultId, ResultKind>,
    /// The open transaction, and what was last said about it.
    waiting: Option<Waiting>,
    reported_transaction: Option<TransactionInfo>,
    /// Of the session, set by each run.
    dialect: Dialect,
    /// The most any statement left in the session.
    trace_left: SessionTrace,
    last_use: LastUse,
    idle_limit: Option<Duration>,
}

impl TabActor {
    async fn run(mut self, mut mailbox: mpsc::UnboundedReceiver<TabMessage>) {
        let mut backlog = VecDeque::new();
        loop {
            let message = match backlog.pop_front() {
                Some(message) => message,
                None => match self.next_message(&mut mailbox).await {
                    Some(message) => message,
                    None => break,
                },
            };
            match message {
                TabMessage::Execute { job, driver } => self.execute(job, driver).await,
                TabMessage::LoadMore { job, driver } => self.continue_result(job, driver).await,
                TabMessage::EndTransaction { job } => self.end_transaction(job).await,
                TabMessage::Released { result } => {
                    self.continuable.remove(&result);
                    if self.is_paused_on(result) {
                        let never = CancellationToken::new();
                        self.end_pause_listening(never, &mut mailbox, &mut backlog)
                            .await;
                    }
                }
                TabMessage::PauseExpired => {
                    let never = CancellationToken::new();
                    self.end_pause_listening(never, &mut mailbox, &mut backlog)
                        .await;
                }
                TabMessage::IdleExpired => self.release_session().await,
                TabMessage::ReadContext { stop, done } => {
                    // @NOTE: whoever gave up before this was reached ends no pause.
                    if stop.is_cancelled() {
                        continue;
                    }
                    self.end_pause_listening(stop, &mut mailbox, &mut backlog)
                        .await;
                    done.send(self.read_context().await).ok();
                }
                TabMessage::ReleaseSession { done } => {
                    self.release_session().await;
                    done.send(()).ok();
                }
                TabMessage::Close { done } => {
                    self.release_session().await;
                    self.results.release_tab(self.tab, self.generation);
                    emit(&self.events, Event::TabClosed { tab: self.tab }).await;
                    done.send(()).ok();
                    return;
                }
            }
            self.last_use = LastUse::now();
        }
        // @NOTE: the dispatcher is gone without a Close; the session is still closed.
        self.release_session().await;
        self.results.release_tab(self.tab, self.generation);
    }

    fn owner(&self) -> (TabId, u64) {
        (self.tab, self.generation)
    }

    async fn set_state(&mut self, state: SessionState) {
        self.follow_transaction(state).await;
        if self.state == state {
            self.report_transaction().await;
            return;
        }
        self.state = state;
        emit(
            &self.events,
            Event::SessionStateChanged {
                tab: self.tab,
                state,
            },
        )
        .await;
        self.report_transaction().await;
    }

    /// Always calls `close()`: a dropped session would only be cancelled lazily (3.2.4).
    async fn release_session(&mut self) {
        // @NOTE: the transaction goes with the session, so there is nothing to drain for.
        let cancel_at_once = CancellationToken::new();
        cancel_at_once.cancel();
        self.end_pause(cancel_at_once).await;
        if let Some(session) = self.session.take() {
            session.close().await;
        }
        self.forget_session_facts();
        self.set_state(SessionState::NotOpen).await;
    }

    /// What the trackers learned belongs to the session that ran the statements.
    fn forget_session_facts(&mut self) {
        self.schema_changes.session_ended();
        self.search_paths.session_ended();
        // @NOTE: a new session is on the connection's default path, so nothing is left to read.
        self.search_path_change = None;
        self.current_database = None;
        self.trace_left = SessionTrace::Nothing;
    }

    /// Sends the path a session is on once its statements may have moved it.
    async fn report_search_path(&mut self) {
        // @NOTE: an aborted transaction refuses every query; the `ROLLBACK` reports it. A
        // paused statement holds the session; the end of the pause reports it.
        if self.state == SessionState::TransactionAborted || self.paused.is_some() {
            return;
        }
        let Some(change) = self.search_path_change.take() else {
            return;
        };
        let schemas = match change {
            SearchPathChange::Use(database) => {
                self.current_database = Some(database.clone());
                Some(vec![database])
            }
            SearchPathChange::Reread => self.read_search_path().await,
        };
        let Some(schemas) = schemas else { return };
        let tab = self.tab;
        emit(&self.events, Event::SearchPathChanged { tab, schemas }).await;
    }

    async fn read_search_path(&mut self) -> Option<Vec<String>> {
        let mut session = self.session.take()?;
        match session.search_path().await {
            Ok(schemas) => {
                self.session = Some(session);
                schemas
            }
            Err(error) => {
                self.discard_session(session, &error).await;
                None
            }
        }
    }

    async fn read_context(&mut self) -> Result<SessionContext, CoreError> {
        // @NOTE: an aborted transaction refuses the queries that would tell.
        if self.state == SessionState::TransactionAborted {
            return Err(CoreError::Unsupported(
                CoreSentence::TransactionFailed.english(),
            ));
        }
        // @NOTE: a session with nothing set reads like a new one.
        self.check_session(&CancellationToken::new(), Next::CONTEXT)
            .await?;
        let Some(mut session) = self.session.take() else {
            return Ok(SessionContext::default());
        };
        match session.session_context().await {
            Err(error) if !matches!(error, CoreError::Database(_)) => {
                self.discard_session(session, &error).await;
                Err(error)
            }
            answer => {
                self.session = Some(session);
                answer
            }
        }
    }

    /// A statement whose way to the server is gone fails for that reason, not for what the
    /// driver saw of it: its socket closing (docs/PROJECT.md 28.6).
    fn explain_loss(&self, error: CoreError) -> CoreError {
        let by_the_way = matches!(
            error,
            CoreError::Connection(_)
                | CoreError::Protocol(_)
                | CoreError::Tls(_)
                | CoreError::SessionClosed(_)
        );
        let driver = self.driver.as_ref().and_then(Weak::upgrade);
        let lost = driver
            .filter(|_| by_the_way)
            .and_then(|driver| driver.lost());
        lost.unwrap_or(error)
    }

    /// After a session-level error the protocol state is unknown, so it is not reused.
    async fn discard_session(&mut self, session: Box<dyn Session>, error: &CoreError) {
        session.close().await;
        self.forget_session_facts();
        let reason = match error {
            CoreError::SessionClosed(reason) => reset_reason(*reason),
            _ => SessionResetReason::ConnectionError,
        };
        self.set_state(SessionState::Reset { reason }).await;
    }

    async fn execute(&mut self, job: PendingExecute, driver: Arc<dyn Driver>) {
        let request = job.request;
        self.idle_limit = job.idle;
        let checked = self.check_session(&job.token, job.next()).await;
        self.edit_dialect = driver.edit_dialect();
        self.driver = Some(Arc::downgrade(&driver));
        self.dialect = job.dialect;
        let terminal = match self.prepare(&job, driver.as_ref(), checked).await {
            Ok(()) => {
                self.trace = RunTrace::start(self.current_database.as_deref());
                let status = self.run_plan(&job).await;
                // @NOTE: sent before the terminal event, so a search after it finds the run.
                self.record(&job, &status);
                if std::mem::take(&mut self.schema_may_have_changed) {
                    let connection = self.connection;
                    emit(&self.events, Event::MetadataInvalidated { connection }).await;
                }
                self.report_search_path().await;
                Event::ExecutionFinished { request, status }
            }
            Err(error) => Event::RequestFailed {
                request,
                error: error_info(&error),
            },
        };
        // @NOTE: cleared before the terminal event so the UI can run again as soon as it sees it.
        self.running.finish();
        emit(&self.events, terminal).await;
    }

    async fn continue_result(&mut self, job: MoreJob, driver: Arc<dyn Driver>) {
        let request = job.request;
        let terminal = match self.load_more(&job, driver.as_ref()).await {
            Ok(()) => Event::RequestCompleted { request },
            Err(error) => Event::RequestFailed {
                request,
                error: error_info(&error),
            },
        };
        self.report_search_path().await;
        self.running.finish();
        emit(&self.events, terminal).await;
    }

    /// Copies the text of an ended run for the history; it never waits.
    fn record(&mut self, job: &PendingExecute, status: &ExecutionStatus) {
        let trace = std::mem::take(&mut self.trace);
        let Some(history) = &self.history else { return };
        let statements = job.plan.len();
        let run = trace.finish(&job.context, &job.script, job.dialect, statements, status);
        if let Some(run) = run {
            history.record(run);
        }
    }

    /// Everything that can still end the request with `RequestFailed`.
    async fn prepare(
        &mut self,
        job: &PendingExecute,
        driver: &dyn Driver,
        checked: Result<bool, CoreError>,
    ) -> Result<(), CoreError> {
        let replaced = checked?;
        self.check_unasked_commit(job)?;
        // @NOTE: a cancelled request opens no session (it may sit behind a ReleaseSession);
        // `run_plan` then reports it cancelled before statement 0.
        if !job.token.is_cancelled() {
            tokio::select! {
                () = job.token.cancelled() => {}
                opened = self.ensure_session(driver) => opened?,
            }
        }
        if replaced && self.session.is_some() {
            self.report_replaced().await;
        }
        emit(
            &self.events,
            Event::ExecutionStarted {
                request: job.request,
                tab: self.tab,
                statements: job.plan.clone(),
            },
        )
        .await;
        if let Some(session) = self.session.as_mut() {
            session.set_limits(job.limits.within(driver.session_limits()));
        }
        Ok(())
    }

    async fn ensure_session(&mut self, driver: &dyn Driver) -> Result<(), CoreError> {
        if self.session.is_some() {
            return Ok(());
        }
        let mut session = driver.open_session().await?;
        session.set_cancel_patience(self.running.patience());
        self.session = Some(session);
        self.set_state(SessionState::Open).await;
        Ok(())
    }

    async fn run_plan(&mut self, job: &PendingExecute) -> ExecutionStatus {
        let last = job.plan.len().saturating_sub(1);
        for (position, span) in job.plan.iter().copied().enumerate() {
            if job.token.is_cancelled() {
                return ExecutionStatus::Cancelled {
                    statement: span.index,
                };
            }
            // @NOTE: the session is opened once, in `prepare`. A session closed mid-script ends
            // the script, so the next statement never runs on a fresh one.
            let outcome = self.run_statement(job, span, position < last).await;
            match outcome {
                Ok(None) => {}
                Ok(Some(status)) => return status,
                Err(error) => return aborted(span.index, &error),
            }
        }
        ExecutionStatus::Completed
    }

    /// `Ok(Some(status))` stops the script. `Err` is a session-level failure.
    async fn run_statement(
        &mut self,
        job: &PendingExecute,
        span: StatementSpan,
        more_follow: bool,
    ) -> Result<Option<ExecutionStatus>, CoreError> {
        let result = ResultId {
            request: job.request,
            statement: span.index,
        };
        let text = job.script.get(span.start..span.end).ok_or_else(|| {
            CoreError::Internal("a planned statement is outside the script".to_owned())
        })?;
        let dialect = job.dialect;
        let sql = UserSql::for_run(text, dialect, &job.parameters)?;
        let may_pause = !more_follow
            && !job.portion.pause.is_zero()
            && dialect != Dialect::Sqlite
            && is_clearly_read_only(text, dialect);
        if may_pause {
            // @NOTE: read while the session is still free.
            self.report_search_path().await;
        }
        let session = self
            .session
            .take()
            .ok_or_else(|| CoreError::Internal("the tab has no session".to_owned()))?;
        let session = self
            .open_transaction_for(session, text, dialect, job.mode)
            .await?;

        let collector = Collector::new(
            self.events.clone(),
            self.results.clone(),
            self.owner(),
            result,
            ResultKind {
                kind: kind_of(job.dialect),
                dialect: self.edit_dialect,
                statement: Arc::from(text),
                parameters: Arc::clone(&job.parameters),
                driver: self.driver.clone(),
            },
        );
        self.trace.sent = true;
        let portion = Portion {
            keep_open: may_pause,
            ..job.portion
        };
        let token = job.token.clone();
        let open = OpenStatement::new(session, sql, portion, token, collector);
        let (mut collector, session, executed) = match open.drive().await {
            Driven::Paused(open) => {
                self.observe(text, dialect, true);
                self.count_statement(text, dialect, job.mode, None);
                self.report_transaction().await;
                self.pause(open, job.portion.pause).await;
                return Ok(None);
            }
            Driven::Ended {
                collector,
                session,
                executed,
            } => (collector, session, executed),
        };

        // @NOTE: whatever came of the statement, it was sent, so it may have taken effect.
        let succeeded = matches!(
            &executed,
            Ok(outcome) if matches!(
                outcome.status,
                StatementStatus::Completed
                    | StatementStatus::Truncated
                    | StatementStatus::MoreRows
            )
        );
        self.observe(text, dialect, succeeded);
        match executed {
            Ok(outcome) => {
                self.count_statement(text, dialect, job.mode, Some(&outcome));
                collector.ensure_started().await;
                self.finish_statement(session, collector, span, outcome, more_follow)
                    .await
            }
            Err(error) => {
                let error = after_sending(self.explain_loss(error));
                self.abort_statement(session, collector, &error).await;
                Err(error)
            }
        }
    }

    fn observe(&mut self, text: &str, dialect: Dialect, succeeded: bool) {
        self.leave_trace(text, dialect);
        if self.schema_changes.observe(text, dialect, succeeded) {
            self.schema_may_have_changed = true;
        }
        if let Some(change) = self.search_paths.observe(text, dialect, succeeded) {
            self.search_path_change = Some(change);
        }
    }

    async fn finish_statement(
        &mut self,
        session: Box<dyn Session>,
        collector: Collector,
        span: StatementSpan,
        outcome: StatementOutcome,
        more_follow: bool,
    ) -> Result<Option<ExecutionStatus>, CoreError> {
        if outcome.extra_statements_discarded {
            // @NOTE: only the splitter builds statements, so this is a splitter bug.
            let error = CoreError::Internal("a statement carried more than one statement".into());
            emit(
                &self.events,
                Event::Error {
                    error: error_info(&error),
                },
            )
            .await;
        }
        collector.report_failure().await;
        self.trace_outcome(&outcome, collector.has_columns);
        if outcome.status == StatementStatus::MoreRows {
            self.continuable
                .insert(collector.result, collector.kind.clone());
        }
        emit(
            &self.events,
            Event::ResultFinished {
                result: collector.result,
                outcome: result_outcome(&outcome),
            },
        )
        .await;

        let closed = self.keep_or_close(session, outcome.session).await;

        let stop = match outcome.status {
            StatementStatus::Completed | StatementStatus::Truncated | StatementStatus::MoreRows => {
                closed
                    .filter(|_| more_follow)
                    .map(|reason| aborted(span.index, &CoreError::SessionClosed(reason)))
            }
            StatementStatus::Failed => Some(ExecutionStatus::StoppedOnError {
                statement: span.index,
            }),
            StatementStatus::Cancelled => Some(ExecutionStatus::Cancelled {
                statement: span.index,
            }),
        };
        Ok(stop)
    }

    /// Takes the session back after a statement, or closes it when the statement ended it.
    async fn keep_or_close(
        &mut self,
        session: Box<dyn Session>,
        health: SessionHealth,
    ) -> Option<CloseReason> {
        let state = match health {
            SessionHealth::Healthy => SessionState::Open,
            SessionHealth::InTransaction => SessionState::InTransaction,
            SessionHealth::TransactionAborted => SessionState::TransactionAborted,
            SessionHealth::Closed(reason) => {
                session.close().await;
                self.forget_session_facts();
                let reason_shown = reset_reason(reason);
                self.set_state(SessionState::Reset {
                    reason: reason_shown,
                })
                .await;
                return Some(reason);
            }
        };
        self.session = Some(session);
        self.set_state(state).await;
        None
    }

    /// Rows as the result tab says them, and the message of a failure.
    fn trace_outcome(&mut self, outcome: &StatementOutcome, has_columns: bool) {
        // @NOTE: the history has no way to say "or more", so a portion records no count.
        self.trace.rows = if outcome.status == StatementStatus::MoreRows {
            None
        } else if has_columns {
            Some(HistoryRows::Returned(outcome.rows_received))
        } else {
            outcome.rows_affected.map(HistoryRows::Affected)
        };
        if let Some(error) = &outcome.server_error {
            self.trace.message = error.message.clone();
        }
    }

    async fn abort_statement(
        &mut self,
        session: Box<dyn Session>,
        mut collector: Collector,
        error: &CoreError,
    ) {
        // @NOTE: a failed statement still gets its ResultStarted and a ResultFinished that
        // carries the error (11.1), exactly like a statement the server rejected.
        collector.ensure_started().await;
        collector.report_failure().await;
        let outcome = ResultOutcome {
            status: ResultStatus::Failed,
            rows_received: collector.buffered,
            rows_affected: None,
            partial: true,
            error: Some(failure_detail(error)),
            failure: failure_of(error),
            cancel_error: None,
            transaction_rolled_back: false,
        };
        emit(
            &self.events,
            Event::ResultFinished {
                result: collector.result,
                outcome,
            },
        )
        .await;
        self.discard_session(session, error).await;
    }
}

/// The result outcome only has a database-shaped error; a session-level failure has no SQLSTATE.
fn failure_detail(error: &CoreError) -> DatabaseError {
    match error {
        CoreError::Database(info) => database_error(info),
        other => DatabaseError {
            sqlstate: String::new(),
            message: other.to_string(),
            detail: None,
            hint: None,
            position: None,
        },
    }
}

/// What the UI translates; the server's own errors are shown as sent.
fn failure_of(error: &CoreError) -> Option<Box<ErrorInfo>> {
    let from_server = matches!(error, CoreError::Database(_));
    (!from_server).then(|| Box::new(error_info(error)))
}

fn aborted(statement: u32, error: &CoreError) -> ExecutionStatus {
    ExecutionStatus::Aborted {
        statement,
        error: error_info(error),
    }
}

fn reset_reason(reason: CloseReason) -> SessionResetReason {
    match reason {
        CloseReason::DrainTimeout => SessionResetReason::DrainTimeout,
        CloseReason::HealthCheckFailed => SessionResetReason::HealthCheckFailed,
        CloseReason::FutureDropped => SessionResetReason::FutureDropped,
        CloseReason::ConnectionError | CloseReason::ClosedByCaller => {
            SessionResetReason::ConnectionError
        }
    }
}

fn result_outcome(outcome: &StatementOutcome) -> ResultOutcome {
    let status = match outcome.status {
        StatementStatus::Completed => ResultStatus::Completed,
        StatementStatus::Failed => ResultStatus::Failed,
        StatementStatus::Cancelled => ResultStatus::Cancelled,
        StatementStatus::Truncated => ResultStatus::Truncated,
        StatementStatus::MoreRows => ResultStatus::MoreRows,
    };
    ResultOutcome {
        status,
        rows_received: outcome.rows_received,
        rows_affected: outcome.rows_affected,
        partial: outcome.partial,
        error: outcome.server_error.as_ref().map(database_error),
        cancel_error: outcome.cancel_error.clone(),
        failure: None,
        transaction_rolled_back: outcome.transaction_rolled_back,
    }
}

/// Which statements one `Execute` runs, as spans into the script. The raw script never reaches
/// a driver: only one `Statement` text at a time becomes `UserSql` (docs/PROJECT.md 11.2).
pub(super) fn plan_statements(
    script: &str,
    target: ExecuteTarget,
    dialect: Dialect,
) -> Result<Vec<StatementSpan>, CoreError> {
    let scope = match target {
        ExecuteTarget::All => RunScope::All,
        ExecuteTarget::Current { cursor } => RunScope::Current { cursor },
        ExecuteTarget::Selection { start, end } => RunScope::Selection { start, end },
    };
    let spans = statements_in(script, scope, dialect)
        .ok_or_else(|| CoreError::Configuration(CoreSentence::BadSelection.english().into()))?;
    if spans.is_empty() {
        return Err(CoreError::EmptyScript);
    }
    let planned = spans
        .into_iter()
        .zip(0u32..)
        .map(|(span, index)| StatementSpan {
            index,
            start: span.start,
            end: span.end,
        })
        .collect();
    Ok(planned)
}

/// The database a result comes from.
#[derive(Clone)]
struct ResultKind {
    statement: Arc<str>,
    /// The values the statement ran with.
    parameters: Arc<Parameters>,
    driver: Option<Weak<dyn Driver>>,
    kind: DatabaseKind,
    dialect: Option<&'static dyn EditDialect>,
}

fn kind_of(dialect: Dialect) -> DatabaseKind {
    match dialect {
        Dialect::Postgres => DatabaseKind::Postgres,
        Dialect::MySql => DatabaseKind::MySql,
        Dialect::Sqlite => DatabaseKind::Sqlite,
    }
}

// @NOTE: a free function because the actor holds a non-Sync session, so `&TabActor` cannot cross
// an await. A closed event channel means the UI is gone; the shutdown path handles the rest.
async fn emit(events: &Sender<Event>, event: Event) {
    events.send(event).await.ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_implicit_rollback_reaches_the_result_outcome() {
        let outcome = StatementOutcome {
            status: StatementStatus::Cancelled,
            rows_received: 0,
            rows_affected: None,
            partial: true,
            server_error: None,
            cancel_error: None,
            extra_statements_discarded: false,
            transaction_rolled_back: true,
            session: SessionHealth::Healthy,
        };

        assert!(result_outcome(&outcome).transaction_rolled_back);
    }
}
