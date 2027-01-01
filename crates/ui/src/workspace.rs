use std::{rc::Rc, sync::Arc};

use dbased_commands::{
    BrowseId, Command, ConnectionId, CopyOutcome, Event, ObjectNames, RequestId, ResultId, TabId,
    TableName, UiLink, Value,
};
use gpui::{
    AnyView, App, AppContext as _, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, StyleRefinement, Styled as _,
    Subscription, Task, WeakEntity, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _,
    dock::{DockArea, DockEvent, DockPlacement, DockSkin, PanelStyle, panel_handle},
    h_resizable, resizable_panel, v_flex,
};

#[cfg(test)]
use crate::grid::Grid;
use crate::{
    actions::{
        CancelExecution, CloseActiveTab, NewTab, NextTab, PreviousTab, RUNNING_CONTEXT, RunAll,
        RunCurrent, WORKSPACE_CONTEXT,
    },
    browse_panel::BrowsePanel,
    client::{self, CommandSink},
    connection_dialog::ConnectionDialog,
    discard_alert,
    editor_panel::{EditorPanel, RunMode},
    explorer_panel::{ExplorerEvent, ExplorerPanel},
    folder_dialog::FolderNameDialog,
    grid_copy,
    history_dialog::HistoryDialog,
    modal,
    parameters_dialog::ParametersDialog,
    password_dialog::PasswordDialog,
    results_panel::{ResultPanel, ResultsPlaceholder},
    routine_panel::RoutinePanel,
    search_box::SearchBox,
    settings::Settings,
    state::{Ask, Departure, DetailView, NameIndex, PendingExecute, UiState},
};

mod background_list;
mod chrome;
mod details_actions;
mod edit_menu;
mod folder_actions;
mod history;
mod indent_status;
mod limits;
mod menu_bar;
mod palette_actions;
mod panels;
mod parameters;
mod preferences;
mod query_files;
mod search_targets;
mod session;
mod tab_cycle;
mod value_layer;
mod value_viewer;
pub use menu_bar::install_native_menus;
#[cfg(all(feature = "perf", target_os = "linux"))]
mod perf;
#[cfg(feature = "scenarios")]
mod scenario;
#[cfg(feature = "scenarios")]
mod scenario_background;
#[cfg(feature = "scenarios")]
mod scenario_details;
#[cfg(feature = "scenarios")]
mod scenario_dialogs;
#[cfg(feature = "scenarios")]
mod scenario_export;
#[cfg(feature = "scenarios")]
mod scenario_grid;
#[cfg(feature = "scenarios")]
mod scenario_groups;
#[cfg(feature = "scenarios")]
mod scenario_keys;
#[cfg(feature = "scenarios")]
mod scenario_parameters;
#[cfg(feature = "scenarios")]
mod scenario_portions;
#[cfg(feature = "scenarios")]
mod scenario_questions;
#[cfg(any(test, feature = "scenarios"))]
// @NOTE: tests use only some of the sessions.
#[cfg_attr(not(feature = "scenarios"), allow(dead_code))]
pub(crate) mod scenario_sessions;
#[cfg(feature = "scenarios")]
mod scenario_share;
#[cfg(feature = "scenarios")]
mod scenario_ssh;
#[cfg(feature = "scenarios")]
mod scenario_tls;
#[cfg(feature = "scenarios")]
mod scenario_transactions;
#[cfg(feature = "scenarios")]
mod scenario_tree;
#[cfg(feature = "scenarios")]
mod scenario_updates;
#[cfg(feature = "scenarios")]
mod scenario_value;
mod title_bar;
mod transactions;
mod updates;
mod zoom;
#[cfg(all(feature = "perf", target_os = "linux"))]
pub use perf::PerfRun;
#[cfg(feature = "scenarios")]
pub use scenario::Scenario;

const EXPLORER_WIDTH: f32 = 280.0;
const EXPLORER_MIN_WIDTH: f32 = 180.0;
const EXPLORER_MAX_WIDTH: f32 = 560.0;
const RESULTS_HEIGHT: f32 = 300.0;

