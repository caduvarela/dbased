//! The preview dialog: the SQL the Core would run, to read and copy (docs/PROJECT.md 13.5).

use std::cell::Cell;

use gpui::{
    ClipboardItem, Context, Div, Entity, FocusHandle, InteractiveElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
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
        // @NOTE: on a connection that confirms writes this dialog is the question, so it
        // starts on Close and no Enter applies.
        let confirms = self.confirms_writes(cx);
        let close_focus = cx.focus_handle();
        let initial_focus = Cell::new(confirms);
        modal::open(window, cx, move |shell, window, cx| {
            if initial_focus.replace(false) {
                close_focus.focus(window, cx);
            }
            let applying = panel.clone();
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
            shell
                .title(crate::i18n::text("action.preview_changes"))
                .w(px(DIALOG_WIDTH))
                .overlay_closable(false)
                .on_close(move |_, _, cx| {
                    on_close.update(cx, |panel, cx| panel.preview_closed(cx));
                })
                .child(content)
                .footer(footer(applying, &close_focus, confirms))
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

fn footer(panel: Entity<BrowsePanel>, close_focus: &FocusHandle, confirms: bool) -> Div {
    let closing = panel.clone();
    let close = Button::new("preview-close")
        .label(crate::i18n::text("common.close"))
        .outline()
        .small()
        .track_focus(close_focus)
        .on_click(move |_, window, cx| {
            window.close_dialog(cx);
            closing.update(cx, |panel, cx| panel.preview_closed(cx));
        });
    let apply = Button::new("preview-apply")
        .label(crate::i18n::text("common.apply"))
        .small()
        .on_click(move |_, window, cx| {
            window.close_dialog(cx);
            panel.update(cx, |panel, cx| {
                panel.preview_closed(cx);
                if confirms {
                    panel.apply_previewed(cx);
                } else {
                    panel.apply_changes(window, cx);
                }
            });
        });
    let apply = if confirms {
        modal::no_enter(toolbar::tagged("preview-apply", apply.danger()))
    } else {
        toolbar::tagged("preview-apply", apply.primary())
    };
    h_flex()
        .justify_end()
        .gap_2()
        .child(toolbar::tagged("preview-close", close))
        .child(apply)
}
