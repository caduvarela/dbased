//! The header, the two lines that say what is on screen, and the buttons.

use dbased_commands::LimitKey;
use gpui::{
    AnyElement, App, Context, Focusable as _, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    accesskit, div, prelude::FluentBuilder as _,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _,
    button::ButtonVariants as _,
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};
use gpui_kit_assets::IconName;

use super::{VALUE_PANEL_CONTEXT, ValuePanel, actions::CopyWhat, words};
use crate::{
    actions::LeaveValueViewer,
    registry::ActionId,
    state::{ValueNotice, format_bytes},
    toolbar,
    value_view::present::ViewAs,
};

const VIEWS: [ViewAs; 7] = [
    ViewAs::Auto,
    ViewAs::Text,
    ViewAs::Json,
    ViewAs::Xml,
    ViewAs::Image,
    ViewAs::Hex,
    ViewAs::Base64,
];

impl Render for ValuePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let line = self.line_two(cx);
        let label = self.header.as_ref().map(|header| match header.row_number {
            Some(row) => tr!("value.group_label", column = header.column, row = row),
            None => tr!("value.group_label_new", column = header.column),
        });
        let header = self.render_header(cx);
        let buttons = self.render_buttons(cx);
        let body = self.render_body(cx);
        let load = self.render_load_all(cx);
        let notice = self.render_notice(cx);
        v_flex()
            .id("value-panel")
            .debug_selector(|| "value-panel".to_string())
            .role(accesskit::Role::Group)
            .aria_label(SharedString::from(
                label.unwrap_or_else(|| crate::i18n::text("value.title").to_string()),
            ))
            .aria_description(SharedString::from(line.clone()))
            .key_context(VALUE_PANEL_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|panel, _: &LeaveValueViewer, window, cx| {
                let in_value = panel.focus_handle.is_focused(window)
                    || panel.editor.focus_handle(cx).is_focused(window);
                // @NOTE: elsewhere in the panel is the find box, which Escape closes.
                if !in_value {
                    cx.propagate();
                    return;
                }
                panel.leave(window, cx);
            }))
            .size_full()
            .min_w_0()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(header)
            .child(
                div()
                    .debug_selector(|| "value-told".to_string())
                    // @NOTE: empty while the next value is on its way, which must not move
                    // what is under it.
                    .min_h_5()
                    .px_2()
                    .pb_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(SharedString::from(line)),
            )
            .child(buttons)
            .children(notice)
            .child(body)
            .children(load)
    }
}

