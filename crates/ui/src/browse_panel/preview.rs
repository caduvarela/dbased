//! The preview dialog: the SQL the Core would run, to read and copy (docs/PROJECT.md 13.5).

use std::cell::Cell;

use gpui::{
    ClipboardItem, Context, Div, Entity, FocusHandle, InteractiveElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogButtonProps,
    h_flex, v_flex,
};

use super::BrowsePanel;
use crate::{environment, modal, toolbar};

const DIALOG_WIDTH: f32 = 680.0;
const SQL_HEIGHT: f32 = 320.0;

impl BrowsePanel {
    pub(super) fn open_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sql) = self
            .state
            .read(cx)
            .browse(self.browse)
            .and_then(|model| model.preview.clone())
        else {
            return;
        };
        self.preview_open = true;
        let panel = cx.entity();
        let state = self.state.clone();
        let browse = self.browse;
        // @NOTE: on a connection that confirms writes this dialog is the question, so it has
        // its own buttons, starts on Close and ignores Enter.
        let confirms = self.confirms_writes(cx);
        let close_focus = cx.focus_handle();
        let initial_focus = Cell::new(confirms);
        modal::open(window, cx, move |shell, window, cx| {
            if initial_focus.replace(false) {
                close_focus.focus(window, cx);
            }
            let on_ok = panel.clone();
            let on_close = panel.clone();
            let copied = sql.clone();
            let text = SharedString::from(sql.clone());
            let mono = cx.theme().mono_font_family.clone();
            let border = cx.theme().border;
            let heading = {
                let state = state.read(cx);
                state
                    .browse(browse)
                    .and_then(|model| state.connections.get(model.connection))
                    .map(|connection| environment::connection_heading(connection, cx))
            };
            let content = v_flex()
                .gap_2()
                .children(heading)
                .child(
                    div()
                        .id("preview-sql")
                        .debug_selector(|| "preview-sql".to_string())
                        .max_h(px(SQL_HEIGHT))
                        .overflow_y_scroll()
                        .p_2()
                        .border_1()
                        .border_color(border)
                        .rounded_sm()
                        .text_xs()
                        .font_family(mono)
                        .child(text),
                )
                .child(
                    div().child(
                        Button::new("preview-copy")
                            .label(crate::i18n::text("common.copy"))
                            .small()
                            .outline()
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                            }),
                    ),
                );
            let shell = shell
                .title(crate::i18n::text("action.preview_changes"))
                .w(px(DIALOG_WIDTH))
                .overlay_closable(false)
                .on_close(move |_, _, cx| {
                    on_close.update(cx, |panel, cx| panel.preview_closed(cx));
                })
                .child(content);
            if !confirms {
                return shell
                    .button_props(
                        DialogButtonProps::default()
                            .ok_text(crate::i18n::text("common.apply"))
                            .cancel_text(crate::i18n::text("common.close"))
                            .show_cancel(true),
                    )
                    .on_ok(move |_, window, cx| {
                        on_ok.update(cx, |panel, cx| panel.apply_changes(window, cx));
                        true
                    });
            }
            let on_enter = close_focus.clone();
            shell
                // @NOTE: Enter closes from the focused Close and never applies.
                .on_ok(move |_, window, _| on_enter.is_focused(window))
                .footer(confirming_footer(on_ok, &close_focus))
        });
    }

    fn preview_closed(&mut self, cx: &mut Context<Self>) {
        self.preview_open = false;
        let browse = self.browse;
        self.state.update(cx, |state, cx| {
            state.dismiss_preview(browse);
            cx.notify();
        });
    }
}

fn confirming_footer(panel: Entity<BrowsePanel>, close_focus: &FocusHandle) -> Div {
    let close = Button::new("preview-close")
        .label(crate::i18n::text("common.close"))
        .outline()
        .small()
        .track_focus(close_focus)
        .on_click(|_, window, cx| window.close_dialog(cx));
    let apply = Button::new("preview-apply")
        .label(crate::i18n::text("common.apply"))
        .danger()
        .small()
        .on_click(move |_, window, cx| {
            window.close_dialog(cx);
            panel.update(cx, |panel, cx| panel.apply_previewed(cx));
        });
    h_flex()
        .justify_end()
        .gap_2()
        .child(toolbar::tagged("preview-close", close))
        .child(toolbar::tagged("preview-apply", apply))
}
