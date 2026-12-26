//! What the status bar and the notices say about the session.

use dbased_commands::{SavedTabId, SessionNotice};
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use gpui_component::{ActiveTheme as _, tooltip::Tooltip};

use crate::workspace::Workspace;

impl Workspace {
    /// Stays in the status bar for as long as typed SQL is not reaching the disk.
    pub(in crate::workspace) fn render_session_status(
        &self,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let message = SharedString::from(self.session_warning(cx)?);
        let full_message = message.clone();
        let status = div()
            .id("session-status")
            .debug_selector(|| "session-status".to_string())
            .min_w_0()
            .truncate()
            .text_color(cx.theme().warning)
            .tooltip(move |window, cx| {
                let message = full_message.clone();
                Tooltip::element(move |_, _| div().max_w(px(640.0)).child(message.clone()))
                    .build(window, cx)
            })
            .child(message);
        Some(status.into_any_element())
    }

    pub fn session_warning(&self, cx: &Context<Self>) -> Option<String> {
        if !self.session.tracker.saving() {
            return None;
        }
        if let Some(reason) = self.session.tracker.failure() {
            return Some(tr!("session.not_saving", reason = reason));
        }
        let oversized = self
            .editors
            .iter()
            .find(|panel| panel.read(cx).is_oversized())?;
        let title = self.tab_title(oversized.read(cx).saved_tab(), cx);
        Some(tr!("session.too_large", title = title))
    }

    fn tab_title(&self, saved: SavedTabId, cx: &Context<Self>) -> String {
        let state = self.state.read(cx);
        state
            .tabs
            .iter()
            .find(|tab| tab.saved == saved)
            .map_or_else(|| tr!("tab.untitled"), |tab| tab.title.clone())
    }

    /// Tells what of the last session did not come back as it was.
    pub(super) fn report_session(&mut self, notices: &[SessionNotice], cx: &mut Context<Self>) {
        let mut messages = Vec::new();
        for notice in notices {
            let message = match notice {
                SessionNotice::ListUnreadable { kept_as } => {
                    tr!("session.list_unreadable", path = kept_as.display())
                }
                SessionNotice::LeftUntouched { path } => {
                    tr!("session.left_untouched", path = path.display())
                }
                SessionNotice::TextUnreadable { tab, kept_as } => tr!(
                    "session.text_unreadable",
                    title = self.tab_title(*tab, cx),
                    path = kept_as.display()
                ),
                SessionNotice::TextMissing { tab } => {
                    tr!("session.text_missing", title = self.tab_title(*tab, cx))
                }
                SessionNotice::Recovered { tab } => {
                    tr!("session.recovered", title = self.tab_title(*tab, cx))
                }
                SessionNotice::NotSaving { reason } => {
                    self.session.tracker.fail_from_the_start(reason.clone());
                    continue;
                }
            };
            messages.push(message);
        }
        if messages.is_empty() {
            return;
        }
        self.state.update(cx, |state, cx| {
            let earlier = state.notice.take();
            let all: Vec<String> = earlier.into_iter().chain(messages).collect();
            state.notice = Some(all.join(" "));
            cx.notify();
        });
    }
}
