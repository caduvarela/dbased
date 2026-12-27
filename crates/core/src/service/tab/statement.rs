//! A statement being run: the driver's future and the collector of its rows, driven together
//! until it ends or pauses (docs/PROJECT.md 26.1).

use std::pin::Pin;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{Collector, SINK_CAPACITY};
use crate::user_sql::execute_typed;
use crate::{
    CoreError, Portion, Resume, RowSink, RowSinkMessage, Session, StatementOutcome, UserSql,
};

type Executed = (Box<dyn Session>, Result<StatementOutcome, CoreError>);

/// Owns the session until the statement ends, which is what keeps it open while paused.
pub(super) struct OpenStatement {
    statement: Pin<Box<dyn Future<Output = Executed> + Send>>,
    receiver: mpsc::Receiver<RowSinkMessage>,
    resume: mpsc::UnboundedSender<Resume>,
    pub(super) collector: Collector,
}

pub(super) enum Driven {
    Paused(OpenStatement),
    Ended {
        collector: Collector,
        session: Box<dyn Session>,
        executed: Result<StatementOutcome, CoreError>,
    },
}

impl OpenStatement {
    pub(super) fn new(
        mut session: Box<dyn Session>,
        sql: UserSql,
        portion: Portion,
        token: CancellationToken,
        collector: Collector,
    ) -> Self {
        let (sink, receiver, resume) = RowSink::portioned(SINK_CAPACITY, portion);
        let statement = Box::pin(async move {
            let executed = execute_typed(session.as_mut(), sql, sink, token).await;
            (session, executed)
        });
        Self {
            statement,
            receiver,
            resume,
            collector,
        }
    }

    pub(super) fn resume(&self, resume: Resume) {
        // @NOTE: the receiver lives as long as the statement does.
        self.resume.send(resume).ok();
    }

    /// Runs until the statement ends or pauses. A paused statement is not polled, so nothing
    /// more is read from the server.
    pub(super) async fn drive(mut self) -> Driven {
        // @NOTE: join, never select, on the execute future: it runs to its terminal result (3.2).
        let ended = {
            let collecting = self.collector.run(&mut self.receiver);
            tokio::pin!(collecting);
            tokio::select! {
                executed = &mut self.statement => {
                    collecting.await;
                    Some(executed)
                }
                paused = &mut collecting => match paused {
                    true => None,
                    false => Some(self.statement.as_mut().await),
                },
            }
        };
        match ended {
            None => Driven::Paused(self),
            Some((session, executed)) => Driven::Ended {
                collector: self.collector,
                session,
                executed,
            },
        }
    }
}