/// The main window's view: title bar with its menu, explorer beside the dock (editor tabs, result tabs) and
/// status bar.
pub struct Workspace {
    state: Entity<UiState>,
    sink: CommandSink,
    dock: Entity<DockArea>,
    _dock_skin: Rc<DockSkin>,
    explorer: Entity<ExplorerPanel>,
    explorer_shown: bool,
    menu: Option<menu_bar::OpenMenu>,
    title_bar: title_bar::TitleBar,
    bars: chrome::Bars,
    placeholder: Entity<ResultsPlaceholder>,
    placeholder_shown: bool,
    editors: Vec<Entity<EditorPanel>>,
    results: Vec<Entity<ResultPanel>>,
    browses: Vec<Entity<BrowsePanel>>,
    routines: Vec<Entity<RoutinePanel>>,
    connection_dialog: WeakEntity<ConnectionDialog>,
    folder_dialog: WeakEntity<FolderNameDialog>,
    password_dialog: WeakEntity<PasswordDialog>,
    #[cfg_attr(not(any(test, feature = "scenarios")), allow(dead_code))]
    parameters_dialog: WeakEntity<ParametersDialog>,
    search_box: WeakEntity<SearchBox>,
    history_dialog: WeakEntity<HistoryDialog>,
    /// The quit confirmation is on screen.
    asking_to_quit: bool,
    transaction_dialogs: transactions::TransactionDialogs,
    focus_handle: FocusHandle,
    settings: Settings,
    /// What the config file holds that could not be used (docs/PROJECT.md Part 24).
    limit_corrections: Vec<dbased_commands::Correction>,
    /// Changes that lower a history limit, until the Core says what they would delete.
    limits_awaiting_count: Vec<(RequestId, Vec<(dbased_commands::LimitKey, u64)>)>,
    /// A zoom not yet written; dropping it cancels the wait.
    pending_zoom_save: Option<Task<()>>,
    session: session::Session,
    background: background_list::Background,
    updates: updates::Updates,
    subscriptions: Vec<Subscription>,
    /// Frames drawn, for the benchmark and tests: the workspace renders on every one.
    #[cfg(any(test, feature = "perf"))]
    draws: u64,
}

