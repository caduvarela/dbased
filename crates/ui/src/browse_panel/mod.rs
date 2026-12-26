use dbased_commands::{BrowseId, ConnectionId, Environment, ResultId, Value};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, FocusableExt as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    dock::{BasePanel, Panel, PanelEvent},
    h_flex,
    input::{Copy, Escape},
    table::{DataTable, TableDelegate as _, TableEvent, TableState},
    v_flex,
};
use gpui_kit_assets::IconName;

use crate::{
    actions::BROWSE_GRID_CONTEXT,
    cell_copy::CellCopy,
    client::{self, CommandSink},
    discard_alert, environment,
    grid::GridDelegate,
    popup::Popup,
    registry::ActionId,
    smooth_scroll::{Scrolled, SmoothScroll},
    state::{DetailView, UiState},
    toolbar,
};

mod context_menu;
mod details;
mod details_list;
mod details_text;
mod editing;
mod preview;
mod views;

pub use details::{DetailsEvent, DetailsPane};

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
    copy: CellCopy,
    /// How many reloads of the buffer the grid has taken in.
    seen_reloads: u64,
    preview_open: bool,
    /// The right-click menu of the grid, while it is up.
    context_menu: Option<Popup>,
    focus_handle: FocusHandle,
    smooth_scroll: SmoothScroll,
    /// The structure views; Data is the grid above.
    details: Entity<DetailsPane>,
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
        let details =
            cx.new(|cx| DetailsPane::new(browse, state.clone(), sink.clone(), window, cx));
        let mut panel = Self {
            browse,
            state,
            sink,
            table: None,
            editor: None,
            pending_fetch: None,
            copy: CellCopy::default(),
            seen_reloads: 0,
            preview_open: false,
            context_menu: None,
            focus_handle: cx.focus_handle(),
            smooth_scroll: SmoothScroll::new(cx),
            details,
            _observe_state: observe_state,
            _observe_table: None,
        };
        panel.sync_from_state(window, cx);
        panel
    }

    pub fn browse(&self) -> BrowseId {
        self.browse
    }

    pub fn details(&self) -> &Entity<DetailsPane> {
        &self.details
    }

    /// The environment of the connection the table is read from.
    fn environment(&self, cx: &App) -> Option<Environment> {
        let state = self.state.read(cx);
        let connection = state.browse(self.browse)?.connection;
        state
            .connections
            .get(connection)?
            .settings
            .environment
            .clone()
    }

    /// The result the grid reads, once the browse is open.
    pub fn result(&self) -> Option<ResultId> {
        self.table.as_ref().map(|(result, _)| *result)
    }

    pub fn has_grid(&self) -> bool {
        self.table.is_some()
    }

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

    /// The table's name, with how many changes wait to be applied.
    fn tab_title(&self, cx: &App) -> SharedString {
        let state = self.state.read(cx);
        let title = state
            .browse(self.browse)
            .map(|model| model.title())
            .unwrap_or_default();
        match state.staged_change_count(self.browse) {
            0 => title.into(),
            pending => format!("{title} ({pending})").into(),
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if self.view(cx) != DetailView::Data {
            self.details
                .update(cx, |details, cx| details.focus(window, cx));
            return;
        }
        let handle = match &self.table {
            Some((_, table)) => table.focus_handle(cx),
            None => self.focus_handle.clone(),
        };
        handle.focus(window, cx);
    }

    /// Whether the keyboard is anywhere in this tab, an open cell included.
    pub fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        let in_grid = self
            .table
            .as_ref()
            .is_some_and(|(_, table)| table.focus_handle(cx).contains_focused(window, cx));
        in_grid
            || self.details.read(cx).is_focused(window, cx)
            || self.focus_handle.contains_focused(window, cx)
    }

    #[cfg(test)]
    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        if self.view(cx) != DetailView::Data {
            return self.details.read(cx).is_focused(window, cx);
        }
        match &self.table {
            Some((_, table)) => table.focus_handle(cx).is_focused(window),
            None => self.focus_handle.is_focused(window),
        }
    }

    fn copy_cell(&mut self, cx: &mut Context<Self>) {
        if let Some((_, table)) = &self.table {
            self.copy.copy_selected(table, &self.sink, &self.state, cx);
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
        let copied = self.copy.take(start, &rows, cx);
        let fetched = self.take_fetched_row(start, &rows, window, cx) || copied;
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

    /// The "Load" of a restored tab, and `Enter` on it (docs/PROJECT.md 18.4).
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let browse = self.browse;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.load_restored_browse(browse)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    fn is_not_loaded(&self, cx: &App) -> bool {
        let state = self.state.read(cx);
        state
            .browse(self.browse)
            .is_some_and(|model| model.not_loaded.is_some())
    }

    fn render_load_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let known = state
            .browse(self.browse)
            .is_some_and(|model| state.connections.get(model.connection).is_some());
        toolbar::tagged(
            "browse-load",
            Button::new("browse-load")
                .label(crate::i18n::text("browse.load"))
                .tooltip(crate::i18n::text("browse.load_tooltip"))
                .small()
                .primary()
                .disabled(!known)
                .on_click(cx.listener(|panel, _, _, cx| panel.load(cx))),
        )
        .into_any_element()
    }

    /// Reloads the table. A reload moves rows, so staged changes are discarded first, after
    /// asking.
    pub fn refresh_asking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        let pending = self.state.read(cx).staged_change_count(self.browse);
        if pending == 0 {
            self.refresh(cx);
            return;
        }
        let panel = cx.entity();
        discard_alert::open(
            crate::i18n::text("confirm.reload_title"),
            pending,
            crate::i18n::text("confirm.reload_ok"),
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
                |panel, _, event: &TableEvent, window, cx| match *event {
                    TableEvent::DoubleClickedCell(..) => panel.start_edit(None, window, cx),
                    TableEvent::RightClickedCell(row, column) => {
                        panel.open_context_menu(row, column, window, cx);
                    }
                    _ => {}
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
        let status_color = if model.failure.is_some() {
            cx.theme().danger
        } else {
            cx.theme().muted_foreground
        };
        let key_label = model.key_label();
        let unknown_connection = model
            .not_loaded
            .as_ref()
            .map(|_| state.browse_connection_name(model));
        let key_missing = model.info.is_some() && model.key_columns().is_empty();
        let read_only = model.read_only_reason();
        let status = model.status_line();
        let offers_all_columns = model.offers_all_columns_key();
        let muted = cx.theme().muted_foreground;
        let warning = cx.theme().warning;
        toolbar::strip(cx)
            .h(px(26.0))
            .px_3()
            .gap_3()
            .child(
                div()
                    .debug_selector(|| "browse-status".to_string())
                    .text_color(status_color)
                    .child(SharedString::from(status)),
            )
            .children(unknown_connection.map(|name| {
                div()
                    .debug_selector(|| "browse-saved-connection".to_string())
                    .text_color(muted)
                    .child(SharedString::from(name))
            }))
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
                toolbar::tagged(
                    "browse-all-columns",
                    Button::new("browse-all-columns")
                        .label(crate::i18n::text("browse.all_columns"))
                        .tooltip(crate::i18n::text("browse.all_columns_tooltip"))
                        .xsmall()
                        .ghost()
                        .on_click(cx.listener(|panel, _, window, cx| {
                            panel.confirm_all_columns_key(window, cx);
                        })),
                )
            }))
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
                .title(crate::i18n::text("browse.all_columns_title"))
                .description(crate::i18n::text("browse.all_columns_explanation"))
                .confirm()
                .ok_text(crate::i18n::text("browse.all_columns_ok"))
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

    /// Reload and the editing actions as icons, and the count of staged changes
    /// (docs/PROJECT.md 13.9). The rarer actions are on the grid's right-click menu.
    fn render_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let bar = self.render_view_words(toolbar::bar(cx), cx);
        let bar = bar.child(toolbar::divider(cx));
        if self.view(cx) != DetailView::Data {
            let buttons = self.details.read(cx).buttons(&self.details, cx);
            return bar.child(div().flex_1()).child(buttons);
        }
        let state = self.state.read(cx);
        let Some(model) = state.browse(self.browse) else {
            return bar;
        };
        if model.not_loaded.is_some() {
            return bar.child(self.render_load_button(cx));
        }
        let connection = model.connection;
        let busy = model.is_busy();
        let editable = model.can_edit();
        let can_edit = state.browse_can_edit(self.browse);
        let counts = model.staging.counts();
        let pending = counts.total();
        let can_send = can_edit && pending > 0;
        let can_discard = pending > 0 && !busy;
        let has_grid = self.has_grid();
        let reload = if state.browse_connected(self.browse) {
            toolbar::tagged(
                "browse-refresh",
                Button::new("browse-refresh")
                    .icon(IconName::RefreshCw)
                    .small()
                    .ghost()
                    .tooltip(crate::i18n::text("browse.reload_tooltip"))
                    .disabled(busy)
                    .on_click(cx.listener(|panel, _, window, cx| panel.refresh_asking(window, cx))),
            )
        } else {
            toolbar::tagged(
                "browse-connect",
                Button::new("browse-connect")
                    .icon(IconName::Plug)
                    .label(crate::i18n::text("common.connect"))
                    .small()
                    .outline()
                    .tooltip(crate::i18n::text("browse.closed_tooltip"))
                    .on_click(cx.listener(move |panel, _, _, cx| panel.connect(connection, cx))),
            )
        };
        let autosize = toolbar::icon_button(
            "browse-autosize",
            IconName::MoveHorizontal,
            ActionId::AutosizeColumns,
        )
        .disabled(!has_grid)
        .on_click(cx.listener(|panel, _, window, cx| panel.autosize_columns(window, cx)));
        let bar = bar.child(reload);
        if !editable {
            return bar.child(div().flex_1()).child(autosize);
        }
        let summary = (pending > 0).then(|| counts.summary());
        bar.child(toolbar::divider(cx))
            .child(
                toolbar::icon_button("browse-add-row", IconName::ListPlus, ActionId::AddRow)
                    .disabled(!can_edit)
                    .on_click(cx.listener(|panel, _, window, cx| panel.add_row(window, cx))),
            )
            .child(
                toolbar::icon_button("browse-delete-row", IconName::ListX, ActionId::DeleteRow)
                    .disabled(!can_edit)
                    .on_click(cx.listener(|panel, _, window, cx| panel.delete_row(window, cx))),
            )
            .child(toolbar::divider(cx))
            .child(
                toolbar::icon_button("browse-preview", IconName::Eye, ActionId::PreviewChanges)
                    .disabled(!can_send)
                    .on_click(
                        cx.listener(|panel, _, window, cx| panel.preview_changes(window, cx)),
                    ),
            )
            .child(toolbar::tagged(
                "browse-apply",
                toolbar::icon_button("browse-apply", IconName::Check, ActionId::ApplyChanges)
                    .label(crate::i18n::text("common.apply"))
                    .when(can_send, |button| button.primary())
                    .disabled(!can_send)
                    .on_click(cx.listener(|panel, _, window, cx| panel.apply_changes(window, cx))),
            ))
            .child(toolbar::tagged(
                "browse-discard",
                toolbar::icon_button("browse-discard", IconName::Undo2, ActionId::DiscardChanges)
                    .disabled(!can_discard)
                    .on_click(
                        cx.listener(|panel, _, window, cx| panel.discard_changes(window, cx)),
                    ),
            ))
            .child(div().flex_1())
            .children(summary.map(|summary| {
                div()
                    .debug_selector(|| "browse-pending".to_string())
                    .text_xs()
                    .text_color(cx.theme().warning)
                    .child(SharedString::from(summary))
            }))
            .child(autosize)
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

    // @NOTE: the close button cannot ask, so it goes away while there is something to lose.
    fn closable(&self, cx: &App) -> bool {
        !self.is_editing() && self.state.read(cx).staged_change_count(self.browse) == 0
    }

    fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !active {
            return;
        }
        let browse = self.browse;
        let commands = self.state.update(cx, |state, cx| {
            state.browses.set_active(browse);
            cx.notify();
            state.load_shown_view(browse)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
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
        // @NOTE: the dock draws a name as plain text, so a tab with a badge has none.
        if self.environment(cx).is_some() {
            return None;
        }
        Some(self.tab_title(cx))
    }

    fn title(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let badge = self
            .environment(cx)
            .map(|environment| environment::tab_badge(&environment, self.browse.0, cx));
        h_flex()
            .gap_1()
            .items_center()
            .children(badge)
            .child(self.tab_title(cx))
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for BrowsePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toolbar = self.render_toolbar(cx);
        let on_data = self.view(cx) == DetailView::Data;
        let strip = if on_data {
            self.render_strip(cx)
        } else {
            self.details.read(cx).render_strip(cx)
        };
        let table = self.table.as_ref().filter(|_| on_data);
        let body = match table {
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
                .on_action(cx.listener(|panel, _: &Copy, _, cx| panel.copy_cell(cx)))
                .on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
                    panel.on_grid_key(event, window, cx);
                }))
                .child(
                    self.smooth_scroll.wrap(
                        Scrolled::table(table, cx),
                        table.entity_id(),
                        DataTable::new(table)
                            .stripe(true)
                            .bordered(false)
                            .focus_ring(false),
                    ),
                )
                .into_any_element(),
            None if !on_data => div()
                .flex_1()
                .min_h_0()
                .child(self.details.clone())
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
        if self.table.is_none() && on_data {
            root = root.track_focus(&self.focus_handle);
        }
        if self.is_not_loaded(cx) && on_data {
            root = root.on_key_down(cx.listener(|panel, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "enter" {
                    panel.load(cx);
                }
            }));
        }
        let context_menu = self.context_menu.as_ref().map(|popup| popup.element(cx));
        root.children(environment::production_rule(
            self.environment(cx).as_ref(),
            cx,
        ))
        .child(toolbar)
        .child(strip)
        .child(body)
        .children(context_menu)
    }
}
