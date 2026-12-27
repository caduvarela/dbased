//! The transaction mode of a connection (docs/PROJECT.md Part 27), each with what it does.

use dbased_commands::TransactionMode;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, div, px,
};
use gpui_component::{ActiveTheme as _, Sizable as _, radio::Radio, v_flex};

use super::ConnectionDialog;
use crate::transaction_texts::mode_name;

const MODES: [(TransactionMode, &str, &str); 3] = [
    (
        TransactionMode::Off,
        "transaction-mode-off",
        "transaction.help_off",
    ),
    (
        TransactionMode::Smart,
        "transaction-mode-smart",
        "transaction.help_smart",
    ),
    (
        TransactionMode::Manual,
        "transaction-mode-manual",
        "transaction.help_manual",
    ),
];

impl ConnectionDialog {
    pub fn set_transaction_mode(&mut self, mode: TransactionMode, cx: &mut Context<Self>) {
        self.form.transaction_mode = mode;
        cx.notify();
    }

    pub(super) fn render_mode_fields(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut fields = v_flex().gap_1p5().pt_2().child(
            div()
                .text_sm()
                .child(crate::i18n::text("transaction.mode_field")),
        );
        for (mode, selector, help) in MODES {
            let radio = Radio::new(selector)
                .small()
                .label(mode_name(mode))
                .checked(self.form.transaction_mode == mode)
                .on_click(cx.listener(move |dialog, _, _, cx| {
                    dialog.set_transaction_mode(mode, cx);
                }));
            fields = fields.child(
                v_flex()
                    .child(
                        div()
                            .debug_selector(move || selector.to_string())
                            .child(radio),
                    )
                    .child(
                        div()
                            .pl(px(24.0))
                            .text_xs()
                            .text_color(muted)
                            .child(crate::i18n::text(help)),
                    ),
            );
        }
        fields.into_any_element()
    }
}
