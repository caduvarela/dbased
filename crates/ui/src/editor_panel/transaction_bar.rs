//! A tab's transaction in its toolbar (docs/PROJECT.md Part 27): what is not saved, Commit and
//! Roll back, and the tab's mode.

use std::time::Instant;

use dbased_commands::{LimitKey, TransactionEnd, TransactionMode};
use gpui::{
    Action, AnyElement, Context, Div, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Task, div,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    spinner::Spinner,
    v_flex,
};

use super::EditorPanel;
use crate::{
    actions::{
        CancelExecution, CommitTransaction, RollbackTransaction, UseTransactionManual,
        UseTransactionOff, UseTransactionSmart,
    },
    icons::with_hint,
    state::{Activity, OpenTransaction},
    toolbar,
    transaction_texts::{mode_name, mode_summary, state_text},
};

/// Wakes the panel when the minutes it shows change.
pub(super) struct Clock {
    at: Instant,
    _wake: Task<()>,
}

impl EditorPanel {
    /// Keeps one timer for the next minute. A panel that is not drawn asks for none, so a
    /// hidden tab wakes nothing after the one already set.
    pub(super) fn follow_clock(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let next = self.transaction(cx).map(|open| open.next_minute(now));
        let Some(at) = next else {
            self.clock = None;
            return;
        };
        if self.clock.as_ref().is_some_and(|clock| clock.at == at) {
            return;
        }
        let timer = cx.background_executor().timer(at - now);
        let wake = cx.spawn(async move |panel, cx| {
            timer.await;
            panel.update(cx, |_, cx| cx.notify()).ok();
        });
        self.clock = Some(Clock { at, _wake: wake });
    }

    fn transaction(&self, cx: &Context<Self>) -> Option<OpenTransaction> {
        self.state.read(cx).tabs.get(self.tab)?.transaction
    }

    /// Nothing while no transaction is open or being ended.
    pub(super) fn render_transaction(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.state.read(cx);
        let tab = state.tabs.get(self.tab)?;
        if let Some(end) = tab.ending {
            let cancelling = matches!(tab.activity, Activity::Cancelling(_));
            return Some(self.render_ending(end, cancelling, cx));
        }
        let open = tab.transaction?;
        let aborted = tab.is_aborted();
        let minutes = open.minutes(cx.background_executor().now());
        let limit = state.limits.get(LimitKey::TransactionReminderMinutes);
        let overdue = limit > 0 && minutes >= limit;
        let can_commit = state.can_commit(self.tab);
        let can_roll_back = state.can_roll_back(self.tab);
        let mut info = open.info;
        info.aborted = aborted;
        let why = match (aborted, overdue) {
            (true, _) => Some("transaction.failed_why"),
            (_, true) => Some("transaction.overdue"),
            _ => None,
        };
        let color = match (aborted, overdue) {
            (true, _) => cx.theme().danger,
            (_, true) => cx.theme().warning,
            _ => cx.theme().foreground,
        };
        let selector = match (aborted, overdue) {
            (true, _) => "transaction-aborted",
            (_, true) => "transaction-overdue",
            _ => "transaction-open",
        };
        let text = SharedString::from(state_text(&info, minutes));
        let shown = div()
            .debug_selector(move || selector.to_string())
            .text_xs()
            .text_color(color)
            .child(text);
        let shown = match why {
            Some(why) => {
                with_hint("transaction-why", crate::i18n::text(why), shown).into_any_element()
            }
            None => shown.into_any_element(),
        };
        let commit = (!aborted).then(|| {
            let button = self.button("transaction-commit", "transaction.commit", cx, || {
                CommitTransaction.boxed_clone()
            });
            toolbar::tagged("transaction-commit", button.primary().disabled(!can_commit))
        });
        let rollback = self.button("transaction-rollback", "transaction.rollback", cx, || {
            RollbackTransaction.boxed_clone()
        });
        Some(row().child(shown).children(commit).child(toolbar::tagged(
            "transaction-rollback",
            rollback.outline().disabled(!can_roll_back),
        )))
    }

    fn render_ending(&self, end: TransactionEnd, cancelling: bool, cx: &mut Context<Self>) -> Div {
        let key = match end {
            _ if cancelling => "tab.cancelling",
            TransactionEnd::Commit => "transaction.committing",
            TransactionEnd::Rollback => "transaction.rolling_back",
        };
        let cancel = self.button("transaction-cancel", "common.cancel", cx, || {
            CancelExecution.boxed_clone()
        });
        row()
            .child(Spinner::new().xsmall())
            .child(
                div()
                    .debug_selector(|| "transaction-ending".to_string())
                    .text_xs()
                    .child(crate::i18n::text(key)),
            )
            .child(toolbar::tagged(
                "transaction-cancel",
                cancel.outline().disabled(cancelling),
            ))
    }

    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
        action: fn() -> Box<dyn Action>,
    ) -> Button {
        crate::focus::button((id, self.tab.0), cx)
            .label(crate::i18n::text(label))
            .small()
            .on_click(cx.listener(move |panel, _, window, cx| {
                panel.act(action(), window, cx);
            }))
    }

    /// Only while there is something to say: a mode other than Off, the tab's own choice or
    /// an open transaction.
    pub(super) fn render_mode_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.state.read(cx);
        let tab = state.tabs.get(self.tab)?;
        let mode = state.tab_mode(self.tab);
        if mode == TransactionMode::Off && tab.mode.is_none() && tab.transaction.is_none() {
            return None;
        }
        let label = tr!("transaction.mode_button", mode = mode_name(mode));
        let panel = cx.weak_entity();
        let app_state = self.state.clone();
        let id = self.tab;
        let button = crate::focus::button(("transaction-mode", id.0), cx)
            .label(label)
            .small()
            .ghost()
            .dropdown_caret(true)
            .tooltip(crate::i18n::text("transaction.mode_tooltip"))
            .dropdown_menu(move |menu, _, cx| {
                let current = app_state.read(cx).tab_mode(id);
                let choices = [
                    TransactionMode::Off,
                    TransactionMode::Smart,
                    TransactionMode::Manual,
                ];
                choices.into_iter().fold(menu, |menu, mode| {
                    let panel = panel.clone();
                    menu.item(
                        PopupMenuItem::element(move |_, cx| {
                            v_flex().child(mode_name(mode)).child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(mode_summary(mode)),
                            )
                        })
                        .checked(mode == current)
                        .on_click(move |_, window, cx| {
                            panel
                                .update(cx, |panel, cx| panel.act(mode_action(mode), window, cx))
                                .ok();
                        }),
                    )
                })
            });
        Some(toolbar::tagged("transaction-mode", button).into_any_element())
    }
}

fn mode_action(mode: TransactionMode) -> Box<dyn Action> {
    match mode {
        TransactionMode::Off => UseTransactionOff.boxed_clone(),
        TransactionMode::Smart => UseTransactionSmart.boxed_clone(),
        TransactionMode::Manual => UseTransactionManual.boxed_clone(),
    }
}

fn row() -> Div {
    h_flex().flex_shrink_0().items_center().gap_1p5().px_1()
}
