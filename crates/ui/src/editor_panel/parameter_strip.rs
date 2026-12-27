//! The values in use, under the editor's toolbar (docs/PROJECT.md 29.3). It changes only
//! when something runs, so typing moves nothing.

use gpui::{
    Context, Div, InteractiveElement as _, ParentElement as _, SharedString, Styled as _, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
};

use super::{EditorPanel, EditorPanelEvent, RunMode};
use crate::state::{ShownValue, StripEntry};

const HEIGHT: f32 = 24.0;

impl EditorPanel {
    pub(super) fn render_strip(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.state.read(cx);
        let strip = &state.tabs.get(self.tab)?.parameters.strip;
        if strip.entries.is_empty() {
            return None;
        }
        let mode = if strip.all {
            RunMode::All
        } else {
            RunMode::Current
        };
        let entries = strip.entries.clone();
        let buttons: Vec<_> = entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| entry_button(index, entry, mode, cx))
            .collect();
        let line = h_flex()
            .debug_selector(|| "parameter-strip".to_string())
            .h(px(HEIGHT))
            .flex_shrink_0()
            .w_full()
            .overflow_hidden()
            .px_2()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(buttons);
        Some(line)
    }
}

/// `name value`, as the strip and the history write it.
pub fn entry_text(name: &str, shown: &ShownValue) -> String {
    let value = match shown {
        ShownValue::Null => "NULL".to_string(),
        ShownValue::Text(text) => text.clone(),
        ShownValue::Several(count) => tr_count!("parameters.values", *count),
        ShownValue::Hidden => crate::state::HIDDEN.to_string(),
    };
    format!("{name} {value}")
}

fn entry_button(
    index: usize,
    entry: StripEntry,
    mode: RunMode,
    cx: &mut Context<EditorPanel>,
) -> Div {
    let label = SharedString::from(entry_text(&entry.name, &entry.shown));
    let name = entry.name;
    let button = Button::new(("parameter-strip", index))
        .label(label)
        .ghost()
        .xsmall()
        .tab_stop(false)
        .on_click(cx.listener(move |panel, _, _, cx| {
            panel.make_active(cx);
            let name = name.clone();
            cx.emit(EditorPanelEvent::AskValues { name, mode });
        }));
    div()
        .flex_shrink_0()
        .debug_selector(|| "strip-value".to_string())
        .child(button)
}
