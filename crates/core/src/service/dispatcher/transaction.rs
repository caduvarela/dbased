//! A tab's transaction mode and the commands on its transaction (docs/PROJECT.md Part 27).

use dbased_commands::{RequestId, TabId, TransactionEnd, TransactionMode};
use tokio_util::sync::CancellationToken;

use super::Dispatcher;
use crate::CoreError;
use crate::service::tab::{EndJob, TabMessage};

impl Dispatcher {
    pub(super) async fn set_transaction_mode(&mut self, tab: TabId, mode: Option<TransactionMode>) {
        match self.tabs.get_mut(&tab) {
            Some(handle) => handle.mode = mode,
            None => self.report(&CoreError::UnknownTab).await,
        }
    }

    pub(super) async fn allow_implicit_commit(&mut self, tab: TabId, statements: u32) {
        match self.tabs.get_mut(&tab) {
            Some(handle) => handle.allowed_commit = Some(statements),
            None => self.report(&CoreError::UnknownTab).await,
        }
    }

    pub(super) async fn end_transaction(
        &mut self,
        request: RequestId,
        tab: TabId,
        end: TransactionEnd,
    ) {
        if let Err(error) = self.try_end_transaction(request, tab, end) {
            self.fail(request, &error).await;
        }
    }

    /// The tab answers whether anything is open: only it knows its session.
    fn try_end_transaction(
        &self,
        request: RequestId,
        tab: TabId,
        end: TransactionEnd,
    ) -> Result<(), CoreError> {
        let handle = self.tabs.get(&tab).ok_or(CoreError::UnknownTab)?;
        let token = CancellationToken::new();
        let cancel_wait = self.limits.cancel_wait();
        handle.running.begin(request, token.clone(), cancel_wait)?;
        let job = EndJob {
            request,
            end,
            token,
        };
        let message = TabMessage::EndTransaction { job };
        if handle.messages.send(message).is_err() {
            handle.running.finish();
            return Err(CoreError::Internal("the tab stopped".into()));
        }
        Ok(())
    }
}