impl Workspace {
    pub fn new(link: UiLink, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let UiLink { commands, events } = link;
        let sink = CommandSink::new(commands);
        let state = cx.new(|_| UiState::new());
        let (dock, skin) = DockSkin::dock_area("workspace", Some(1), window, cx);
        skin.set_panel_style(PanelStyle::TabBar, cx);
        skin.set_close_button_visible(true, cx);
        let explorer = cx.new(|cx| ExplorerPanel::new(state.clone(), sink.clone(), cx));
        let placeholder = cx.new(ResultsPlaceholder::new);
        dock.update(cx, |dock, cx| {
            dock.add_panel_view(
                panel_handle(placeholder.clone()),
                DockPlacement::Bottom,
                Some(px(RESULTS_HEIGHT)),
                window,
                cx,
            );
        });
        let session = session::Session::new(EXPLORER_WIDTH, cx);
        let follow_session = session::subscriptions(&session, window, cx);
        // @NOTE: tabs dragged to another place are saved in their new order.
        let observe_dock = cx.subscribe_in(
            &dock,
            window,
            |workspace, _, event: &DockEvent, window, cx| {
                if matches!(event, DockEvent::LayoutChanged) {
                    workspace.observe_session(window, cx);
                    workspace.observe_background(cx);
                }
            },
        );
        let observe_state = cx.observe_in(&state, window, |workspace, _, window, cx| {
            workspace.sync_panels(window, cx);
            workspace.observe_background(cx);
            workspace.observe_session(window, cx);
            workspace.sync_dialogs(window, cx);
            workspace.close_background_under_dialog(window, cx);
            workspace.sync_parameter_dialog(window, cx);
            workspace.sync_query_resave(window, cx);
            workspace.sync_query_conflict(window, cx);
            workspace.sync_transactions(window, cx);
            workspace.sync_updates(window, cx);
            workspace.load_names_of_active_editor(cx);
            workspace.finish_reveal(window, cx);
            cx.notify();
        });
        let observe_explorer = cx.subscribe_in(
            &explorer,
            window,
            |workspace, _, event: &ExplorerEvent, window, cx| {
                workspace.on_explorer_event(*event, window, cx);
            },
        );
        let follow_system = cx.observe_window_appearance(window, |workspace, window, cx| {
            workspace.apply_settings(window.appearance(), cx);
        });
        let weak_workspace = cx.weak_entity();
        let follow_buttons = window.observe_button_layout_changed(move |_, cx| {
            weak_workspace.update(cx, |_, cx| cx.notify()).ok();
        });
        let focus_handle = cx.focus_handle();
        let keep_focus = cx.on_focus_lost(window, Self::recover_focus);
        let weak_workspace = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak_workspace
                .update(cx, |workspace, cx| {
                    workspace.close_window_asking(window, cx)
                })
                .unwrap_or(true)
        });
        let mut workspace = Self {
            state,
            sink,
            dock,
            _dock_skin: skin,
            explorer,
            explorer_shown: true,
            menu: None,
            title_bar: Default::default(),
            bars: chrome::Bars::new(cx),
            placeholder,
            placeholder_shown: true,
            editors: Vec::new(),
            results: Vec::new(),
            browses: Vec::new(),
            routines: Vec::new(),
            connection_dialog: WeakEntity::new_invalid(),
            folder_dialog: WeakEntity::new_invalid(),
            password_dialog: WeakEntity::new_invalid(),
            parameters_dialog: WeakEntity::new_invalid(),
            search_box: WeakEntity::new_invalid(),
            history_dialog: WeakEntity::new_invalid(),
            asking_to_quit: false,
            transaction_dialogs: Default::default(),
            focus_handle,
            settings: Settings::default(),
            limit_corrections: Vec::new(),
            limits_awaiting_count: Vec::new(),
            pending_zoom_save: None,
            session,
            background: Default::default(),
            updates: Default::default(),
            #[cfg(any(test, feature = "perf"))]
            draws: 0,
            subscriptions: vec![
                observe_state,
                observe_explorer,
                observe_dock,
                keep_focus,
                follow_system,
                follow_buttons,
            ],
        };
        workspace.subscriptions.extend(follow_session);
        workspace.pump_events(events, window, cx);
        workspace
    }

    /// Drains the Core's events on GPUI's executor: wait for one, take whatever else is
    /// ready, apply the batch in one update (docs/PROJECT.md 11.3).
    fn pump_events(
        &self,
        events: async_channel::Receiver<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(first) = events.recv().await else {
                    this.update(cx, |workspace, cx| workspace.core_stopped(cx))
                        .ok();
                    return;
                };
                let mut batch = vec![first];
                while let Ok(event) = events.try_recv() {
                    batch.push(event);
                }
                let applied = this.update_in(cx, |workspace, window, cx| {
                    workspace.apply_events(batch, window, cx);
                });
                if applied.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn core_stopped(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.core_stopped();
            cx.notify();
        });
    }

    pub fn apply_events(
        &mut self,
        events: Vec<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut commands = Vec::new();
        for event in events {
            if self.session_answered(&event, window, cx) {
                continue;
            }
            if self.value_answered(&event, window, cx) {
                continue;
            }
            if let Event::HistoryOverLimits { request, entries } = event {
                self.history_over_limits(request, entries, window, cx);
                continue;
            }
            if let Event::RowsWindow {
                result,
                start,
                rows,
                whole,
            } = event
            {
                self.route_rows(result, start, rows, whole, window, cx);
                continue;
            }
            if let Event::RowsCopied { request, outcome } = event {
                self.write_copy(request, outcome, cx);
                continue;
            }
            if let Event::ObjectNamesLoaded {
                request,
                connection,
                names,
            } = event
            {
                self.build_name_index(request, connection, names, cx);
                continue;
            }
            let now = cx.background_executor().now();
            let produced = self.state.update(cx, |state, cx| {
                cx.notify();
                let produced = state.apply(event);
                state.stamp_transactions(now);
                produced
            });
            commands.extend(produced);
        }
        self.open_saved_values(cx);
        self.sync_panels(window, cx);
        self.dispatch(commands, cx);
        cx.notify();
    }

    /// An editor tab on a connected connection has its names before the first letter
    /// (docs/PROJECT.md 15.3).
    fn load_names_of_active_editor(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if state.browses.active().is_some() {
            return;
        }
        let Some(tab) = state.tabs.active_id() else {
            return;
        };
        let command = self
            .state
            .update(cx, |state, _| state.load_missing_names_for(tab));
        self.dispatch(command.into_iter().collect(), cx);
    }

    /// Indexes the names on the background executor, then swaps the index in.
    fn build_name_index(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        names: ObjectNames,
        cx: &mut Context<Self>,
    ) {
        if !self.state.read(cx).names.answers(connection, request) {
            return;
        }
        let build = cx.background_spawn(async move { Arc::new(NameIndex::build(names)) });
        cx.spawn(async move |this, cx| {
            let index = build.await;
            this.update(cx, |workspace, cx| {
                workspace.state.update(cx, |state, cx| {
                    if state.install_name_index(connection, request, index) {
                        cx.notify();
                    }
                });
            })
            .ok();
        })
        .detach();
    }

    fn route_rows(
        &mut self,
        result: ResultId,
        start: u64,
        rows: Vec<Vec<Value>>,
        whole: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.result_panel(result, cx) {
            panel.update(cx, |panel, cx| panel.apply_window(start, rows, whole, cx));
            return;
        }
        let limits = &self.state.read(cx).limits;
        let characters = limits.count(dbased_commands::LimitKey::CellCharacters);
        if let Some(panel) = self.browse_panel_of_result(result, cx) {
            panel.update(cx, |panel, cx| {
                if panel.result() == Some(result) {
                    panel.apply_window(start, rows, whole, window, cx);
                } else {
                    panel.apply_hidden_window(result, start, rows, characters, cx);
                }
            });
        }
    }

    fn write_copy(&mut self, request: RequestId, outcome: CopyOutcome, cx: &mut Context<Self>) {
        let text = self.state.update(cx, |state, cx| {
            cx.notify();
            state.copy_answered(request, outcome)
        });
        if let Some(text) = text {
            grid_copy::write(text, cx);
        }
    }

    fn dispatch(&mut self, commands: Vec<Command>, cx: &mut Context<Self>) {
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    fn on_explorer_event(
        &mut self,
        event: ExplorerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ExplorerEvent::NewConnection => self.open_connection_dialog(None, window, cx),
            ExplorerEvent::Connect(connection) => self.connect(connection, cx),
            ExplorerEvent::Disconnect(connection) => self.disconnect(connection, window, cx),
            ExplorerEvent::NewTab(connection) => self.new_tab_on(connection, cx),
        }
    }

    pub fn connect(&mut self, connection: ConnectionId, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.connect(connection)
        });
        self.dispatch(commands, cx);
    }

    /// Disconnects; with a transaction open it asks first.
    pub fn disconnect(
        &mut self,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave(Departure::Disconnect(connection), window, cx);
    }

    fn disconnect_now(&mut self, connection: ConnectionId, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.disconnect(connection)
        });
        self.dispatch(commands, cx);
    }

    /// Opens `table` in a browse tab, or focuses the one already open (docs/PROJECT.md 13.1).
    pub fn open_table(
        &mut self,
        connection: ConnectionId,
        table: TableName,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_on(connection, table, DetailView::Data, window, cx);
    }

    /// The same on a given view (docs/PROJECT.md 19.1).
    pub fn open_table_on(
        &mut self,
        connection: ConnectionId,
        table: TableName,
        view: DetailView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let already_open = self.state.read(cx).browses.find(connection, &table);
        let opened = self.state.update(cx, |state, cx| {
            cx.notify();
            state.open_table_on(connection, table, view)
        });
        let Some((browse, commands)) = opened else {
            return;
        };
        self.sync_panels(window, cx);
        self.dispatch(commands, cx);
        // @NOTE: a new tab is already on top; adding it to the dock again would double it.
        if already_open.is_some()
            && let Some(panel) = self.browse_panel(browse, cx)
        {
            self.show_browse(&panel, window, cx);
        }
    }

    pub fn run(&mut self, mode: RunMode, window: &mut Window, cx: &mut Context<Self>) {
        self.run_asking(mode, Ask::WhatIsMissing, window, cx);
    }

    fn start_run(&mut self, run: PendingExecute, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.start_run(run)
        });
        self.dispatch(commands, cx);
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.state.read(cx).tabs.active_id() else {
            return;
        };
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.cancel(tab)
        });
        self.dispatch(commands, cx);
    }

    pub fn new_tab(&mut self, cx: &mut Context<Self>) {
        let opened = self.state.update(cx, |state, cx| {
            cx.notify();
            let connection = state.default_connection()?;
            state.open_tab(connection)
        });
        if let Some((_, commands)) = opened {
            self.dispatch(commands, cx);
        }
    }

    fn new_tab_on(&mut self, connection: ConnectionId, cx: &mut Context<Self>) {
        let opened = self.state.update(cx, |state, cx| {
            cx.notify();
            state.open_tab(connection)
        });
        if let Some((_, commands)) = opened {
            self.dispatch(commands, cx);
        }
    }

    pub fn close_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // @NOTE: in a split, the tab being typed in may not be the last one picked.
        let mut editors = self.editors.iter();
        let typed_in = editors.find(|panel| panel.read(cx).is_focused(window, cx));
        if let Some(tab) = typed_in.map(|panel| panel.read(cx).tab()) {
            self.close_tab_asking(tab, window, cx);
            return;
        }
        let mut browses = self.browses.iter();
        let typed_in = browses.find(|panel| panel.read(cx).has_keyboard(window, cx));
        if let Some(browse) = typed_in.map(|panel| panel.read(cx).browse()) {
            self.close_browse_asking(browse, window, cx);
            return;
        }
        if let Some(browse) = self.state.read(cx).browses.active() {
            self.close_browse_asking(browse, window, cx);
            return;
        }
        let Some(tab) = self.state.read(cx).tabs.active_id() else {
            return;
        };
        self.close_tab_asking(tab, window, cx);
    }

    /// Closes an editor tab; with an open transaction it asks first.
    fn close_tab_asking(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(Departure::CloseTab(tab), window, cx);
    }

    fn close_tab_now(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.close_tab(tab)
        });
        self.sync_panels(window, cx);
        self.dispatch(commands, cx);
    }

    /// Whether the window may close at once. When that would lose work it asks first and
    /// closes the window itself on a "yes".
    fn close_window_asking(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.asking_to_quit || self.is_saving_to_quit() {
            return false;
        }
        self.flush_zoom_save(cx);
        self.commit_open_edits(None, window, cx);
        let mut at_risk = self.state.read(cx).work_at_risk(None);
        at_risk.unsaved_texts = self.texts_lost_by_quitting(cx);
        if at_risk.is_empty() {
            return self.save_before_closing(window, cx);
        }
        self.asking_to_quit = true;
        if at_risk.open_transactions > 0 {
            self.ask_to_leave(Departure::Quit, window, cx);
            return false;
        }
        let workspace = cx.weak_entity();
        let closing = cx.weak_entity();
        discard_alert::confirm_then(
            crate::i18n::text("confirm.quit_title"),
            at_risk.consequence(),
            at_risk.quit_label(),
            move |window, cx| {
                let may_close = closing
                    .update(cx, |workspace, cx| {
                        workspace.save_before_closing(window, cx)
                    })
                    .unwrap_or(true);
                if may_close {
                    window.remove_window();
                }
            },
            move |cx| {
                workspace
                    .update(cx, |workspace, _| workspace.asking_to_quit = false)
                    .ok();
            },
            window,
            cx,
        );
        false
    }

    /// Turns what is typed in an open cell into a staged change, so that it is counted
    /// among the work about to be lost.
    fn commit_open_edits(
        &mut self,
        connection: Option<ConnectionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for panel in self.browses.clone() {
            let browse = panel.read(cx).browse();
            let of_connection = self.state.read(cx).browse(browse).is_some_and(|model| {
                connection.is_none_or(|connection| model.connection == connection)
            });
            if of_connection {
                panel.update(cx, |panel, cx| panel.commit_edit(window, cx));
            }
        }
    }

    /// Closes a browse tab; with staged changes it asks before throwing them away.
    pub(super) fn close_browse_asking(
        &mut self,
        browse: BrowseId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.browse_panel(browse, cx) {
            panel.update(cx, |panel, cx| panel.commit_edit(window, cx));
        }
        let pending = self.state.read(cx).staged_change_count(browse);
        if pending == 0 {
            self.close_browse_now(browse, window, cx);
            return;
        }
        let workspace = cx.entity();
        discard_alert::open(
            crate::i18n::text("confirm.close_table_title"),
            pending,
            crate::i18n::text("confirm.close_table_ok"),
            move |window, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.close_browse_now(browse, window, cx);
                });
            },
            window,
            cx,
        );
    }

    fn close_browse_now(&mut self, browse: BrowseId, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.close_browse(browse)
        });
        self.sync_panels(window, cx);
        self.dispatch(commands, cx);
    }
}

