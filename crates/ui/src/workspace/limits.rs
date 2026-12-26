//! Changing the limits (docs/PROJECT.md Part 24): they apply at once and the Core writes
//! them. A history limit that would delete entries is asked about first.

use dbased_commands::{LimitKey, Limits, RequestId};
use gpui::{Context, Window};

use super::Workspace;
use crate::discard_alert;

impl Workspace {
    pub fn limits(&self, cx: &gpui::App) -> Limits {
        self.state.read(cx).limits
    }

    /// The value in force for a key whose value in the file could not be used.
    pub fn limit_correction(&self, key: LimitKey) -> Option<u64> {
        let found = self.limit_corrections.iter().find(|one| one.key == key);
        found.map(|one| one.in_force)
    }

    pub fn change_limits(&mut self, changes: Vec<(LimitKey, u64)>, cx: &mut Context<Self>) {
        if changes.is_empty() {
            return;
        }
        let current = self.limits(cx);
        let wanted = with_changes(current, &changes);
        if !wanted.lowers_history(&current) {
            self.apply_limits(changes, cx);
            return;
        }
        let (request, command) = self
            .state
            .update(cx, |state, _| state.count_history_over(wanted));
        self.limits_awaiting_count.push((request, changes));
        self.dispatch(vec![command], cx);
    }

    pub(super) fn history_over_limits(
        &mut self,
        request: RequestId,
        entries: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state
            .update(cx, |state, _| state.end_history_count(request));
        let waiting = &mut self.limits_awaiting_count;
        let Some(at) = waiting.iter().position(|(one, _)| *one == request) else {
            return;
        };
        let (_, changes) = waiting.remove(at);
        if entries == 0 {
            self.apply_limits(changes, cx);
            return;
        }
        let workspace = cx.entity();
        discard_alert::confirm(
            crate::i18n::text("limits.delete_history_title"),
            tr_count!("limits.delete_history", entries),
            crate::i18n::text("limits.delete_history_ok"),
            move |_, cx| {
                let changes = changes.clone();
                workspace.update(cx, |workspace, cx| {
                    workspace.apply_limits(changes, cx);
                });
            },
            window,
            cx,
        );
    }

    fn apply_limits(&mut self, changes: Vec<(LimitKey, u64)>, cx: &mut Context<Self>) {
        let limits = with_changes(self.limits(cx), &changes);
        self.limit_corrections
            .retain(|one| changes.iter().all(|(key, _)| *key != one.key));
        self.session.tracker.set_limits(limits);
        let command = self.state.update(cx, |state, cx| {
            state.limits = limits;
            cx.notify();
            state.save_limits(changes)
        });
        self.dispatch(vec![command], cx);
        cx.notify();
    }
}

fn with_changes(limits: Limits, changes: &[(LimitKey, u64)]) -> Limits {
    changes
        .iter()
        .fold(limits, |limits, (key, value)| limits.with(*key, *value))
}
