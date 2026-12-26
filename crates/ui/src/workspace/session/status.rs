//! What the status bar and the notices say about the session.

use dbased_commands::LimitKey;
use dbased_commands::{SavedTabId, SessionNotice};
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use gpui_component::{ActiveTheme as _, h_flex, tooltip::Tooltip};

use crate::{icons::with_hint, state::SaveFailure, workspace::Workspace};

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
            return Some(tr!("session.not_saving", reason = failure_text(reason)));
        }
        let oversized = self
            .editors
            .iter()
            .find(|panel| panel.read(cx).is_oversized())?;
        let title = self.tab_title(oversized.read(cx).saved_tab(), cx);
        let limit = self.state.read(cx).limits.get(LimitKey::SavedTabMb);
        Some(tr!("session.too_large", title = title, limit = limit))
    }

    /// Good news, so it is told apart from the errors and in no alarming color.
    pub(in crate::workspace) fn render_recovered(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let message = SharedString::from(self.recovered_message(cx)?);
        let full_message = message.clone();
        let note = h_flex()
            .id("session-recovered")
            .debug_selector(|| "session-recovered".to_string())
            .min_w_0()
            .gap_2()
            .text_color(cx.theme().foreground)
            .tooltip(move |window, cx| {
                let message = full_message.clone();
                Tooltip::element(move |_, _| div().max_w(px(640.0)).child(message.clone()))
                    .build(window, cx)
            })
            .child(div().min_w_0().truncate().child(message))
            .child(with_hint(
                "dismiss-recovered",
                crate::i18n::text("common.dismiss"),
                div().cursor_pointer().child("×"),
            ))
            .on_click(cx.listener(|workspace, _, _, cx| {
                workspace.session.recovered.clear();
                cx.notify();
            }));
        Some(note.into_any_element())
    }

    /// The open tabs that were recovered, named as they are now.
    pub fn recovered_message(&self, cx: &Context<Self>) -> Option<String> {
        let state = self.state.read(cx);
        let messages: Vec<String> = self
            .session
            .recovered
            .iter()
            .filter_map(|saved| state.tabs.iter().find(|tab| tab.saved == *saved))
            .map(|tab| tr!("session.recovered", title = tab.title))
            .collect();
        (!messages.is_empty()).then(|| messages.join(" "))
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
        let list_lost = notices
            .iter()
            .any(|notice| matches!(notice, SessionNotice::ListUnreadable { .. }));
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
                    // @NOTE: after an unreadable list every text returns this way, and that
                    // notice already says so.
                    if !list_lost {
                        self.session.recovered.push(*tab);
                    }
                    continue;
                }
                SessionNotice::NotSaving { problem } => {
                    let failure = SaveFailure::Storage(*problem);
                    self.session.tracker.fail_from_the_start(failure);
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

pub(super) fn failure_text(failure: SaveFailure) -> String {
    match failure {
        SaveFailure::Storage(problem) => crate::i18n::storage_problem(problem),
        SaveFailure::CoreNotResponding => tr!("core.not_responding"),
        SaveFailure::CoreUnavailable => tr!("core.unavailable"),
        SaveFailure::Internal => tr!("session.problem.internal"),
    }
}
