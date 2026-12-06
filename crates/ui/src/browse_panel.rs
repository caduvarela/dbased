use dbased_commands::{BrowseId, ConnectionId, ResultId, Value};
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    dock::{BasePanel, Panel, PanelEvent},
    h_flex,
    table::{DataTable, TableDelegate as _, TableState},
    v_flex,
};

use crate::{
    client::{self, CommandSink},
    grid::GridDelegate,
    state::UiState,
};

/// One browse tab: a table or view read in portions (docs/PROJECT.md 13.1, 13.9). The grid
/// is the one of query results; the browse adds the key marks, the read-only reason and
/// the load-more handshake.
pub struct BrowsePanel {
    browse: BrowseId,
    state: Entity<UiState>,
    sink: CommandSink,
    /// The grid, with the result it was made for: a refresh brings a new result.
    table: Option<(ResultId, Entity<TableState<GridDelegate>>)>,
    focus_handle: FocusHandle,
    _observe_state: Subscription,
}

impl BrowsePanel {
    pub fn new(
        browse: BrowseId,
        state: Entity<UiState>,
        sink: CommandSink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe_state = cx.observe_in(&state, window, |panel, _, window, cx| {
            panel.sync_from_state(window, cx);
        });
        let mut panel = Self {
            browse,
            state,
            sink,
            table: None,
            focus_handle: cx.focus_handle(),
            _observe_state: observe_state,
        };
        panel.sync_from_state(window, cx);
        panel
    }

    pub fn browse(&self) -> BrowseId {
        self.browse
    }

    /// The result the grid reads, once the browse is open.
    pub fn result(&self) -> Option<ResultId> {
        self.table.as_ref().map(|(result, _)| *result)
    }

    pub fn has_grid(&self) -> bool {
        self.table.is_some()
    }

    #[cfg(test)]
    pub fn table(&self) -> Option<&Entity<TableState<GridDelegate>>> {
        self.table.as_ref().map(|(_, table)| table)
    }