impl Workspace {
    pub fn state(&self) -> &Entity<UiState> {
        &self.state
    }
}

#[cfg(any(test, feature = "scenarios"))]
impl Workspace {
    #[cfg(test)]
    pub fn explorer_width(&self) -> f32 {
        self.session.explorer_width
    }

    #[cfg(test)]
    pub fn folder_dialog(&self) -> Option<Entity<FolderNameDialog>> {
        self.folder_dialog.upgrade()
    }

    pub fn connection_dialog(&self) -> Option<Entity<ConnectionDialog>> {
        self.connection_dialog.upgrade()
    }
}

#[cfg(test)]
impl Workspace {
    pub fn export_context(&self) -> (Entity<UiState>, CommandSink) {
        (self.state.clone(), self.sink.clone())
    }

    pub fn is_available_for_test(&self, id: crate::registry::ActionId, cx: &App) -> bool {
        self.is_available(id, cx)
    }

    pub fn dock(&self) -> &Entity<DockArea> {
        &self.dock
    }

    pub fn explorer(&self) -> &Entity<ExplorerPanel> {
        &self.explorer
    }

    pub fn result_tables(&self, cx: &App) -> Vec<Entity<Grid>> {
        let tables = self
            .results
            .iter()
            .filter_map(|panel| panel.read(cx).table());
        tables.cloned().collect()
    }

