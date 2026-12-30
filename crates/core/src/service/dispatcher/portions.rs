//! `LoadMore` and the release of a result, which may end a pause (docs/PROJECT.md 26.1).

use dbased_commands::CoreSentence;
use dbased_commands::{ConnectionState, LimitKey, Limits, RequestId, ResultId, TabId};
use tokio_util::sync::CancellationToken;

use super::Dispatcher;
use crate::service::tab::{MoreJob, TabMessage};
use crate::{CoreError, Portion, SessionLimits};

/// The portion of a run; the tab decides which statement may stay open.
pub(super) fn portion(limits: &Limits, tab_rows: Option<u64>) -> Portion {
    Portion {
        rows: tab_rows.unwrap_or_else(|| limits.get(LimitKey::RowsPerQuery)),
        keep_open: false,
        pause: limits.pause_time(),
    }
}

impl Dispatcher {
    pub(super) fn set_portion_rows(&mut self, tab: TabId, rows: Option<u64>) {
        let Some(handle) = self.tabs.get_mut(&tab) else {
            return;
        };
        let within = |rows| Limits::default().with(LimitKey::RowsPerQuery, rows);
        handle.portion_rows = rows.map(|rows| within(rows).get(LimitKey::RowsPerQuery));
    }

    pub(super) async fn load_more(
        &mut self,
        request: RequestId,
        tab: TabId,
        result: ResultId,
        rows: Option<u64>,
    ) {
        if let Err(error) = self.try_load_more(request, tab, result, rows) {
            self.fail(request, &error).await;
        }
    }

    fn try_load_more(
        &mut self,
        request: RequestId,
        tab: TabId,
        result: ResultId,
        rows: Option<u64>,
    ) -> Result<(), CoreError> {
        let handle = self.tabs.get(&tab).ok_or(CoreError::UnknownTab)?;
        let entry = self
            .connections
            .get(&handle.connection)
            .ok_or(CoreError::UnknownConnection)?;
        let driver = entry.open_driver()?;
        if entry.state != ConnectionState::Connected {
            return Err(CoreError::Connection(
                CoreSentence::NotOpen.english().to_owned(),
            ));
        }
        let mode = handle.mode.unwrap_or(entry.settings.transaction_mode);
        let token = CancellationToken::new();
        let cancel_wait = self.limits.cancel_wait();
        handle.running.begin(request, token.clone(), cancel_wait)?;
        let job = MoreJob {
            mode,
            request,
            result,
            rows: rows.unwrap_or_else(|| portion(&self.limits, handle.portion_rows).rows),
            token,
            limits: SessionLimits::from(&self.limits),
            pause: self.limits.pause_time(),
            idle: self.limits.idle_time(),
        };
        let message = TabMessage::LoadMore { job, driver };
        if handle.messages.send(message).is_err() {
            handle.running.finish();
            return Err(CoreError::Internal("the tab stopped".into()));
        }
        Ok(())
    }

    pub(super) fn release_result(&mut self, result: ResultId) {
        let Some(tab) = self.results.release(result) else {
            return;
        };
        if let Some(handle) = self.tabs.get(&tab) {
            handle.messages.send(TabMessage::Released { result }).ok();
        }
    }
}
