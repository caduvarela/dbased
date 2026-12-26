use dbased_commands::{ResultId, ResultStatus, Value};
use gpui::{
    App, AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, WeakEntity, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, FocusableExt as _, Sizable as _,
    dock::{BasePanel, Panel, PanelEvent},
    h_flex,
    input::Copy,
    table::{DataTable, TableDelegate as _, TableEvent, TableState},
    v_flex,
};
use gpui_kit_assets::IconName;

use crate::{
    cell_copy::CellCopy,
    client::{self, CommandSink},
    export_dialog::{self, ExportDialog},
    grid::GridDelegate,
    menus::{self, EntryState},
    popup::Popup,
    registry::{self, ActionId},
    smooth_scroll::{Scrolled, SmoothScroll},
    state::{ResultModel, UiState},
    toolbar,
};

/// One result tab: a status strip over a virtual grid, or a message for statements
/// that return no rows (docs/PROJECT.md 9.2).
pub struct ResultPanel {
    result: ResultId,
    state: Entity<UiState>,
    sink: CommandSink,
    table: Option<Entity<TableState<GridDelegate>>>,
    focus_handle: FocusHandle,
    smooth_scroll: SmoothScroll,
    /// Whether this is the displayed tab of its dock group.
    shown: bool,
    export_dialog: WeakEntity<ExportDialog>,
    copy: CellCopy,
    context_menu: Option<Popup>,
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
        let observe_state = cx.observe(&state, |panel, _, cx| panel.sync_from_state(cx));
        let table = grid_for(result, &state, &sink, window, cx);
        let observe_table = table.as_ref().map(|table| {
            cx.subscribe_in(table, window, |panel, _, event: &TableEvent, window, cx| {
                if let TableEvent::RightClickedCell(row, column) = *event {
                    panel.open_context_menu(row, column, window, cx);
                }
            })
        });
        let mut panel = Self {
            result,
            state,
            sink,
            table,
            focus_handle: cx.focus_handle(),
            smooth_scroll: SmoothScroll::new(cx),
            shown: false,
            export_dialog: WeakEntity::new_invalid(),
            copy: CellCopy::default(),
            context_menu: None,
            _observe_state: observe_state,
            _observe_table: observe_table,
        };
        panel.sync_from_state(cx);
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

    pub fn table(&self) -> Option<&Entity<TableState<GridDelegate>>> {
        self.table.as_ref()
    }

    /// Fits every column to its content, as a double-click on each resize handle would.
    pub fn autosize_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(table) = &self.table else {
            return;
        };
        table.update(cx, |table, cx| {
            let column_count = table.delegate().columns_count(cx);
            for column_index in 0..column_count {
                table.fit_col(column_index, window, cx);
            }
        });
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
        let dialog = export_dialog::open(state, sink, origin, window, cx);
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
    pub fn apply_window(&mut self, start: u64, rows: Vec<Vec<Value>>, cx: &mut Context<Self>) {
        let Some(table) = &self.table else {
            return;
        };
        let copied = self.copy.take(start, &rows, cx);
        // @NOTE: a one-row fetch of a window's first row would shrink that window in the cache.
        if copied && table.read(cx).delegate().total_rows() > 1 {
            return;
        }
        table.update(cx, |table, cx| {
            table.delegate_mut().apply_window(start, rows);
            cx.notify();
        });
    }

    fn copy_cell(&mut self, cx: &mut Context<Self>) {
        if let Some(table) = &self.table {
            self.copy.copy_selected(table, &self.sink, &self.state, cx);
        }
    }

