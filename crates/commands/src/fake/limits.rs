//! The fake keeps the limits in memory and applies the ones it imitates.

use super::{FakeCore, failed};
use crate::{ErrorKind, Event, LimitKey, Limits, RequestId};

impl FakeCore {
    /// The values in force, for tests.
    pub fn limits(&self) -> Limits {
        self.limits
    }

    pub(super) fn count_history_over(&self, request: RequestId, limits: Limits) -> Vec<Event> {
        let entries = self.history_over(&limits);
        vec![Event::HistoryOverLimits { request, entries }]
    }

    pub(super) fn set_limits(
        &mut self,
        request: RequestId,
        changes: &[(LimitKey, u64)],
    ) -> Vec<Event> {
        for (key, value) in changes {
            self.limits.set(*key, *value);
            if *key == LimitKey::CopyMb {
                self.copy_limit_bytes = self.limits.copy_bytes();
            }
        }
        self.trim_history();
        if self.settings.refuses {
            let message = "cannot write config";
            return vec![failed(request, ErrorKind::Storage, message)];
        }
        vec![Event::RequestCompleted { request }]
    }
}
