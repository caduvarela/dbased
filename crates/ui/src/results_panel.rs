use dbased_commands::{CopyFormat, LimitKey, ResultId, ResultStatus, Value};
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    SharedString, Styled as _, Subscription, WeakEntity, Window, div,
};
use gpui_component::{
    ActiveTheme as _,
    dock::{BasePanel, Panel, PanelEvent},
    input::Copy,
    v_flex,
};

use crate::value_panel::{Host, Source, ValuePanel, ViewerSlot};
use crate::{
    client::{self, CommandSink},
    export_dialog::{self, ExportDialog},
    grid::{Grid, GridDelegate},
    grid_copy::{self, GridCopy, StripTexts, copy_as_entries},
    key_menu::add_key_entries,
    menus::{self, EntryState},
    popup::Popup,
    registry::{self, ActionId},
    smooth_scroll::SmoothScroll,
    state::{ResultModel, UiState},
};

mod following;
mod result_bar;
mod rows;

use rows::listen_to;

/// One result tab: a virtual grid, or a message for statements that return no rows
/// (docs/PROJECT.md 9.2). Its status and buttons sit in the tab row (25.1).
pub struct ResultPanel {
    result: ResultId,
    state: Entity<UiState>,
    sink: CommandSink,
    table: Option<Entity<Grid>>,
    /// How many replacements of the rows the grid has taken in.
    seen_replaced: u64,
    /// The same for the times they were moved by a sort.
    seen_reorders: u64,
    focus_handle: FocusHandle,
    smooth_scroll: SmoothScroll,
    /// Whether this is the displayed tab of its dock group.
    shown: bool,
    export_dialog: WeakEntity<ExportDialog>,
    copy: GridCopy,
    context_menu: Option<Popup>,
    viewer: ViewerSlot,
    keys: following::ResultLinks,
    _observe_state: Subscription,
    _observe_table: Option<Subscription>,
}

impl ResultPanel {
    pub fn new(
        result: ResultId,
        state: Entity<UiState>,
        sink: CommandSink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe_state = cx.observe_in(&state, window, |panel, _, window, cx| {
            panel.sync_from_state(window, cx);
        });
        let table = grid_for(result, &state, &sink, window, cx);
        let observe_table = table.as_ref().map(|table| listen_to(table, window, cx));
        let mut panel = Self {
            result,
            state,
            sink,
            table,
            seen_replaced: 0,
            seen_reorders: 0,
            focus_handle: cx.focus_handle(),
            smooth_scroll: SmoothScroll::new(cx),
            shown: false,
            export_dialog: WeakEntity::new_invalid(),
            copy: GridCopy::default(),
            context_menu: None,
            viewer: ViewerSlot::default(),
            keys: Default::default(),
            _observe_state: observe_state,
            _observe_table: observe_table,
        };
        panel.sync_from_state(window, cx);
        panel
    }

    pub fn result(&self) -> ResultId {
        self.result
    }

    pub fn is_shown(&self) -> bool {
        self.shown
    }

    pub fn has_grid(&self) -> bool {
        self.table.is_some()
    }

    pub fn table(&self) -> Option<&Entity<Grid>> {
        self.table.as_ref()
    }

