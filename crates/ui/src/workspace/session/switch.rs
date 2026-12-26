//! The setting that turns saving on or off (docs/PROJECT.md 18.6).

use dbased_commands::Command;
use gpui::{Context, Window};

use crate::{client, discard_alert, workspace::Workspace};

impl Workspace {
    pub fn session_saving(&self) -> bool {
        self.session.tracker.saving()
    }

    /// The setting's switch. Turning it off deletes files, so it says so first.
    pub fn ask_to_set_session_saving(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if enabled {
            self.set_session_saving(true, window, cx);
            return;
        }
        let workspace = cx.entity();
        discard_alert::confirm(
            crate::i18n::text("session.turn_off_title"),
            tr!("session.turn_off_explanation"),
            crate::i18n::text("session.turn_off_ok"),
            move |window, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.set_session_saving(false, window, cx);
                });
            },
            window,
            cx,
        );
    }

    fn set_session_saving(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let request = self.state.update(cx, |state, _| state.new_request());
        let now = cx.background_executor().now();
        self.session.started = true;
        self.session.sending = None;
        self.session.tracker.set_saving(enabled, now);
        self.session.switching = Some((request, enabled));
        let commands = vec![Command::SetSessionSaving { request, enabled }];
        client::dispatch(&self.sink, &self.state, commands, cx);
        self.schedule_save(window, cx);
        cx.notify();
    }

    pub(super) fn saving_switch_failed(
        &mut self,
        enabled: bool,
        error: String,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        // @NOTE: a failed switch off leaves the files, so saving goes on.
        self.session.tracker.set_saving(!enabled, now);
        self.state.update(cx, |state, cx| {
            state.notice = Some(tr!("settings.not_saved", error = error));
            cx.notify();
        });
    }
}
