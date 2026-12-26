//! `SetLimits` in the dispatcher (docs/PROJECT.md Part 24): the Core keeps the values in force
//! and is the one writer of `[limits]`.

use std::sync::Arc;

use dbased_commands::{LimitGroup, LimitKey, Limits, RequestId};

use super::{Dispatcher, blocking, terminal_event};
use crate::history::Retention;
use crate::service::history_task::HistoryJob;

impl Dispatcher {
    pub(super) async fn count_history_over(&self, request: RequestId, limits: Limits) {
        let retention = Retention::from(&limits);
        let job = HistoryJob::Count { request, retention };
        self.send_to_history(request, job).await;
    }

    /// The values apply even when the file refuses them, as the UI has applied them too.
    pub(super) async fn set_limits(&mut self, request: RequestId, changes: Vec<(LimitKey, u64)>) {
        let before = self.limits;
        for (key, value) in &changes {
            self.limits.set(*key, *value);
        }
        let in_force: Vec<_> = changes
            .iter()
            .map(|(key, _)| (*key, self.limits.get(*key)))
            .collect();
        let store = Arc::clone(&self.store);
        let saved = blocking(move || store.save_limits(&in_force)).await;
        let of_history = |(key, _): &(LimitKey, u64)| key.spec().group == LimitGroup::History;
        if !changes.iter().any(of_history) {
            return self.emit(terminal_event(request, saved)).await;
        }
        let job = HistoryJob::Retain {
            request,
            retention: Retention::from(&self.limits),
            trim: self.limits.lowers_history(&before),
            saved,
        };
        self.send_to_history(request, job).await;
    }
}
