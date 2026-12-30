//! A scripted `Session`: the statement text picks the behavior, like the fake Core of 11.4.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use dbased_commands::{ColumnMeta, Value};
use tokio_util::sync::CancellationToken;

use crate::driver::CancelPatience;
use crate::{
    CancelHandle, Canceller, CloseReason, ControlReport, CoreError, DatabaseErrorInfo, RowSink,
    RowSinkMessage, Session, SessionHealth, SessionId, StatementOutcome, StatementStatus,
    TransactionControl, UserSql,
};

#[derive(Default)]
pub(super) struct SessionLog {
    pub(super) executed: Mutex<Vec<String>>,
    /// How many values each executed statement was sent with.
    pub(super) values_sent: Mutex<Vec<usize>>,
    pub(super) order: Mutex<Vec<&'static str>>,
    pub(super) opens: AtomicUsize,
    pub(super) exports: AtomicUsize,
    pub(super) closes: AtomicUsize,
    pub(super) started: AtomicUsize,
    pub(super) slow_rows_sent: AtomicBool,
    pub(super) search_path_reads: AtomicUsize,
    pub(super) controls: Mutex<Vec<TransactionControl>>,
    pub(super) inside_transaction: AtomicBool,
    pub(super) patience: Mutex<CancelPatience>,
    /// The next question whether the session is alive finds it gone.
    pub(super) gone: AtomicBool,
    pub(super) questions: AtomicUsize,
}

impl SessionLog {
    fn health(&self) -> SessionHealth {
        let inside = self.inside_transaction.load(Ordering::SeqCst);
        SessionHealth::Healthy.within_transaction(inside)
    }

    fn ran(&self, part: &str) -> bool {
        let executed = self.executed.lock().unwrap();
        executed.iter().any(|text| text.contains(part))
    }
}

pub(super) struct ScriptedSession {
    pub(super) log: Arc<SessionLog>,
}

struct NoCancel;

#[async_trait]
impl Canceller for NoCancel {
    async fn cancel_backend(&self, _backend: SessionId) -> Result<(), CoreError> {
        Ok(())
    }
}

fn outcome(status: StatementStatus, rows: u64) -> StatementOutcome {
    StatementOutcome {
        status,
        rows_received: rows,
        rows_affected: None,
        partial: false,
        server_error: None,
        cancel_error: None,
        extra_statements_discarded: false,
        transaction_rolled_back: false,
        session: SessionHealth::Healthy,
    }
}

fn column() -> Vec<ColumnMeta> {
    vec![ColumnMeta {
        name: "n".into(),
        type_name: "int8".into(),
        nullable: Some(false),
    }]
}

async fn stream_rows(sink: &RowSink, count: u64) {
    sink.send(RowSinkMessage::Columns(column())).await.unwrap();
    for number in 0..count {
        let row = vec![Value::Int(i64::try_from(number).unwrap())];
        sink.send(RowSinkMessage::Row(row)).await.unwrap();
    }
}

async fn finish(sink: &RowSink, result: StatementOutcome) -> Result<StatementOutcome, CoreError> {
    sink.send(RowSinkMessage::Outcome(result.clone()))
        .await
        .unwrap();
    Ok(result)
}

#[async_trait]
impl Session for ScriptedSession {
    fn session_id(&self) -> SessionId {
        SessionId(1)
    }

    fn cancel_handle(&self) -> CancelHandle {
        CancelHandle::new(SessionId(1), Arc::new(NoCancel))
    }

    fn set_cancel_patience(&mut self, patience: CancelPatience) {
        *self.log.patience.lock().unwrap() = patience;
    }

    async fn is_alive(&mut self) -> bool {
        self.log.questions.fetch_add(1, Ordering::SeqCst);
        let gone = self.log.gone.swap(false, Ordering::SeqCst);
        if gone {
            self.log.inside_transaction.store(false, Ordering::SeqCst);
        }
        !gone
    }