    /// Fits every column to its content, as a double-click on each resize handle would.
    pub fn autosize_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, table)) = &self.table else {
            return;
        };
        table.update(cx, |table, cx| {
            let column_count = table.delegate().columns_count(cx);
            for column_index in 0..column_count {
                table.fit_col(column_index, window, cx);
            }
        });
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let handle = match &self.table {
            Some((_, table)) => table.focus_handle(cx),
            None => self.focus_handle.clone(),
        };
        handle.focus(window, cx);
    }

    #[cfg(test)]
    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        match &self.table {
            Some((_, table)) => table.focus_handle(cx).is_focused(window),
            None => self.focus_handle.is_focused(window),
        }
    }

    /// Stores a window the Core sent in answer to a `FetchRows`.
    pub fn apply_window(&mut self, start: u64, rows: Vec<Vec<Value>>, cx: &mut Context<Self>) {
        let Some((_, table)) = &self.table else {
            return;
        };
        table.update(cx, |table, cx| {
            table.delegate_mut().apply_window(start, rows);
            cx.notify();
        });
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let browse = self.browse;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.refresh_browse(browse)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    fn connect(&mut self, connection: ConnectionId, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.connect(connection)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    /// Makes the grid match the browse: built when the result is known, resized as rows
    /// are loaded.
    fn sync_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(model) = self.state.read(cx).browse(self.browse).cloned() else {
            return;
        };
        let Some((result, info)) = model.result().zip(model.info.as_ref()) else {
            cx.notify();
            return;
        };
        let rebuild = self
            .table
            .as_ref()
            .is_none_or(|(known, _)| *known != result);
        if rebuild {
            let columns: Vec<_> = info
                .columns
                .iter()
                .map(|column| column.meta.clone())
                .collect();
            let delegate =
                GridDelegate::new(result, &columns, self.sink.clone(), self.state.clone())
                    .with_browse(self.browse, model.key_columns());
            let table = cx.new(|cx| {
                TableState::new(delegate, window, cx)
                    .sortable(false)
                    .col_movable(false)
                    .loop_selection(false)
            });
            // @NOTE: the panel held the focus while there was no grid yet.
            if self.focus_handle.is_focused(window) {
                table.focus_handle(cx).focus(window, cx);
            }
            self.table = Some((result, table));
        }
        let total = model.row_count();
        if let Some((_, table)) = &self.table {
            table.update(cx, |table, cx| {
                if table.delegate().total_rows() == total {
                    return;
                }
                table.delegate_mut().set_total_rows(total, cx);
                cx.notify();
            });
        }
        cx.notify();
    }

    fn render_strip(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let state = self.state.read(cx);
        let Some(model) = state.browse(self.browse) else {
            return div().into_any_element();
        };
        let connected = state.browse_connected(self.browse);
        let connection = model.connection;
        let busy = model.is_busy();
        let status_color = if model.failure.is_some() {
            cx.theme().danger
        } else {
            cx.theme().muted_foreground
        };
        let key_label = model.key_label();
        let key_missing = model.info.is_some() && model.key_columns().is_empty();
        let read_only = model.read_only_reason();
        let status = model.status_line();
        let muted = cx.theme().muted_foreground;
        let warning = cx.theme().warning;
        let action_selector = if connected {
            "browse-refresh"
        } else {
            "browse-connect"
        };
        let action = if connected {
            Button::new("browse-refresh")
                .label("Refresh")
                .tooltip("Load the table again from the start")
                .disabled(busy)
                .on_click(cx.listener(|panel, _, _, cx| panel.refresh(cx)))
        } else {
            Button::new("browse-connect")
                .label("Connect")
                .tooltip("The connection is closed: loaded rows stay readable")
                .on_click(cx.listener(move |panel, _, _, cx| panel.connect(connection, cx)))
        };
        h_flex()
            .h(px(26.0))
            .px_3()
            .gap_3()
            .flex_shrink_0()
            .items_center()
            .text_xs()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .debug_selector(|| "browse-status".to_string())
                    .text_color(status_color)
                    .child(SharedString::from(status)),
            )
            .children(read_only.map(|reason| {
                div()
                    .debug_selector(|| "browse-read-only".to_string())
                    .text_color(warning)
                    .child(reason)
            }))
            .children(key_label.map(|label| {
                let color = if key_missing { warning } else { muted };
                div()
                    .debug_selector(|| "browse-key".to_string())
                    .text_color(color)
                    .child(SharedString::from(label))
            }))
            .child(div().flex_1())
            .child(
                div()
                    .debug_selector(move || action_selector.to_string())
                    .child(action.xsmall().ghost()),
            )
            .into_any_element()
    }
}

impl EventEmitter<PanelEvent> for BrowsePanel {}

impl Focusable for BrowsePanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for BrowsePanel {
    fn panel_name(&self) -> &'static str {
        "browse"
    }

    fn zoomable(&self, _cx: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !active {
            return;
        }
        let browse = self.browse;
        self.state.update(cx, |state, cx| {
            state.browses.set_active(browse);
            cx.notify();
        });
        self.focus(window, cx);
    }

    fn on_removed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let browse = self.browse;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.close_browse(browse)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }
}

impl Panel for BrowsePanel {
    fn tab_name(&self, cx: &App) -> Option<SharedString> {
        let title = self.state.read(cx).browse(self.browse)?.title();
        Some(title.into())
    }

    fn title(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self
            .state
            .read(cx)
            .browse(self.browse)
            .map(|model| model.title())
            .unwrap_or_default();
        SharedString::from(title)
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for BrowsePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strip = self.render_strip(cx);
        let body = match &self.table {
            Some((_, table)) => div()
                .flex_1()
                .min_h_0()
                .child(DataTable::new(table).stripe(true))
                .into_any_element(),
            None => {
                let message = self
                    .state
                    .read(cx)
                    .browse(self.browse)
                    .map(|model| model.status_line())
                    .unwrap_or_default();
                v_flex()
                    .flex_1()
                    .p_3()
                    .text_sm()
                    .text_color(cx.theme().foreground)
                    .child(SharedString::from(message))
                    .into_any_element()
            }
        };
        let mut root = v_flex().size_full().bg(cx.theme().background);
        // @NOTE: a grid tracks its own focus; without one the panel has to.
        if self.table.is_none() {
            root = root.track_focus(&self.focus_handle);
        }
        root.child(strip).child(body)
    }
}