    /// Fits every column to its content, as a double-click on each resize handle would.
    pub fn autosize_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(table) = &self.table else {
            return;
        };
        table.update(cx, |table, cx| table.autosize_columns(window, cx));
    }

    pub fn can_export(&self, cx: &App) -> bool {
        self.state.read(cx).export_origin(self.result).is_some()
    }

    /// Opens the export dialog for the statement behind this result, if it can be exported.
    pub fn open_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(origin) = self.state.read(cx).export_origin(self.result).cloned() else {
            return;
        };
        let state = self.state.clone();
        let sink = self.sink.clone();
        let dialog = export_dialog::open(state, sink, origin, Some(self.result), window, cx);
        self.export_dialog = dialog.downgrade();
    }

    #[cfg(test)]
    pub fn export_context(&self) -> (Entity<UiState>, CommandSink) {
        (self.state.clone(), self.sink.clone())
    }

    #[cfg(test)]
    pub fn export_dialog(&self) -> Option<Entity<ExportDialog>> {
        self.export_dialog.upgrade()
    }

    /// Gives keyboard focus to the grid, or to the message when there is none.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let handle = match &self.table {
            Some(table) => table.focus_handle(cx),
            None => self.focus_handle.clone(),
        };
        handle.focus(window, cx);
    }

    #[cfg(test)]
    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        match &self.table {
            Some(table) => table.focus_handle(cx).is_focused(window),
            None => self.focus_handle.is_focused(window),
        }
    }

    /// Stores a window the Core sent in answer to a `FetchRows`.
    pub fn apply_window(
        &mut self,
        start: u64,
        rows: Vec<Vec<Value>>,
        whole: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(table) = self.table.clone() else {
            return;
        };
        // @NOTE: a copy asks for the whole row; the grid's windows come cut.
        let copied = whole && self.copy.take(start, &rows, cx);
        let jumped = !copied && whole && self.take_jump_row(start, &rows, cx);
        // @NOTE: a one-row fetch of a window's first row would shrink that window in the cache.
        if (copied || jumped) && table.read(cx).delegate(cx).total_rows() > 1 {
            return;
        }
        table.update(cx, |table, cx| {
            let characters = self.state.read(cx).limits.count(LimitKey::CellCharacters);
            table.update_delegate(cx, |delegate, _| {
                delegate.apply_window(start, rows, characters)
            });
        });
    }

    fn copy_cell(&mut self, cx: &mut Context<Self>) {
        if let Some(table) = &self.table {
            self.copy.copy_selected(table, &self.sink, &self.state, cx);
        }
    }

    pub fn copy_as(&mut self, format: CopyFormat, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(table) = &self.table {
            self.copy
                .copy_as(table, format, &self.sink, &self.state, cx);
        }
    }

    pub fn open_copy_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(table) = &self.table else {
            return;
        };
        let close = |panel: &mut Self, cx: &mut Context<Self>| {
            panel.context_menu = None;
            cx.notify();
        };
        self.context_menu = grid_copy::open_copy_menu(table, &self.state, close, window, cx);
        cx.notify();
    }

    /// What the strip says about the selection of the grid.
    pub fn strip_texts(&self, cx: &App) -> StripTexts {
        let Some(table) = &self.table else {
            return StripTexts::default();
        };
        let model = self.state.read(cx).result(self.result);
        let truncated = model.is_some_and(|model| model.status() == Some(ResultStatus::Truncated));
        grid_copy::strip_texts(table, truncated, false, cx)
    }

    /// Offers what can be done with the selection and the result.
    fn open_context_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(table) = &self.table else {
            return;
        };
        let focus = table.focus_handle(cx);
        let others = [
            EntryState::new(ActionId::AutosizeColumns, true),
            EntryState::new(ActionId::ExportResult, self.can_export(cx)),
            EntryState::new(ActionId::ShowValue, true),
            EntryState::new(ActionId::SaveValueAs, true),
        ];
        let grid = table.read(cx);
        let formats = copy_as_entries(&grid.selection(cx), grid.delegate(cx).extent(cx));
        let target = focus.clone();
        let keys = self.key_entries(cx);
        let panel = cx.weak_entity();
        let popup = Popup::open_with(
            focus,
            move |menu, window, cx| {
                let menu = match &keys {
                    Some(keys) => add_key_entries(menu, keys, panel, &target, window, cx),
                    None => menu,
                };
                let copy = EntryState::new(ActionId::Copy, true);
                let menu = menus::entry(menu, copy, &target);
                let opener = EntryState::new(ActionId::CopyAs, true);
                let menu = menus::submenu(menu, opener, formats, &target, window, cx);
                others
                    .into_iter()
                    .fold(menu, |menu, state| menus::entry(menu, state, &target))
            },
            |panel: &mut Self, cx| {
                panel.context_menu = None;
                cx.notify();
            },
            window,
            cx,
        );
        self.context_menu = Some(popup.at(window.mouse_position()));
        cx.notify();
    }

    fn tab_title(&self, cx: &App) -> String {
        let state = self.state.read(cx);
        let Some(result) = state.result(self.result) else {
            return tr!("result.panel");
        };
        let tab_title = state
            .tabs
            .get(result.tab)
            .map(|tab| tab.title.clone())
            .unwrap_or_default();
        format!("{tab_title} · {}", result.title())
    }
}

fn grid_for(
    result: ResultId,
    state: &Entity<UiState>,
    sink: &CommandSink,
    window: &mut Window,
    cx: &mut Context<ResultPanel>,
) -> Option<Entity<Grid>> {
    let columns = {
        let model = state.read(cx).result(result)?;
        if !model.has_grid() {
            return None;
        }
        model.columns.clone()
    };
    let delegate = GridDelegate::new(result, &columns, sink.clone(), state.clone());
    Some(cx.new(|cx| Grid::new(delegate, window, cx)))
}

impl EventEmitter<PanelEvent> for ResultPanel {}

