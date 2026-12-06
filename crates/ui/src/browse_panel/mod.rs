use dbased_commands::{BrowseId, ConnectionId, ResultId, Value};
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    dock::{BasePanel, Panel, PanelEvent},
    h_flex,
    input::Escape,
    table::{DataTable, TableDelegate as _, TableEvent, TableState},
    v_flex,
};

use crate::{
    actions::BROWSE_GRID_CONTEXT,
    client::{self, CommandSink},
    discard_alert,
    grid::GridDelegate,
    state::UiState,
};

mod editing;
mod preview;

use editing::{CellEditor, PendingEdit};

/// One browse tab: a table or view read in portions (docs/PROJECT.md 13.1, 13.9). The grid
/// is the one of query results; the browse adds the key marks, the read-only reason and
/// the load-more handshake.
pub struct BrowsePanel {
    browse: BrowseId,
    state: Entity<UiState>,
    sink: CommandSink,
    /// The grid, with the result it was made for: a refresh brings a new result.
    table: Option<(ResultId, Entity<TableState<GridDelegate>>)>,
    /// The text field over the cell being edited, if any.
    editor: Option<CellEditor>,
    /// An edit waiting for the full row it starts from.
    pending_fetch: Option<PendingEdit>,
    /// How many reloads of the buffer the grid has taken in.
    seen_reloads: u64,
    preview_open: bool,
    focus_handle: FocusHandle,
    _observe_state: Subscription,
    _observe_table: Option<Subscription>,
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
            editor: None,
            pending_fetch: None,
            seen_reloads: 0,
            preview_open: false,
            focus_handle: cx.focus_handle(),
            _observe_state: observe_state,
            _observe_table: None,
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

    #[cfg(any(test, feature = "scenarios"))]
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
    pub fn apply_window(
        &mut self,
        start: u64,
        rows: Vec<Vec<Value>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fetched = self.take_fetched_row(start, &rows, window, cx);
        // @NOTE: a one-row fetch of the first window would shrink that window in the cache.
        let total_rows = self
            .state
            .read(cx)
            .browse(self.browse)
            .map_or(0, |m| m.row_count());
        if fetched && (!start.is_multiple_of(200) || total_rows > 1) {
            return;
        }
        let Some((_, table)) = &self.table else {
            return;
        };
        table.update(cx, |table, cx| {
            table.delegate_mut().apply_window(start, rows);
            cx.notify();
        });
    }

