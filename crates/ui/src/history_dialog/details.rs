//! Below the list: the highlighted entry, what went wrong with the history, and the buttons.

use dbased_commands::HistoryNotice;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _, button::ButtonVariants as _, h_flex, v_flex,
};

use super::{HistoryDialog, list, texts};
use crate::{
    editor_panel::entry_text,
    state::{HistoryContent, preview},
    state::{bare, shown_saved},
    toolbar,
};
use dbased_commands::SavedParameter;

const LINE_HEIGHT: f32 = 18.0;
/// Eight lines of SQL, one of facts and the space around them.
pub const DETAIL_HEIGHT: f32 = 9.0 * LINE_HEIGHT + 22.0;
const LIST_HEIGHT: f32 = 336.0;
const MINIMUM_LIST_HEIGHT: f32 = 112.0;
/// What the dialog takes besides its list, and the space around it.
const AROUND_THE_LIST: f32 = DETAIL_HEIGHT + 210.0;

pub fn list_height(window: &Window) -> f32 {
    let available = f32::from(window.viewport_size().height) - AROUND_THE_LIST;
    available.clamp(MINIMUM_LIST_HEIGHT, LIST_HEIGHT)
}

impl HistoryDialog {
    pub(super) fn detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let history = &self.state.read(cx).history;
        let Some(row) = history.selected_row() else {
            return div().h(px(DETAIL_HEIGHT)).into_any_element();
        };
        let lines = preview(&row.entry.sql, &history.words());
        let failure = texts::failure(&row.entry);
        let failed = failure.is_some();
        let facts = failure.unwrap_or_else(|| texts::facts(&row.entry));
        let mono = cx.theme().mono_font_family.clone();
        let values = values_line(&row.entry.parameters);
        // @NOTE: the values take a line of the text's, so the dialog keeps its height.
        let text_lines = if values.is_some() { 7.0 } else { 8.0 };
        let muted = cx.theme().muted_foreground;
        let color = if failed {
            cx.theme().danger
        } else {
            cx.theme().muted_foreground
        };
        v_flex()
            .h(px(DETAIL_HEIGHT))
            .px_4()
            .py_2()
            .gap_1()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .h(px(text_lines * LINE_HEIGHT))
                    .overflow_hidden()
                    .font_family(mono)
                    .text_xs()
                    .children(lines.iter().map(|line| {
                        div()
                            .h(px(LINE_HEIGHT))
                            .flex_shrink_0()
                            .truncate()
                            .child(list::marked(line, cx))
                    })),
            )
            .children(values.map(|values| {
                div()
                    .debug_selector(|| "history-values".to_string())
                    .h(px(LINE_HEIGHT))
                    .flex_shrink_0()
                    .truncate()
                    .text_xs()
                    .text_color(muted)
                    .child(SharedString::from(values))
            }))
            .child(
                div()
                    .id("history-facts")
                    .h(px(LINE_HEIGHT))
                    .truncate()
                    .text_xs()
                    .text_color(color)
                    .child(SharedString::from(facts)),
            )
            .into_any_element()
    }

    /// What only this dialog says about the history (20.4).
    pub(super) fn notices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let history = &self.state.read(cx).history;
        let mut texts = Vec::new();
        match history.notice() {
            Some(HistoryNotice::NotSaved(problem)) => {
                let reason = crate::i18n::history_problem(*problem);
                texts.push(tr!("history.not_saved", reason = reason));
            }
            Some(HistoryNotice::Replaced { broken }) => {
                texts.push(tr!("history.replaced", path = broken.display()));
            }
            None => {}
        }
        texts.extend(history.failure().map(crate::i18n::error_message));
        texts.extend(history.leftover().map(super::texts::leftover));
        texts
            .into_iter()
            .map(|text| {
                div()
                    .debug_selector(|| "history-notice".to_string())
                    .px_4()
                    .py_1()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .text_color(cx.theme().warning)
                    .child(SharedString::from(text))
                    .into_any_element()
            })
            .collect()
    }

    pub(super) fn footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let history = &self.state.read(cx).history;
        let nothing = history.content() != HistoryContent::Rows;
        let may_clear = !history.rows().is_empty()
            || !history.connections().is_empty()
            || history.leftover().is_some();
        let button = |id: &'static str, key: &'static str| {
            crate::focus::button(id, cx)
                .label(crate::i18n::text(key))
                .small()
                .outline()
        };
        let open = crate::focus::button("history-open", cx)
            .label(crate::i18n::text("history.open"))
            .small()
            .primary()
            .disabled(nothing)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.open_entry(window, cx)));
        let copy = button("history-copy", "common.copy")
            .disabled(nothing)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.copy_entry(window, cx)));
        let delete = button("history-delete", "common.delete")
            .disabled(nothing)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.remove_entry(window, cx)));
        let clear = button("history-clear", "history.clear")
            .disabled(!may_clear)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.ask_to_clear(window, cx)));
        h_flex()
            .px_3()
            .py_2()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(toolbar::tagged("history-open", open))
            .child(toolbar::tagged("history-copy", copy))
            .child(toolbar::tagged("history-delete", delete))
            .child(div().flex_1())
            .child(toolbar::tagged("history-clear", clear))
            .into_any_element()
    }
}

/// The values of the entry's last run; `None` when it had none.
fn values_line(parameters: &[SavedParameter]) -> Option<String> {
    let entries: Vec<String> = parameters
        .iter()
        .map(|saved| entry_text(bare(&saved.name), &shown_saved(saved)))
        .collect();
    (!entries.is_empty()).then(|| entries.join(" · "))
}
