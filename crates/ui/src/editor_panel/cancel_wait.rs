//! The line under the toolbar while a server is slow to answer a cancel: what the app waits
//! for, and the way to give up. It is away from Cancel, so that a double click does not reach
//! it.

use std::time::Duration;

use dbased_commands::RequestId;
use gpui::{
    Context, Div, InteractiveElement as _, ParentElement as _, SharedString, Styled as _, Task, div,
};
use gpui_component::{ActiveTheme as _, Sizable as _, button::Button, h_flex, spinner::Spinner};

use super::EditorPanel;
use crate::{client, state::Activity, toolbar};

/// A cancel answered within this is not worth a word.
pub(crate) const QUIET_CANCEL: Duration = Duration::from_secs(1);

/// The cancel the panel has seen, and whether it has been waited for long enough to say so.
pub(super) struct SlowCancel {
    request: RequestId,
    shown: bool,
    _wake: Task<()>,
}

impl EditorPanel {
    fn cancelling(&self, cx: &Context<Self>) -> Option<RequestId> {
        match self.state.read(cx).tabs.get(self.tab)?.activity {
            Activity::Cancelling(request) => Some(request),
            _ => None,
        }
    }

    /// Starts the wait of a new cancel and forgets one that was answered.
    pub(super) fn follow_cancel(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.cancelling(cx) else {
            self.slow_cancel = None;
            return;
        };
        let followed = self.slow_cancel.as_ref().map(|slow| slow.request);
        if followed == Some(request) {
            return;
        }
        let timer = cx.background_executor().timer(QUIET_CANCEL);
        let wake = cx.spawn(async move |panel, cx| {
            timer.await;
            panel
                .update(cx, |panel, cx| {
                    if let Some(slow) = panel.slow_cancel.as_mut() {
                        slow.shown = true;
                        cx.notify();
                    }
                })
                .ok();
        });
        self.slow_cancel = Some(SlowCancel {
            request,
            shown: false,
            _wake: wake,
        });
    }

    fn give_up_cancel(&mut self, cx: &mut Context<Self>) {
        let tab = self.tab;
        let commands = self.state.update(cx, |state, _| state.give_up_cancel(tab));
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    pub(super) fn render_cancel_wait(&self, cx: &mut Context<Self>) -> Option<Div> {
        let slow = self.slow_cancel.as_ref().filter(|slow| slow.shown)?;
        if self.cancelling(cx) != Some(slow.request) {
            return None;
        }
        let in_transaction = self
            .state
            .read(cx)
            .tabs
            .get(self.tab)?
            .transaction
            .is_some();
        let mut text = crate::i18n::text("cancel_wait.waiting").to_string();
        if in_transaction {
            text = format!("{text} {}", crate::i18n::text("cancel_wait.loses_work"));
        }
        let give_up = Button::new(("cancel-give-up", self.tab.0))
            .label(crate::i18n::text("cancel_wait.give_up"))
            .small()
            .on_click(cx.listener(|panel, _, _, cx| panel.give_up_cancel(cx)));
        Some(
            h_flex()
                .flex_shrink_0()
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .bg(cx.theme().warning.opacity(0.1))
                .child(Spinner::new().xsmall())
                .child(
                    div()
                        .debug_selector(|| "cancel-wait".to_string())
                        .min_w_0()
                        .text_xs()
                        .child(SharedString::from(text)),
                )
                .child(toolbar::tagged("cancel-give-up", give_up)),
        )
    }
}
