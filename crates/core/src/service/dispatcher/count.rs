//! Exact counts in the dispatcher (docs/PROJECT.md 26.2).

use std::sync::Arc;

use dbased_commands::{ConnectionId, CountTarget, RequestId};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::{Completion, Dispatcher, ExportEntry, TaskRole};
use crate::service::count::{CountJob, StatementCount, countable_statement, run_count};
use crate::service::parameters::check_parameters;
use crate::service::tab::dialect_of;
use crate::{CoreError, Driver, UserSql};

struct PlannedCount {
    connection: ConnectionId,
    driver: Arc<dyn Driver>,
    job: CountJob,
    token: CancellationToken,
}

impl Dispatcher {
    pub(super) async fn count_rows(&mut self, request: RequestId, target: CountTarget) {
        match self.plan_count(request, target) {
            Ok(planned) => self.start_count(request, planned),
            Err(error) => self.fail(request, &error).await,
        }
    }

    pub(super) fn cancel_count(&mut self, request: RequestId) {
        if let Some(entry) = self.exports.get(&request) {
            entry.token.cancel();
        }
    }

    fn plan_count(
        &mut self,
        request: RequestId,
        target: CountTarget,
    ) -> Result<PlannedCount, CoreError> {
        if self.exports.contains_key(&request) {
            return Err(CoreError::Internal(
                "the count request id is already running".into(),
            ));
        }
        match target {
            CountTarget::Table { browse } => {
                let (connection, table, token) = self.browse_to_count(browse)?;
                Ok(PlannedCount {
                    connection,
                    driver: self.driver_of(connection)?,
                    job: CountJob::Table(table),
                    token,
                })
            }
            CountTarget::Statement {
                connection,
                tab,
                sql,
                parameters,
            } => {
                let entry = self
                    .connections
                    .get(&connection)
                    .ok_or(CoreError::UnknownConnection)?;
                let kind = entry.settings.kind();
                let statement = countable_statement(&sql, dialect_of(kind))?;
                check_parameters(&parameters, dialect_of(kind), [statement.as_str()])?;
                let statement =
                    UserSql::for_run(statement.as_str(), dialect_of(kind), &parameters)?;
                let driver = entry.open_driver()?;
                let token = CancellationToken::new();
                let context = tab
                    .map(|tab| self.ask_context(tab, connection, &token))
                    .transpose()?;
                let job = CountJob::Statement(StatementCount {
                    statement,
                    kind,
                    context,
                });
                Ok(PlannedCount {
                    connection,
                    driver,
                    job,
                    token,
                })
            }
        }
    }

    // @NOTE: a count is kept with the exports: both are jobs on their own connection that a
    // disconnect or shutdown must cancel and wait for.
    fn start_count(&mut self, request: RequestId, planned: PlannedCount) {
        let PlannedCount {
            connection,
            driver,
            job,
            token,
        } = planned;
        let (done, finished) = oneshot::channel();
        self.exports.insert(
            request,
            ExportEntry {
                connection,
                token: token.clone(),
                finished,
            },
        );
        let events = self.events.clone();
        self.spawn_task(TaskRole::Export(request), async move {
            let terminal = run_count(driver, request, job, token).await;
            events.send(terminal).await.ok();
            done.send(()).ok();
            Completion::ExportEnded { request }
        });
    }
}