impl ValuePanel {
    /// What was done to show the value, or why it could not be.
    pub(super) fn line_two(&self, cx: &App) -> String {
        if let Some(note) = &self.note {
            return note.clone();
        }
        let Some(shown) = self.shown.as_ref().filter(|_| self.is_current()) else {
            return String::new();
        };
        if shown.is_default {
            return String::new();
        }
        let partly = shown.part.is_cut().then(|| words::Partly {
            loaded: dbased_commands::stored_bytes(&shown.part.value)
                .map_or(0, |bytes| bytes.len() as u64),
            total: shown.part.total_bytes,
        });
        let text = words::description(&shown.presented, shown.stored, partly.as_ref());
        match shown.presented.told.issue {
            Some(issue) => {
                let limits = self.state.read(cx).limits;
                let issue = words::issue_text(issue, |key| limits.get(key));
                format!("{issue}. {text}")
            }
            None => text,
        }
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let mut title = h_flex().flex_1().min_w_0().gap_2().items_baseline();
        if let Some(header) = &self.header {
            let size = self
                .shown
                .as_ref()
                .filter(|_| self.is_current())
                .map(|shown| format_bytes(shown.part.total_bytes));
            title = title
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(SharedString::from(header.column.clone())),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .whitespace_nowrap()
                        .child(SharedString::from(header.type_name.clone())),
                )
                .children(size.map(|size| {
                    div()
                        .text_xs()
                        .text_color(muted)
                        .whitespace_nowrap()
                        .child(SharedString::from(size))
                }))
                .when(header.is_edited, |title| {
                    title.child(
                        div()
                            .debug_selector(|| "value-edited".to_string())
                            .text_xs()
                            .text_color(cx.theme().warning)
                            .whitespace_nowrap()
                            .child(crate::i18n::text("value.edited")),
                    )
                });
        } else {
            title = title.child(div().text_sm().child(crate::i18n::text("value.title")));
        }
        let close = toolbar::icon_button("value-close", IconName::Close, ActionId::ShowValue, cx)
            .xsmall()
            .on_click(cx.listener(|panel, _, window, cx| {
                panel.leave(window, cx);
                panel
                    .state
                    .update(cx, |state, cx| state.toggle_value_viewer(cx));
            }));
        h_flex()
            .flex_shrink_0()
            .px_2()
            .pt_1()
            .gap_2()
            .items_center()
            .child(title)
            .child(toolbar::tagged("value-close", close))
    }

    fn render_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_ready = self.shown.is_some() && self.is_current();
        let view = self
            .shown
            .as_ref()
            .map_or(ViewAs::Auto, |shown| self.view_of(shown.key.column));
        let panel = cx.entity().downgrade();
        let view_as = crate::focus::button("value-view-as", cx)
            .label(SharedString::from(tr!(
                "value.view_as",
                view = words::view_name(view)
            )))
            .dropdown_caret(true)
            .xsmall()
            .outline()
            .disabled(!is_ready)
            .dropdown_menu(move |menu, _, _| {
                VIEWS.into_iter().fold(menu, |menu, choice| {
                    let panel = panel.clone();
                    let item = PopupMenuItem::new(words::view_name(choice))
                        .checked(choice == view)
                        .on_click(move |_, window, cx| {
                            panel
                                .update(cx, |panel, cx| panel.choose_view(choice, window, cx))
                                .ok();
                        });
                    menu.item(item)
                })
            });
        let stored = crate::focus::button("value-stored", cx)
            .label(crate::i18n::text("value.stored"))
            .tooltip(crate::i18n::text("value.stored_tooltip"))
            .xsmall()
            .ghost()
            .selected(self.stored)
            .disabled(!is_ready)
            .on_click(cx.listener(|panel, _, window, cx| panel.toggle_stored(window, cx)));
        h_flex()
            .flex_shrink_0()
            .flex_wrap()
            .px_2()
            .pb_1()
            .gap_1()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(toolbar::tagged("value-view-as", view_as))
            .child(toolbar::tagged("value-stored", stored))
            .children(self.render_json_levels(cx))
            .child(div().flex_1())
            .child(self.render_copy(cx))
            .child(self.render_save(cx))
    }

    /// "Read as JSON" while a string shown holds JSON, and the way back once one was opened.
    fn render_json_levels(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let shown = self.shown.as_ref().filter(|_| self.is_current());
        let Some(told) = shown.map(|shown| &shown.presented.told) else {
            return Vec::new();
        };
        let mut buttons = Vec::new();
        if told.holds_json {
            let open = crate::focus::button("value-read-json", cx)
                .label(crate::i18n::text("value.read_json"))
                .tooltip(crate::i18n::text("value.read_json_tooltip"))
                .xsmall()
                .outline()
                .on_click(cx.listener(|panel, _, window, cx| panel.read_as_json(window, cx)));
            buttons.push(toolbar::tagged("value-read-json", open).into_any_element());
        }
        if told.json_level > 0 {
            let back = crate::focus::button("value-original", cx)
                .label(crate::i18n::text("value.original"))
                .xsmall()
                .ghost()
                .on_click(cx.listener(|panel, _, window, cx| panel.show_original(window, cx)));
            buttons.push(toolbar::tagged("value-original", back).into_any_element());
        }
        buttons
    }

    fn render_copy(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let can_copy = self.copy_text(CopyWhat::Shown).is_some();
        let copy = crate::focus::button("value-copy", cx)
            .icon(IconName::Copy)
            .tooltip(SharedString::from(self.copy_tooltip()))
            .xsmall()
            .ghost()
            .disabled(!can_copy)
            .on_click(cx.listener(|panel, _, _, cx| panel.copy(CopyWhat::Shown, cx)));
        let panel = cx.entity().downgrade();
        let shown = self.copy_tooltip();
        let more = self.copies_formatted().then(|| {
            let menu = crate::focus::button("value-copy-more", cx)
                .icon(IconName::ChevronDown)
                .xsmall()
                .ghost()
                .disabled(!can_copy)
                .dropdown_menu(move |menu, _, _| {
                    let stored = crate::i18n::text("value.copy_stored").to_string();
                    let choices = [(shown.clone(), CopyWhat::Shown), (stored, CopyWhat::Stored)];
                    choices.into_iter().fold(menu, |menu, (label, what)| {
                        let panel = panel.clone();
                        let item = PopupMenuItem::new(label).on_click(move |_, _, cx| {
                            panel.update(cx, |panel, cx| panel.copy(what, cx)).ok();
                        });
                        menu.item(item)
                    })
                });
            toolbar::tagged("value-copy-more", menu)
        });
        h_flex()
            .child(toolbar::tagged("value-copy", copy))
            .children(more)
    }

    fn render_save(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let save = crate::focus::button("value-save", cx)
            .icon(IconName::Save)
            .tooltip(crate::i18n::text("value.save"))
            .xsmall()
            .ghost()
            .disabled(!self.can_save(cx))
            .on_click(cx.listener(|panel, _, window, cx| panel.save_as(window, cx)));
        // @NOTE: not offered at all for a type that could run something.
        let open = self.open_as(cx).map(|_| {
            let open = crate::focus::button("value-open", cx)
                .icon(IconName::ExternalLink)
                .tooltip(crate::i18n::text("value.open"))
                .xsmall()
                .ghost()
                .on_click(cx.listener(|panel, _, _, cx| panel.open_copy(cx)));
            toolbar::tagged("value-open", open)
        });
        h_flex()
            .child(toolbar::tagged("value-save", save))
            .children(open)
    }

    fn render_load_all(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = self.shown.as_ref().filter(|_| self.is_current())?;
        if !shown.part.is_cut() {
            return None;
        }
        let limits = self.state.read(cx).limits;
        let can_load = !self.load_all && shown.part.total_bytes <= limits.viewer_load_all_bytes();
        let strip = h_flex()
            .flex_shrink_0()
            .p_1()
            .px_2()
            .justify_center()
            .border_t_1()
            .border_color(cx.theme().border)
            .text_xs()
            .text_color(cx.theme().muted_foreground);
        if !can_load {
            let limit = limits.get(LimitKey::ViewerLoadAllMb);
            let line = tr!("value.only_save", limit = limit);
            return Some(strip.child(SharedString::from(line)).into_any_element());
        }
        let size = format_bytes(shown.part.total_bytes);
        let button = crate::focus::button("value-load-all", cx)
            .label(SharedString::from(tr!("value.load_all", size = size)))
            .xsmall()
            .outline()
            .on_click(cx.listener(|panel, _, window, cx| panel.load_all(window, cx)));
        Some(
            strip
                .child(toolbar::tagged("value-load-all", button))
                .into_any_element(),
        )
    }

    fn render_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let notice = self.state.read(cx).viewer.notice.clone()?;
        let (text, folder, color) = match notice {
            ValueNotice::Saved { path, bytes } => {
                let size = format_bytes(bytes);
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let text = tr!("value.saved", name = name, size = size);
                (text, Some(path), cx.theme().success)
            }
            ValueNotice::Opened { path } => (
                crate::i18n::text("value.opened").to_string(),
                Some(path),
                cx.theme().foreground,
            ),
            ValueNotice::Failed(error) => {
                (crate::i18n::error_message(&error), None, cx.theme().danger)
            }
        };
        let show = folder.map(|path| {
            let show = crate::focus::button("value-show-folder", cx)
                .label(crate::i18n::text("value.show_in_folder"))
                .xsmall()
                .ghost()
                .on_click(cx.listener(move |panel, _, _, cx| panel.show_in_folder(&path, cx)));
            toolbar::tagged("value-show-folder", show)
        });
        let dismiss = crate::focus::button("value-dismiss", cx)
            .icon(IconName::Close)
            .tooltip(crate::i18n::text("common.dismiss"))
            .xsmall()
            .ghost()
            .on_click(cx.listener(|panel, _, _, cx| {
                panel.state.update(cx, |state, cx| {
                    state.viewer.notice = None;
                    cx.notify();
                });
            }));
        Some(
            h_flex()
                .debug_selector(|| "value-notice".to_string())
                .flex_shrink_0()
                .flex_wrap()
                .px_2()
                .py_1()
                .gap_2()
                .items_center()
                .border_b_1()
                .border_color(cx.theme().border)
                .text_xs()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(color)
                        .child(SharedString::from(text)),
                )
                .children(show)
                .child(dismiss)
                .into_any_element(),
        )
    }
}