impl Focusable for ResultPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for ResultPanel {
    fn panel_name(&self) -> &'static str {
        "result"
    }

    fn zoomable(&self, _cx: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = active;
        if !active {
            self.viewer.drop_panel(window, cx);
        }
    }

    fn on_removed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let commands = self
            .state
            .update(cx, |state, _| state.release_result(self.result));
        client::dispatch(&self.sink, &self.state, commands, cx);
    }
}

impl Panel for ResultPanel {
    fn tab_name(&self, cx: &App) -> Option<SharedString> {
        Some(self.tab_title(cx).into())
    }

    fn title(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        SharedString::from(self.tab_title(cx))
    }

    fn title_suffix(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        self.render_bar(cx)
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for ResultPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(model) = self.state.read(cx).result(self.result).cloned() else {
            return v_flex().size_full().into_any_element();
        };
        let body = match &self.table {
            Some(table) => {
                grid_copy::listen_to_copy_as(div(), cx, Self::copy_as, Self::open_copy_menu)
                    .flex_1()
                    .min_h_0()
                    .on_action(cx.listener(|panel, _: &Copy, _, cx| panel.copy_cell(cx)))
                    .child(self.smooth_scroll.wrap(
                        table.read(cx).scrolled(cx),
                        table.read(cx).view_id(),
                        table.read(cx).element(),
                    ))
                    .into_any_element()
            }
            None => message_body(&model, cx).into_any_element(),
        };
        let body = self.beside_value(body, window, cx);
        let notices = self.render_notices(&model, cx);
        let mut root = v_flex().size_full().bg(cx.theme().background);
        // @NOTE: a grid tracks its own focus; without one the panel has to.
        if self.table.is_none() {
            root = root.track_focus(&self.focus_handle);
        }
        let context_menu = self.context_menu.as_ref().map(|popup| popup.element(cx));
        root.children(notices)
            .child(body)
            .children(context_menu)
            .into_any_element()
    }
}

impl ResultPanel {
    fn beside_value(
        &mut self,
        body: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(grid) = &self.table else {
            self.viewer.drop_panel(window, cx);
            return body;
        };
        let host = Host {
            source: Source::Result(self.result),
            grid,
            state: &self.state,
            sink: &self.sink,
        };
        self.viewer.wrap(host, body, window, cx)
    }

    pub(super) fn toggle_value(&mut self, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.toggle_value_viewer(cx));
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

fn message_body(model: &ResultModel, cx: &App) -> impl IntoElement {
    let mut lines = Vec::new();
    if let Some(error) = model
        .outcome
        .as_ref()
        .and_then(|outcome| outcome.error.as_ref())
    {
        // @NOTE: the whole line, since the tab row only says that it failed.
        lines.push(model.notice().unwrap_or_else(|| error.message.clone()));
        lines.extend(error.detail.clone());
        lines.extend(
            error
                .hint
                .clone()
                .map(|hint| tr!("common.hint", hint = crate::i18n::hint_text(&hint))),
        );
    }
    let mut body = v_flex()
        .flex_1()
        .p_3()
        .gap_1()
        .text_sm()
        .text_color(cx.theme().foreground);
    for line in lines {
        body = body.child(SharedString::from(line));
    }
    body
}

/// Holds the bottom dock open, and says what goes there, while no result exists.
pub struct ResultsPlaceholder {
    focus_handle: FocusHandle,
}

impl ResultsPlaceholder {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
        }
    }
}

impl EventEmitter<PanelEvent> for ResultsPlaceholder {}

impl Focusable for ResultsPlaceholder {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for ResultsPlaceholder {
    fn panel_name(&self) -> &'static str {
        "results-placeholder"
    }

    fn closable(&self, _cx: &App) -> bool {
        false
    }

    fn zoomable(&self, _cx: &App) -> bool {
        false
    }
}

impl Panel for ResultsPlaceholder {
    fn tab_name(&self, _cx: &App) -> Option<SharedString> {
        Some(crate::i18n::text("result.panel").into())
    }

    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        crate::i18n::text("result.panel")
    }

    fn title_suffix(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        Some(result_bar::empty_bar())
    }

    // @NOTE: the library pads a lone tab's panel too, which would put it below a result's.
    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for ResultsPlaceholder {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .debug_selector(|| "results-placeholder".to_string())
            .size_full()
            .items_center()
            .justify_center()
            .gap_1()
            .bg(cx.theme().background)
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(crate::i18n::text("result.empty"))
            .child(
                div()
                    .text_xs()
                    .child(SharedString::from(registry::tooltip(ActionId::RunCurrent))),
            )
    }
}
