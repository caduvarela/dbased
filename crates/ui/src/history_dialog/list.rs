//! The entries, one line each, in the component library's virtualized list: only the rows in
//! view are built.

use std::rc::Rc;

use dbased_commands::HistoryOutcome;
use gpui::{
    App, Context, Entity, HighlightStyle, InteractiveElement as _, MouseButton, ParentElement as _,
    SharedString, Styled as _, StyledText, WeakEntity, Window, div, prelude::FluentBuilder as _,
    px,
};
use gpui_component::{
    ActiveTheme as _, Icon, IndexPath, Sizable as _, h_flex,
    list::{ListDelegate, ListItem, ListState},
};
use gpui_kit_assets::IconName;

use super::{HistoryDialog, texts};
use crate::{
    environment,
    icons::with_hint,
    look,
    state::{HistoryRow, Line, UiState},
};

const MARK_WIDTH: f32 = 16.0;
const CONNECTION_WIDTH: f32 = 230.0;
const TIME_WIDTH: f32 = 128.0;

pub struct HistoryList {
    state: Entity<UiState>,
    dialog: WeakEntity<HistoryDialog>,
    /// Rows built so far, to prove that those out of view are not.
    #[cfg(test)]
    pub built: std::collections::HashSet<usize>,
}

impl HistoryList {
    pub fn new(state: Entity<UiState>, dialog: WeakEntity<HistoryDialog>) -> Self {
        Self {
            state,
            dialog,
            #[cfg(test)]
            built: Default::default(),
        }
    }
}

pub fn index_of(row: usize) -> IndexPath {
    IndexPath::default().row(row)
}

/// Text with the searched words marked as the search box marks them.
pub fn marked(line: &Line, cx: &App) -> StyledText {
    let highlight = HighlightStyle {
        color: Some(cx.theme().link),
        font_weight: Some(gpui::FontWeight::BOLD),
        ..HighlightStyle::default()
    };
    let highlights = line
        .highlights
        .iter()
        .map(|range| (range.clone(), highlight));
    StyledText::new(SharedString::from(line.text.clone())).with_highlights(highlights)
}

/// A mark only for what did not complete.
fn outcome_mark(index: usize, outcome: &HistoryOutcome, cx: &App) -> gpui::Div {
    let column = div().w(px(MARK_WIDTH)).flex_shrink_0();
    let (icon, color, key) = match outcome {
        HistoryOutcome::Completed => return column,
        HistoryOutcome::Failed { .. } => {
            (IconName::CircleX, cx.theme().danger, "history.failed_mark")
        }
        HistoryOutcome::Cancelled { .. } => (
            IconName::CircleSlash,
            cx.theme().muted_foreground,
            "history.cancelled_mark",
        ),
    };
    let name = crate::i18n::text(key);
    column.child(
        with_hint(("history-mark", index), name, Icon::new(icon).small())
            .debug_selector(move || format!("history-mark-{index}"))
            .text_color(color),
    )
}

/// The name with its environment; muted when the connection is gone.
fn connection_cell(index: usize, row: &HistoryRow, state: &UiState, cx: &App) -> gpui::Div {
    let saved = &row.entry.connection;
    let listed = state
        .connections
        .get(saved.id)
        .filter(|connection| connection.settings.name == saved.name);
    let environment = listed.and_then(|connection| connection.settings.environment.as_ref());
    h_flex()
        .w(px(CONNECTION_WIDTH))
        .flex_shrink_0()
        .gap_2()
        .items_center()
        .text_xs()
        .children(listed.map(|connection| {
            environment::marked_icon(
                "history-connection",
                index as u64,
                environment,
                connection.state,
                cx,
            )
        }))
        .when(listed.is_none(), |cell| {
            cell.text_color(cx.theme().muted_foreground.opacity(0.7))
        })
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(SharedString::from(saved.name.clone())),
        )
        .children(environment.map(|environment| {
            environment::environment_name(environment, cx)
                .debug_selector(|| "history-environment".to_string())
        }))
}

impl ListDelegate for HistoryList {
    type Item = ListItem;

    fn items_count(&self, _: usize, cx: &App) -> usize {
        self.state.read(cx).history.rows().len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let index = ix.row;
        let state = self.state.read(cx);
        let row: Rc<HistoryRow> = state.history.rows().get(index)?.clone();
        #[cfg(test)]
        self.built.insert(index);
        let now = state.history.now();
        let time = texts::time(row.entry.ran_at, now);
        let dialog = self.dialog.clone();
        let content = h_flex()
            .debug_selector(move || format!("history-row-{index}"))
            .w_full()
            .gap_2()
            .items_center()
            .text_sm()
            .child(outcome_mark(index, &row.entry.outcome, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(marked(&row.line, cx)),
            )
            .child(connection_cell(index, &row, self.state.read(cx), cx))
            .child(
                h_flex()
                    .w(px(TIME_WIDTH))
                    .flex_shrink_0()
                    .justify_end()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(time),
            )
            .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                window.prevent_default();
                dialog
                    .update(cx, |dialog, cx| dialog.open_row_menu(index, window, cx))
                    .ok();
            });
        Some(
            ListItem::new(index)
                .h(look::sizes(cx).history_row)
                .py_0()
                .child(content),
        )
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        let Some(ix) = ix else {
            return;
        };
        if self.state.read(cx).history.selected() != ix.row {
            self.state.update(cx, |state, cx| {
                state.history.select(ix.row);
                cx.notify();
            });
        }
    }

    /// A click opens, as `Enter` does.
    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let dialog = self.dialog.clone();
        // @NOTE: deferred, because opening reads the list that is being updated here.
        window.defer(cx, move |window, cx| {
            dialog
                .update(cx, |dialog, cx| dialog.open_entry(window, cx))
                .ok();
        });
    }

    fn has_more(&self, cx: &App) -> bool {
        self.state.read(cx).history.has_more()
    }

    fn load_more(&mut self, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let dialog = self.dialog.clone();
        window.defer(cx, move |_, cx| {
            dialog
                .update(cx, |dialog, cx| {
                    dialog.send(UiState::load_more_history, cx);
                })
                .ok();
        });
    }
}