    pub fn explorer_shown(&self) -> bool {
        self.explorer_shown
    }

    pub fn password_dialog(&self) -> Option<Entity<PasswordDialog>> {
        self.password_dialog.upgrade()
    }

    pub fn search_box(&self) -> Option<Entity<SearchBox>> {
        self.search_box.upgrade()
    }

    pub fn history_dialog(&self) -> Option<Entity<HistoryDialog>> {
        self.history_dialog.upgrade()
    }

    pub fn center_tab_count(&self, cx: &App) -> usize {
        self.dock
            .read(cx)
            .layout(DockPlacement::Center)
            .map_or(0, |tree| tree.panels().count())
    }

    pub fn bottom_dock_open(&self, cx: &App) -> bool {
        self.dock.read(cx).is_dock_open(DockPlacement::Bottom)
    }

    #[cfg(test)]
    pub fn draws(&self) -> u64 {
        self.draws
    }

    pub fn placeholder_shown(&self) -> bool {
        self.placeholder_shown
    }

    pub fn filled_editors(&self, cx: &App) -> usize {
        self.editors
            .iter()
            .filter(|editor| editor.read(cx).is_filled())
            .count()
    }
}

impl Workspace {
    /// The explorer beside the dock. It is not a dock panel: the dock would give it a tab bar
    /// with its own overflow menu above the explorer's header.
    fn render_body(&self, cx: &App) -> impl IntoElement + use<> {
        let explorer = resizable_panel()
            .size(px(self.session.explorer_width))
            .size_range(px(EXPLORER_MIN_WIDTH)..px(EXPLORER_MAX_WIDTH))
            .fixed()
            .visible(self.explorer_shown)
            .child(
                div()
                    .size_full()
                    .border_r_1()
                    .border_color(cx.theme().border)
                    // @NOTE: cached, so that a grid or an editor redrawing does not build the
                    // explorer again; it is drawn anew when it or its tree notifies.
                    .child(
                        AnyView::from(self.explorer.clone())
                            .cached(StyleRefinement::default().size_full()),
                    ),
            );
        h_resizable("workspace-body")
            .with_state(&self.session.explorer_size)
            .child(explorer)
            .child(resizable_panel().child(self.dock.clone()))
    }