    async fn execute(
        &mut self,
        sql: UserSql,
        sink: RowSink,
        token: CancellationToken,
    ) -> Result<StatementOutcome, CoreError> {
        let text = sql.as_str().to_owned();
        self.log.executed.lock().unwrap().push(text.clone());
        let values = sql.bound().map_or(0, |bound| bound.values.len());
        self.log.values_sent.lock().unwrap().push(values);
        self.log.started.fetch_add(1, Ordering::SeqCst);
        let mut words = text.split_whitespace();
        let command = words.next().unwrap_or("");
        let argument: u64 = words.next().and_then(|word| word.parse().ok()).unwrap_or(1);

        let result = match command {
            "rows" => {
                stream_rows(&sink, argument).await;
                outcome(StatementStatus::Completed, argument)
            }
            "truncate" => {
                stream_rows(&sink, argument).await;
                let mut truncated = outcome(StatementStatus::Truncated, argument);
                truncated.partial = true;
                truncated
            }
            // Fails at this position of the text that was sent.
            "at" => {
                let mut failed = outcome(StatementStatus::Failed, 0);
                let mut error = DatabaseErrorInfo::new("42000", "not here");
                error.position = u32::try_from(argument).ok();
                failed.server_error = Some(error);
                failed
            }
            "affect" => {
                sink.send(RowSinkMessage::Columns(Vec::new()))
                    .await
                    .unwrap();
                let mut done = outcome(StatementStatus::Completed, 0);
                done.rows_affected = Some(argument);
                done
            }
            "fail" => {
                sink.send(RowSinkMessage::Columns(Vec::new()))
                    .await
                    .unwrap();
                let mut failed = outcome(StatementStatus::Failed, 0);
                failed.server_error = Some(DatabaseErrorInfo {
                    sqlstate: "42601".into(),
                    message: "syntax error".into(),
                    detail: None,
                    hint: None,
                    position: Some(argument.try_into().unwrap()),
                });
                failed
            }
            "sleep" => {
                sink.send(RowSinkMessage::Columns(column())).await.unwrap();
                token.cancelled().await;
                let mut cancelled = outcome(StatementStatus::Cancelled, 0);
                cancelled.partial = true;
                cancelled
            }
            // Answers a cancel only by the user giving up on it.
            "stubborn" => {
                sink.send(RowSinkMessage::Columns(column())).await.unwrap();
                token.cancelled().await;
                let patience = self.log.patience.lock().unwrap().clone();
                patience.given_up().await;
                let mut given_up = outcome(StatementStatus::Cancelled, 0);
                given_up.partial = true;
                given_up.session = SessionHealth::Closed(CloseReason::HealthCheckFailed);
                given_up
            }
            "slow" => {
                sink.send(RowSinkMessage::Columns(column())).await.unwrap();
                for number in 0..argument {
                    let row = vec![Value::Int(i64::try_from(number).unwrap())];
                    sink.send(RowSinkMessage::Row(row)).await.unwrap();
                    tokio::time::sleep(Duration::from_millis(120)).await;
                }
                self.log.slow_rows_sent.store(true, Ordering::SeqCst);
                outcome(StatementStatus::Completed, argument)
            }
            "panic" => panic!("scripted panic in a session"),
            "paced" => {
                sink.send(RowSinkMessage::Columns(column())).await.unwrap();
                let mut sent = 0;
                for number in 0..argument {
                    if token.is_cancelled() {
                        let mut cancelled = outcome(StatementStatus::Cancelled, sent);
                        cancelled.partial = true;
                        return finish(&sink, cancelled).await;
                    }
                    let row = vec![Value::Int(i64::try_from(number).unwrap())];
                    sink.send(RowSinkMessage::Row(row)).await.unwrap();
                    sent += 1;
                    tokio::time::sleep(Duration::from_millis(30)).await;
                }
                outcome(StatementStatus::Completed, sent)
            }
            "mixed" => {
                let columns = ["id", "note"].map(|name| ColumnMeta {
                    name: name.into(),
                    type_name: "text".into(),
                    nullable: None,
                });
                sink.send(RowSinkMessage::Columns(columns.to_vec()))
                    .await
                    .unwrap();
                let rows = [
                    vec![Value::Int(1), Value::Text("a,b".into())],
                    vec![Value::Int(2), Value::Null],
                    vec![Value::Int(3), Value::Text("line\nbreak \"q\"".into())],
                    vec![Value::Int(4), Value::Text(String::new())],
                ];
                for row in rows {
                    sink.send(RowSinkMessage::Row(row)).await.unwrap();
                }
                outcome(StatementStatus::Completed, 4)
            }
            "failafter" => {
                stream_rows(&sink, argument).await;
                let mut failed = outcome(StatementStatus::Failed, argument);
                failed.server_error = Some(DatabaseErrorInfo {
                    sqlstate: "22012".into(),
                    message: "division by zero".into(),
                    detail: None,
                    hint: None,
                    position: None,
                });
                failed
            }
            "dead" => return Err(CoreError::SessionClosed(CloseReason::ConnectionError)),
            "deadrows" => {
                stream_rows(&sink, 2).await;
                return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
            }
            "closed" => {
                stream_rows(&sink, 1).await;
                let mut closed = outcome(StatementStatus::Completed, 1);
                closed.session = SessionHealth::Closed(CloseReason::DrainTimeout);
                closed
            }
            "begin" => {
                sink.send(RowSinkMessage::Columns(Vec::new()))
                    .await
                    .unwrap();
                let mut begun = outcome(StatementStatus::Completed, 0);
                begun.session = SessionHealth::InTransaction;
                begun
            }
            "aborted" => {
                sink.send(RowSinkMessage::Columns(Vec::new()))
                    .await
                    .unwrap();
                let mut failed = outcome(StatementStatus::Failed, 0);
                failed.session = SessionHealth::TransactionAborted;
                failed
            }
            "extra" => {
                stream_rows(&sink, 1).await;
                let mut extra = outcome(StatementStatus::Completed, 1);
                extra.extra_statements_discarded = true;
                extra
            }
            _ => {
                stream_rows(&sink, 1).await;
                outcome(StatementStatus::Completed, 1)
            }
        };
        let mut result = result;
        if result.session == SessionHealth::Healthy {
            result.session = self.log.health();
        }
        finish(&sink, result).await
    }

