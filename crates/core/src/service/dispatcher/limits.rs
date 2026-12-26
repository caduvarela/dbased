//! `SetLimits` in the dispatcher (docs/PROJECT.md Part 24): the Core keeps the values in force
//! and is the one writer of `[limits]`.

use std::sync::Arc;

use dbased_commands::{LimitKey, RequestId};

use super::{Dispatcher, blocking, terminal_event};

impl Dispatcher {
    /// The values apply even when the file refuses them, as the UI has applied them too.
    pub(super) async fn set_limits(&mut self, request: RequestId, changes: Vec<(LimitKey, u64)>) {
        for (key, value) in &changes {
            self.limits.set(*key, *value);
        }
        let in_force: Vec<_> = changes
            .iter()
            .map(|(key, _)| (*key, self.limits.get(*key)))
            .collect();
        let store = Arc::clone(&self.store);
        let outcome = blocking(move || store.save_limits(&in_force)).await;
        self.emit(terminal_event(request, outcome)).await;
    }
}