    pub fn toggle_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.explorer_shown = !self.explorer_shown;
        self.observe_session(window, cx);
        cx.notify();
    }

    fn show_explorer(&mut self, cx: &mut Context<Self>) {
        self.explorer_shown = true;
        cx.notify();
    }

    /// Closes the window, asking first when that would lose work.
    fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_window_asking(window, cx) {
            window.remove_window();
        }
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, feature = "perf"))]
        {
            self.draws += 1;
        }
        let running = {
            let state = self.state.read(cx);
            state
                .tabs
                .active_id()
                .is_some_and(|tab| state.can_cancel(tab))
        };
        let context = if running {
            format!("{WORKSPACE_CONTEXT} {RUNNING_CONTEXT}")
        } else {
            WORKSPACE_CONTEXT.to_string()
        };
        let body = self.render_body(cx);
        let background_list = self.render_background_list(cx);
        let update_question = self.render_update_question(cx);
        let update_panel = self.render_update_panel(cx);
        let root = v_flex()
            .id("workspace")
            .size_full()
            .key_context(context.as_str())
            .track_focus(&self.focus_handle)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|workspace, _: &RunCurrent, window, cx| {
                workspace.run(RunMode::Current, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &RunAll, window, cx| {
                workspace.run(RunMode::All, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &CancelExecution, _, cx| {
                workspace.cancel(cx);
            }))
            .on_action(cx.listener(|workspace, _: &NewTab, _, cx| workspace.new_tab(cx)))
            .on_action(cx.listener(|workspace, _: &CloseActiveTab, window, cx| {
                workspace.close_active_tab(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &NextTab, window, cx| {
                workspace.cycle_tab(tab_cycle::Step::Next, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &PreviousTab, window, cx| {
                workspace.cycle_tab(tab_cycle::Step::Previous, window, cx);
            }));
        let root = Self::register_menu_actions(root, cx);
        let root = Self::register_query_actions(root, cx);
        let root = Self::register_parameter_actions(root, cx);
        let root = Self::register_zoom_actions(root, cx);
        let root = Self::register_folder_actions(root, cx);
        let root = Self::register_detail_actions(root, cx);
        let root = Self::register_background_actions(root, cx);
        self.register_value_actions(Self::register_palette_actions(root, cx), cx)
            .child(self.bars.top())
            .child(div().flex_1().min_h_0().child(body))
            .children(update_question)
            .child(self.bars.status(cx))
            .child(value_layer::ValueLayer::new(cx.entity()))
            .children(background_list)
            .children(update_panel)
            .children(modal::backdrop(window, cx))
            .children(self.render_window_controls_over_dialog(window, cx))
    }
}
