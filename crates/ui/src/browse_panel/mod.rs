use std::{collections::HashMap, sync::Arc};

use dbased_commands::{BrowseId, ConnectionId, Details, Environment, LimitKey, ResultId, Value};
use gpui::{
    AnyElement, App, AppContext as _, Bounds, ClickEvent, Context, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    WeakEntity, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::ButtonVariants as _,
    dock::{BasePanel, Panel, PanelEvent, TabGroup},
    input::{Copy, Escape},
    v_flex,
};

use crate::value_panel::{Host, Source, ValuePanel, ViewerSlot};
use crate::{
    actions::BROWSE_GRID_CONTEXT,
    client::{self, CommandSink},
    discard_alert, environment,
    grid::{Grid, GridDelegate, GridEvent},
    grid_copy::{self, GridCopy},
    modal,
    moved_panel::Placed,
    popup::Popup,
    smooth_scroll::SmoothScroll,
    state::GridSelection,
    state::{DetailView, UiState},
    toolbar,
};

mod context_menu;
mod copying;
mod data_toolbar;
mod details;
mod details_list;
mod details_text;
mod editing;
mod following;
mod preview;
mod rows;
mod total;
mod views;

pub use details::{DetailsEvent, DetailsPane};

use editing::{CellEditor, PendingEdit};

/// One browse tab: a table or view read in portions (docs/PROJECT.md 13.1, 13.9). The grid
/// is the one of query results; the browse adds the key marks, the read-only reason and
/// the load-more handshake.
pub struct BrowsePanel {
    placed: Placed,
    browse: BrowseId,
    state: Entity<UiState>,
    sink: CommandSink,
    /// The grid, with the result it was made for: a refresh brings a new result.
    table: Option<(ResultId, Entity<Grid>)>,
    /// The text field over the cell being edited, if any.
    editor: Option<CellEditor>,
    /// An edit waiting for the full row it starts from.
    pending_fetch: Option<PendingEdit>,
    copy: GridCopy,
    /// How many reloads of the buffer the grid has taken in.
    seen_reloads: u64,
    /// The steps of this tab that are not on screen.
    kept: HashMap<BrowseId, following::KeptStep>,
    /// The keys the grid's arrows come from.
    linked_from: Option<Arc<Details>>,
    /// A jump waiting for the whole row it starts from, at this position.
    pending_jump: Option<(u64, crate::follow::Jump)>,
    preview_open: bool,
    /// The right-click menu of the grid, while it is up.
    context_menu: Option<Popup>,
    viewer: ViewerSlot,
    focus_handle: FocusHandle,
    smooth_scroll: SmoothScroll,
    /// The structure views; Data is the grid above.
    details: Entity<DetailsPane>,
    /// How wide the toolbar was drawn, which decides what its buttons show.
    toolbar_width: Pixels,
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
            copy: GridCopy::default(),
            seen_reloads: 0,
            kept: HashMap::new(),
            linked_from: None,
            pending_jump: None,
            preview_open: false,
            context_menu: None,
            viewer: ViewerSlot::default(),
            focus_handle: cx.focus_handle(),
            placed: Placed::default(),
            smooth_scroll: SmoothScroll::new(cx),
            details,
            toolbar_width: px(0.0),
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

    pub fn table(&self) -> Option<&Entity<Grid>> {
        self.table.as_ref().map(|(_, table)| table)
    }

