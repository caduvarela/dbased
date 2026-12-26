//! The preview dialog: the SQL the Core would run, to read and copy (docs/PROJECT.md 13.5).

use gpui::{
    ClipboardItem, Context, InteractiveElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _, button::Button, dialog::DialogButtonProps,
    v_flex,
};

use super::BrowsePanel;
use crate::environment;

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
        window.open_dialog(cx, move |shell, _, cx| {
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
            shell
                .title(crate::i18n::text("action.preview_changes"))
                .w(px(DIALOG_WIDTH))
                .overlay_closable(false)
                .button_props(
                    DialogButtonProps::default()
                        .ok_text(crate::i18n::text("common.apply"))
                        .cancel_text(crate::i18n::text("common.close"))
                        .show_cancel(true),
                )
                .on_ok(move |_, window, cx| {
                    on_ok.update(cx, |panel, cx| panel.apply_changes(window, cx));
                    true
                })
                .on_close(move |_, _, cx| {
                    on_close.update(cx, |panel, cx| panel.preview_closed(cx));
                })
                .child(content)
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