    /// Selects the cell under the pointer and offers what can be done with the result.
    fn open_context_menu(
        &mut self,
        row: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(table) = &self.table else {
            return;
        };
        table.update(cx, |table, cx| table.set_selected_cell(row, column, cx));
        let focus = table.focus_handle(cx);
        let entries = [
            EntryState::new(ActionId::Copy, true),
            EntryState::new(ActionId::AutosizeColumns, true),
            EntryState::new(ActionId::ExportCsv, self.can_export(cx)),
        ];
        let target = focus.clone();
        let popup = Popup::open(
            focus,
            move |menu| {
                entries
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

    fn sync_from_state(&mut self, cx: &mut Context<Self>) {
        let Some(total) = self
            .state
            .read(cx)
            .result(self.result)
            .map(ResultModel::row_count)
        else {
            return;
        };
        if let Some(table) = &self.table {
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

impl ResultPanel {
    fn render_actions(&self, exportable: bool, cx: &mut Context<Self>) -> Div {
        let export = exportable.then(|| {
            toolbar::tagged(
                "export-csv",
                toolbar::icon_button("export-csv", IconName::Download, ActionId::ExportCsv)
                    .xsmall()
                    .on_click(cx.listener(|panel, _, window, cx| panel.open_export(window, cx))),
            )
        });
        let autosize = self.has_grid().then(|| {
            toolbar::icon_button(
                "autosize-columns",
                IconName::MoveHorizontal,
                ActionId::AutosizeColumns,
            )
            .xsmall()
            .on_click(cx.listener(|panel, _, window, cx| panel.autosize_columns(window, cx)))
        });
        h_flex().gap_1().children(autosize).children(export)
    }
}

fn grid_for(
    result: ResultId,
    state: &Entity<UiState>,
    sink: &CommandSink,
    window: &mut Window,
    cx: &mut Context<ResultPanel>,
) -> Option<Entity<TableState<GridDelegate>>> {
    let columns = {
        let model = state.read(cx).result(result)?;
        if !model.has_grid() {
            return None;
        }
        model.columns.clone()
    };
    let delegate = GridDelegate::new(result, &columns, sink.clone(), state.clone());
    Some(cx.new(|cx| {
        TableState::new(delegate, window, cx)
            .sortable(false)
            .col_movable(false)
            .loop_selection(false)
            .cell_selectable(true)
            .row_header(false)
    }))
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

    fn set_active(&mut self, active: bool, _window: &mut Window, _cx: &mut Context<Self>) {
        self.shown = active;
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

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for ResultPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(model) = self.state.read(cx).result(self.result).cloned() else {
            return v_flex().size_full().into_any_element();
        };
        let status_color = match model.status() {
            Some(ResultStatus::Failed) => cx.theme().danger,
            Some(ResultStatus::Cancelled | ResultStatus::Truncated) => cx.theme().warning,
            _ => cx.theme().muted_foreground,
        };
        let strip = toolbar::strip(cx)
            .h(px(30.0))
            .px_2()
            .text_color(status_color)
            .justify_between()
            .child(SharedString::from(model.status_line()))
            .child(self.render_actions(model.exportable_origin().is_some(), cx));
        let body = match &self.table {
            Some(table) => div()
                .flex_1()
                .min_h_0()
                .on_action(cx.listener(|panel, _: &Copy, _, cx| panel.copy_cell(cx)))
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
            None => message_body(&model, cx).into_any_element(),
        };
        let rollback = self
            .state
            .read(cx)
            .rollback_notice(self.result)
            .map(|notice| {
                div()
                    .debug_selector(|| "rolled-back-notice".to_string())
                    .px_3()
                    .py_1()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(cx.theme().warning)
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(SharedString::from(notice))
            });
        let mut root = v_flex().size_full().bg(cx.theme().background);
        // @NOTE: a grid tracks its own focus; without one the panel has to.
        if self.table.is_none() {
            root = root.track_focus(&self.focus_handle);
        }
        let context_menu = self.context_menu.as_ref().map(|popup| popup.element(cx));
        root.child(strip)
            .children(rollback)
            .child(body)
            .children(context_menu)
            .into_any_element()
    }
}

fn message_body(model: &ResultModel, cx: &App) -> impl IntoElement {
    let mut lines = Vec::new();
    if let Some(error) = model
        .outcome
        .as_ref()
        .and_then(|outcome| outcome.error.as_ref())
    {
        lines.push(error.message.clone());
        lines.extend(error.detail.clone());
        lines.extend(
            error
                .hint
                .clone()
                .map(|hint| tr!("common.hint", hint = hint)),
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
}

impl Render for ResultsPlaceholder {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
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