    /// Fits every column to its content, as a double-click on each resize handle would.
    pub fn autosize_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, table)) = &self.table else {
            return;
        };
        table.update(cx, |table, cx| table.autosize_columns(window, cx));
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
            || self
                .viewer
                .panel()
                .is_some_and(|panel| panel.read(cx).contains_focus(window, cx))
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
        whole: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // @NOTE: a copy and an edit ask for the whole row; the grid's windows come cut.
        let copied = whole && self.copy.take(start, &rows, cx);
        let jumped = !copied && whole && self.take_jump_row(start, &rows, cx);
        let fetched =
            copied || jumped || (whole && self.take_fetched_row(start, &rows, window, cx));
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
            let characters = self.state.read(cx).limits.count(LimitKey::CellCharacters);
            table.update_delegate(cx, |delegate, _| {
                delegate.apply_window(start, rows, characters)
            });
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
            crate::focus::button("browse-load", cx)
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
        self.drop_closed_steps(cx);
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
            let mut delegate =
                GridDelegate::new(result, &columns, self.sink.clone(), self.state.clone())
                    .with_browse(self.browse, model.key_columns());
            // @NOTE: a refresh reads the same table again, so hidden columns stay hidden.
            if let Some((_, old)) = &self.table {
                let old = old.read(cx).delegate(cx);
                if old.shows(&columns) {
                    for column in old.hidden_columns() {
                        delegate.set_column_hidden(column, true);
                    }
                }
            }
            let table = cx.new(|cx| Grid::new(delegate, window, cx));
            self.cancel_pending_edit(window, cx);
            self.pending_jump = None;
            self.linked_from = None;
            self._observe_table = Some(cx.subscribe_in(
                &table,
                window,
                |panel, _, event: &GridEvent, window, cx| match *event {
                    GridEvent::DoubleClickedCell(..) => panel.edit_or_show(window, cx),
                    GridEvent::RightClickedCell(..) => panel.open_context_menu(window, cx),
                    GridEvent::FollowCell {
                        row,
                        column,
                        new_tab,
                    } => panel.follow_cell(row, column, new_tab, window, cx),
                    GridEvent::ReachedColumn(_) => {}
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
            self.copy.forget();
            if let Some((_, table)) = &self.table {
                table.update(cx, |table, cx| {
                    // @NOTE: the positions it held are of other rows now; columns are not.
                    if !matches!(table.selection(cx), GridSelection::Columns { .. }) {
                        table.clear_selection(cx);
                    }
                    table.update_delegate(cx, |delegate, cx| delegate.reload(total, cx));
                });
            }
        }
        if let Some((_, table)) = &self.table {
            table.update(cx, |table, cx| {
                if table.delegate(cx).total_rows() == total {
                    return;
                }
                table.update_delegate(cx, |delegate, cx| delegate.set_total_rows(total, cx));
            });
        }
        self.sync_links(cx);
        if model.preview.is_some() && !self.preview_open {
            self.open_preview(window, cx);
        }
        cx.notify();
    }

    fn render_strip(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let total = self.render_total(cx);
        let count_failure = self.count_failure(cx);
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
        let grid_texts = self.strip_texts(cx);
        let selection = grid_texts.line.map(|line| {
            let shown = SharedString::from(line.clone());
            div()
                .debug_selector(move || format!("browse-selection:{line}"))
                .text_color(muted)
                .child(shown)
        });
        let copy_problem = grid_texts.problem.map(|problem| {
            div()
                .debug_selector(|| "copy-notice".to_string())
                .text_color(warning)
                .child(SharedString::from(problem))
        });
        toolbar::strip(cx)
            .px_3()
            .gap_3()
            .child(
                div()
                    .debug_selector(|| "browse-status".to_string())
                    .text_color(status_color)
                    .child(SharedString::from(status)),
            )
            .children(total)
            .children(count_failure)
            .children(selection)
            .children(copy_problem)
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
                    crate::focus::button("browse-all-columns", cx)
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
    pub(crate) fn confirm_all_columns_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let browse = self.browse;
        let agree = crate::i18n::text("browse.all_columns_ok");
        modal::question(agree, window, cx, move |alert, _, _| {
            let state = state.clone();
            alert
                .title(crate::i18n::text("browse.all_columns_title"))
                .description(crate::i18n::text("browse.all_columns_explanation"))
                .on_ok(move |_, _, cx| {
                    state.update(cx, |state, cx| {
                        state.enable_all_columns_key(browse);
                        cx.notify();
                    });
                    true
                })
        });
    }

    #[cfg(test)]
    pub fn is_wheel_moving(&self) -> bool {
        self.smooth_scroll.is_moving()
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

/// A middle click on a tab with something to lose, which must ask first.
pub struct CloseAsked;

impl EventEmitter<CloseAsked> for BrowsePanel {}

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

    fn on_added_to(
        &mut self,
        _group: WeakEntity<TabGroup>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.placed.arrived(window, cx);
    }

    fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !active {
            self.viewer.drop_panel(window, cx);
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
    fn tab_name(&self, _cx: &App) -> Option<SharedString> {
        // @NOTE: the dock draws a name as plain text, and every tab has its icon.
        None
    }

    fn title(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // @NOTE: the dock closes a closable tab on a middle click itself.
        let asks_to_close = !self.closable(cx);
        let state = self.state.read(cx);
        let browse = state.browse(self.browse);
        let connection = browse.and_then(|browse| state.connections.get(browse.connection));
        let name = browse
            .and_then(|browse| state.saved_connection_of_browse(browse))
            .map(|saved| saved.name)
            .unwrap_or_default();
        environment::tab_label(
            connection,
            name.into(),
            self.tab_title(cx),
            self.browse.0,
            cx,
        )
        .id(("browse-tab-title", self.browse.0))
        .debug_selector(|| "browse-tab-title".to_string())
        .when(asks_to_close, |title| {
            title.on_aux_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                if event.is_middle_click() {
                    cx.stop_propagation();
                    cx.emit(CloseAsked);
                }
            }))
        })
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl BrowsePanel {
    fn beside_value(
        &mut self,
        body: AnyElement,
        on_data: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((_, grid)) = self.table.as_ref().filter(|_| on_data) else {
            self.viewer.drop_panel(window, cx);
            return body;
        };
        let host = Host {
            source: Source::Browse(self.browse),
            grid,
            state: &self.state,
            sink: &self.sink,
        };
        self.viewer.wrap(host, body, window, cx)
    }

    pub fn value_panel(&self) -> Option<&Entity<ValuePanel>> {
        self.viewer.panel()
    }

    pub fn placed_value(&self) -> Option<(Entity<ValuePanel>, Bounds<Pixels>)> {
        self.viewer.placed()
    }

    pub fn focus_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.viewer.panel() {
            Some(panel) => panel
                .clone()
                .update(cx, |panel, cx| panel.focus(window, cx)),
            None => self.viewer.focus_when_shown(),
        }
        cx.notify();
    }

    pub fn save_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.viewer.panel() {
            Some(panel) => panel.update(cx, |panel, cx| panel.save_when_ready(window, cx)),
            None => self.viewer.save_when_shown(),
        }
        cx.notify();
    }
}

impl Render for BrowsePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toolbar = self.render_toolbar(cx);
        let on_data = self.view(cx) == DetailView::Data;
        let strip = if on_data {
            self.render_strip(cx)
        } else {
            self.details.read(cx).render_strip(cx)
        };
        let table = self.table.as_ref().filter(|_| on_data);
        let body = match table {
            Some((_, table)) => {
                grid_copy::listen_to_copy_as(div(), cx, Self::copy_as, Self::open_copy_menu)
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
                    .child(self.smooth_scroll.wrap(
                        table.read(cx).scrolled(cx),
                        table.read(cx).view_id(),
                        table.read(cx).element(),
                    ))
                    .into_any_element()
            }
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
        let body = self.beside_value(body, on_data, window, cx);
        let filter_strip = self.render_filter_strip(cx).filter(|_| on_data);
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
        .children(filter_strip)
        .child(body)
        .children(context_menu)
    }
}