    /// Reloads the table. A reload moves rows, so staged changes are discarded first, after
    /// asking.
    pub fn refresh_asking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending = self.state.read(cx).staged_change_count(self.browse);
        if pending == 0 {
            self.refresh(cx);
            return;
        }
        let panel = cx.entity();
        discard_alert::open(
            "Discard the changes and reload?",
            pending,
            "Discard and reload",
            move |_, cx| panel.update(cx, |panel, cx| panel.refresh(cx)),
            window,
            cx,
        );
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.pending_fetch = None;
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
                    .cell_selectable(true)
                    .row_header(false)
            });
            self.cancel_pending_edit(window, cx);
            self._observe_table = Some(cx.subscribe_in(
                &table,
                window,
                |panel, _, event: &TableEvent, window, cx| {
                    if matches!(event, TableEvent::DoubleClickedCell(..)) {
                        panel.start_edit(None, window, cx);
                    }
                },
            ));
            // @NOTE: the panel held the focus while there was no grid yet.
            if self.focus_handle.is_focused(window) {
                table.focus_handle(cx).focus(window, cx);
            }
            self.table = Some((result, table));
        }
        let total = model.row_count();
        if model.reloads != self.seen_reloads {
            self.seen_reloads = model.reloads;
            if let Some((_, table)) = &self.table {
                table.update(cx, |table, cx| {
                    table.delegate_mut().reload(total, cx);
                    cx.notify();
                });
            }
        }
        if let Some((_, table)) = &self.table {
            table.update(cx, |table, cx| {
                if table.delegate().total_rows() == total {
                    return;
                }
                table.delegate_mut().set_total_rows(total, cx);
                cx.notify();
            });
        }
        let can_edit = self.state.read(cx).browse_can_edit(self.browse);
        if !can_edit && self.is_editing() {
            self.cancel_edit(window, cx);
        }
        if model.preview.is_some() && !self.preview_open {
            self.open_preview(window, cx);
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
        let offers_all_columns = model.offers_all_columns_key();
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
                .on_click(cx.listener(|panel, _, window, cx| panel.refresh_asking(window, cx)))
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
            .children(offers_all_columns.then(|| {
                div().debug_selector(|| "browse-all-columns".to_string()).child(
                    Button::new("browse-all-columns")
                        .label("Edit using all columns as key…")
                        .tooltip("Match rows by every column; edits that match several rows are rolled back")
                        .xsmall()
                        .ghost()
                        .on_click(cx.listener(|panel, _, window, cx| {
                            panel.confirm_all_columns_key(window, cx);
                        })),
                )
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

impl BrowsePanel {
    fn confirm_all_columns_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let browse = self.browse;
        window.open_alert_dialog(cx, move |alert, _, _| {
            let state = state.clone();
            alert
                .title("Edit using all columns as key?")
                .description(
                    "This table has no primary key or unique index, so a row is found by \
                     matching every column. If several rows are identical the edit matches \
                     all of them and is rolled back. This applies to this tab only.",
                )
                .confirm()
                .ok_text("Edit using all columns")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    state.update(cx, |state, cx| {
                        state.enable_all_columns_key(browse);
                        cx.notify();
                    });
                    true
                })
        });
    }

    /// The edit toolbar and the count of staged changes (docs/PROJECT.md 13.9).
    fn render_edit_bar(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let state = self.state.read(cx);
        let model = state.browse(self.browse)?;
        if !model.can_edit() {
            return None;
        }
        let can_edit = state.browse_can_edit(self.browse);
        let counts = model.staging.counts();
        let pending = counts.total();
        let can_send = can_edit && pending > 0;
        let busy = model.is_busy();
        let summary = if pending == 0 {
            "No pending changes".to_string()
        } else {
            format!(
                "{pending} pending: {} updated, {} inserted, {} deleted",
                counts.updated, counts.inserted, counts.deleted
            )
        };
        let summary_color = if pending == 0 {
            cx.theme().muted_foreground
        } else {
            cx.theme().warning
        };
        let button = |id: &'static str, label: &'static str, tip: &'static str, enabled: bool| {
            Button::new(id)
                .label(label)
                .tooltip(tip)
                .xsmall()
                .ghost()
                .disabled(!enabled)
        };
        Some(
            h_flex()
                .h(px(26.0))
                .px_3()
                .gap_1()
                .flex_shrink_0()
                .items_center()
                .text_xs()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    button(
                        "browse-add-row",
                        "Add row",
                        "Add a row of defaults at the top",
                        can_edit,
                    )
                    .on_click(cx.listener(|panel, _, window, cx| panel.add_row(window, cx))),
                )
                .child(
                    button(
                        "browse-delete-row",
                        "Delete row",
                        "Mark the selected row for deletion",
                        can_edit,
                    )
                    .on_click(cx.listener(|panel, _, window, cx| panel.delete_row(window, cx))),
                )
                .child(
                    button(
                        "browse-set-null",
                        "Set NULL",
                        "Set the selected cell to NULL",
                        can_edit,
                    )
                    .on_click(cx.listener(|panel, _, window, cx| panel.set_cell_null(window, cx))),
                )
                .child(
                    button(
                        "browse-set-default",
                        "Default",
                        "Use the column default in a new row",
                        can_edit,
                    )
                    .on_click(
                        cx.listener(|panel, _, window, cx| panel.set_cell_default(window, cx)),
                    ),
                )
                .child(
                    button(
                        "browse-revert-row",
                        "Revert row",
                        "Undo the changes of the selected row",
                        can_edit,
                    )
                    .on_click(cx.listener(|panel, _, window, cx| panel.revert_row(window, cx))),
                )
                .child(div().w(px(8.0)))
                .child(
                    button(
                        "browse-preview",
                        "Preview",
                        "Show the SQL the changes would run",
                        can_send,
                    )
                    .on_click(
                        cx.listener(|panel, _, window, cx| panel.preview_changes(window, cx)),
                    ),
                )
                .child(
                    div().debug_selector(|| "browse-apply".to_string()).child(
                        button(
                            "browse-apply",
                            "Apply",
                            "Apply the changes in one transaction (Ctrl+S)",
                            can_send,
                        )
                        .on_click(
                            cx.listener(|panel, _, window, cx| panel.apply_changes(window, cx)),
                        ),
                    ),
                )
                .child(
                    button(
                        "browse-discard",
                        "Discard all",
                        "Throw the staged changes away",
                        pending > 0 && !busy,
                    )
                    .on_click(
                        cx.listener(|panel, _, window, cx| panel.discard_changes(window, cx)),
                    ),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .debug_selector(|| "browse-pending".to_string())
                        .text_color(summary_color)
                        .child(SharedString::from(summary)),
                )
                .into_any_element(),
        )
    }

    /// Typing on a selected cell starts an edit with what was typed.
    fn on_grid_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing() {
            return;
        }
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function {
            return;
        }
        let Some(typed) = keystroke.key_char.clone() else {
            return;
        };
        if typed.chars().any(char::is_control) {
            return;
        }
        self.start_edit(Some(typed), window, cx);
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

    /// @NOTE: the tab's close button goes away while changes are staged; Ctrl+W asks first.
    fn closable(&self, cx: &App) -> bool {
        self.state.read(cx).staged_change_count(self.browse) == 0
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
        let state = self.state.read(cx);
        let title = state.browse(self.browse)?.title();
        let pending = state.staged_change_count(self.browse);
        if pending == 0 {
            return Some(title.into());
        }
        Some(format!("{title} ({pending})").into())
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
        let edit_bar = self.render_edit_bar(cx);
        let body = match &self.table {
            Some((_, table)) => div()
                .flex_1()
                .min_h_0()
                .key_context(BROWSE_GRID_CONTEXT)
                .on_action(cx.listener(|panel, _: &Escape, window, cx| {
                    panel.cancel_edit(window, cx);
                }))
                .on_action(
                    cx.listener(|panel, _: &crate::actions::EditCell, window, cx| {
                        panel.start_edit(None, window, cx);
                    }),
                )
                .on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
                    panel.on_grid_key(event, window, cx);
                }))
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
        root.child(strip).children(edit_bar).child(body)
    }
}