    /// A `Commit` fails after a `refuse_commit` ran and loses the session after a
    /// `lose_commit`.
    async fn control(&mut self, control: TransactionControl) -> Result<ControlReport, CoreError> {
        self.log.controls.lock().unwrap().push(control);
        let commits = control == TransactionControl::Commit;
        if commits && self.log.ran("lose_commit") {
            return Err(CoreError::SessionClosed(CloseReason::ConnectionError));
        }
        let refused = commits && self.log.ran("refuse_commit");
        if !refused {
            let begins = control == TransactionControl::Begin;
            self.log.inside_transaction.store(begins, Ordering::SeqCst);
        }
        let error = refused.then(|| DatabaseErrorInfo {
            sqlstate: "23503".into(),
            message: "a constraint is violated".into(),
            detail: None,
            hint: None,
            position: None,
        });
        Ok(ControlReport {
            session: self.log.health(),
            error,
        })
    }

    /// Answers `read1`, `read2`, ... so a test can tell how often it was asked.
    async fn search_path(&mut self) -> Result<Option<Vec<String>>, CoreError> {
        let reads = self.log.search_path_reads.fetch_add(1, Ordering::SeqCst) + 1;
        let lost = self
            .log
            .executed
            .lock()
            .unwrap()
            .iter()
            .any(|text| text.contains("lose_path"));
        if lost {
            return Err(CoreError::SessionClosed(CloseReason::HealthCheckFailed));
        }
        Ok(Some(vec![format!("read{reads}")]))
    }

    async fn health_check(&mut self) -> Result<SessionHealth, CoreError> {
        Ok(self.log.health())
    }

    async fn close(self: Box<Self>) {
        self.log.order.lock().unwrap().push("session_close");
        self.log.closes.fetch_add(1, Ordering::SeqCst);
    }
}
