//! The last save before the window closes (docs/PROJECT.md 18.3).

use std::time::Duration;

use dbased_commands::{Command, RequestId};
use gpui::{Context, Task, Window};

use super::{saved_texts, status::failure_text};
use crate::{
    discard_alert,
    state::{SaveFailure, SendFailure},
    workspace::Workspace,
};

/// How long quitting waits for the last save.
const LAST_SAVE_WAIT: Duration = Duration::from_secs(1);

pub(super) struct Quitting {
    request: RequestId,
    _give_up: Task<()>,
}

impl Workspace {
    /// How many open tabs would lose their text if the window closed now.
    pub(in crate::workspace) fn texts_lost_by_quitting(&self, cx: &Context<Self>) -> usize {
        if !self.session.started {
            return 0;
        }
        let saving = self.session.tracker.saving();
        self.editors
            .iter()
            .filter(|panel| {
                let panel = panel.read(cx);
                panel.is_oversized() || (!saving && !panel.tab_text(cx).is_blank())
            })
            .count()
    }

    pub(in crate::workspace) fn is_saving_to_quit(&self) -> bool {
        self.session.quitting.is_some()
    }

    /// Sends the last save. True when there is nothing to wait for, so the window may close
    /// at once; otherwise it closes by itself when the save is answered, or after a second.
    pub(in crate::workspace) fn save_before_closing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.session.started {
            return true;
        }
        self.session.sending = None;
        self.session.timer = None;
        let layout = self.session_layout(window, cx);
        let Some(plan) = self.session.tracker.last_plan(layout) else {
            return true;
        };
        let request = self.state.update(cx, |state, _| state.new_request());
        let texts = saved_texts(self.text_sources(&plan.texts, cx));
        let layout = Box::new(plan.layout.clone());
        self.session.tracker.started(request, plan);
        let command = Command::SaveSession {
            request,
            layout,
            texts,
        };
        match self.sink.send(command) {
            Ok(()) => {}
            Err(failure) => {
                let now = cx.background_executor().now();
                let reason = match failure {
                    SendFailure::Full => SaveFailure::CoreNotResponding,
                    SendFailure::Closed => SaveFailure::CoreUnavailable,
                };
                self.session.tracker.failed(request, reason, now);
                // @NOTE: the status bar says why nothing is saved.
                cx.notify();
                self.confirm_quitting_unsaved(window, cx);
                return false;
            }
        }
        let timer = cx.background_executor().timer(LAST_SAVE_WAIT);
        let give_up = cx.spawn_in(window, async move |this, cx| {
            timer.await;
            this.update_in(cx, |workspace, window, cx| {
                workspace.gave_up_waiting(window, cx);
            })
            .ok();
        });
        self.session.quitting = Some(Quitting {
            request,
            _give_up: give_up,
        });
        false
    }

    fn gave_up_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session.quitting = None;
        // @NOTE: the Core still writes what it was given before the program ends; only a disk
        // already known to fail is worth asking about.
        if self.session.tracker.failure().is_some() {
            self.confirm_quitting_unsaved(window, cx);
            return;
        }
        self.leave_window(window, cx);
    }

    pub(super) fn finish_quitting(
        &mut self,
        request: RequestId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let waited_for = self.session.quitting.as_ref().map(|quit| quit.request);
        if waited_for == Some(request) {
            self.leave_window(window, cx);
        }
    }

    pub(super) fn ask_after_failed_quit(
        &mut self,
        request: RequestId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let waited_for = self.session.quitting.as_ref().map(|quit| quit.request);
        if waited_for != Some(request) {
            return;
        }
        self.session.quitting = None;
        self.confirm_quitting_unsaved(window, cx);
    }

    /// The last save failed: closing now would lose what was typed since the last good one.
    fn confirm_quitting_unsaved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reason = self
            .session
            .tracker
            .failure()
            .map_or_else(String::new, failure_text);
        // @NOTE: this may run inside another dialog's answer, which would close this one.
        cx.defer_in(window, move |workspace, window, cx| {
            if workspace.asking_to_quit {
                return;
            }
            workspace.asking_to_quit = true;
            let asked = cx.weak_entity();
            discard_alert::confirm_then(
                crate::i18n::text("confirm.quit_title"),
                tr!("session.quit_unsaved", reason = reason),
                crate::i18n::text("session.quit_anyway"),
                {
                    let leaving = cx.weak_entity();
                    move |window, cx| {
                        leaving
                            .update(cx, |workspace, cx| workspace.leave_window(window, cx))
                            .ok();
                    }
                },
                move |cx| {
                    asked
                        .update(cx, |workspace, _| {
                            workspace.asking_to_quit = false;
                            workspace.forget_install();
                        })
                        .ok();
                },
                window,
                cx,
            );
        });
    }
}
