use std::rc::Rc;

use dbased_commands::{BrowseId, Command, ConnectionId, Event, ResultId, TabId, TableName, UiLink};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant},
    dock::{DockArea, DockPlacement, DockSkin, PanelId, PanelStyle, panel_handle},
    h_flex, v_flex,
};

use crate::{
    actions::{
        CancelExecution, CloseActiveTab, NewTab, RUNNING_CONTEXT, RunAll, RunCurrent,
        WORKSPACE_CONTEXT,
    },
    browse_panel::BrowsePanel,
    client::{self, CommandSink},
    command_palette::CommandPalette,
    connection_dialog::{self, ConnectionDialog},
    discard_alert,
    editor_panel::{EditorPanel, EditorPanelEvent, RunMode},
    explorer_panel::{ExplorerEvent, ExplorerPanel},
    password_dialog::{self, PasswordDialog},
    results_panel::{ResultPanel, ResultsPlaceholder},
    state::{ConnectionForm, UiState, rollback_consequence},
    theme::{self, ThemeChoiceFile},
    unencrypted_alert,
};

mod export_strip;
mod palette_actions;
#[cfg(feature = "scenarios")]
mod scenario;
#[cfg(feature = "scenarios")]
pub use scenario::Scenario;

const EXPLORER_WIDTH: f32 = 280.0;
const RESULTS_HEIGHT: f32 = 300.0;

/// The main window's view: dock (explorer, editor tabs, result tabs) and status bar.
pub struct Workspace {
    state: Entity<UiState>,
    sink: CommandSink,
    dock: Entity<DockArea>,
    _dock_skin: Rc<DockSkin>,
    explorer: Entity<ExplorerPanel>,
    placeholder: Entity<ResultsPlaceholder>,
    placeholder_shown: bool,
    editors: Vec<Entity<EditorPanel>>,
    results: Vec<Entity<ResultPanel>>,
    browses: Vec<Entity<BrowsePanel>>,
    connection_dialog: WeakEntity<ConnectionDialog>,
    password_dialog: WeakEntity<PasswordDialog>,
    command_palette: WeakEntity<CommandPalette>,
    focus_handle: FocusHandle,
    theme_file: Option<ThemeChoiceFile>,
    subscriptions: Vec<Subscription>,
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
        dock.update(cx, |dock, cx| {
            dock.add_panel_view(
                panel_handle(explorer.clone()),
                DockPlacement::Left,
                Some(px(EXPLORER_WIDTH)),
                window,
                cx,
            );
        });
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
        let observe_state = cx.observe_in(&state, window, |workspace, _, window, cx| {
            workspace.sync_panels(window, cx);
            workspace.sync_dialogs(window, cx);
            cx.notify();
        });
        let observe_explorer = cx.subscribe_in(
            &explorer,
            window,
            |workspace, _, event: &ExplorerEvent, window, cx| {
                workspace.on_explorer_event(*event, window, cx);
            },
        );
        let focus_handle = cx.focus_handle();
        // @NOTE: shortcuts need a focused element inside the workspace.
        let keep_focus = cx.on_focus_lost(window, |workspace, window, cx| {
            workspace.focus_handle.focus(window, cx);
        });
        let weak_workspace = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak_workspace
                .update(cx, |workspace, cx| {
                    workspace.close_window_asking(window, cx)
                })
                .unwrap_or(true)
        });
        let workspace = Self {
            state,
            sink,
            dock,
            _dock_skin: skin,
            explorer,
            placeholder,
            placeholder_shown: true,
            editors: Vec::new(),
            results: Vec::new(),
            browses: Vec::new(),
            connection_dialog: WeakEntity::new_invalid(),
            password_dialog: WeakEntity::new_invalid(),
            command_palette: WeakEntity::new_invalid(),
            focus_handle,
            theme_file: None,
            subscriptions: vec![observe_state, observe_explorer, keep_focus],
        };
        workspace.pump_events(events, window, cx);
        workspace
    }

    /// Shows the theme saved in `file` and saves later switches there.
    pub fn remember_theme(&mut self, file: ThemeChoiceFile, cx: &mut Context<Self>) {
        if let Some(mode) = file.load() {
            theme::show(mode, cx);
        }
        self.theme_file = Some(file);
    }

    #[cfg(test)]
    pub fn state(&self) -> &Entity<UiState> {
        &self.state
    }

    #[cfg(test)]
    pub fn explorer(&self) -> &Entity<ExplorerPanel> {
        &self.explorer
    }

    #[cfg(test)]
    pub fn connection_dialog(&self) -> Option<Entity<ConnectionDialog>> {
        self.connection_dialog.upgrade()
    }

    #[cfg(test)]
    pub fn password_dialog(&self) -> Option<Entity<PasswordDialog>> {
        self.password_dialog.upgrade()
    }

    #[cfg(test)]
    pub fn command_palette(&self) -> Option<Entity<CommandPalette>> {
        self.command_palette.upgrade()
    }

    #[cfg(test)]
    pub fn center_tab_count(&self, cx: &App) -> usize {
        self.dock
            .read(cx)
            .layout(DockPlacement::Center)
            .map_or(0, |tree| tree.panels().count())
    }

    #[cfg(test)]
    pub fn bottom_dock_open(&self, cx: &App) -> bool {
        self.dock.read(cx).is_dock_open(DockPlacement::Bottom)
    }

    #[cfg(test)]
    pub fn placeholder_shown(&self) -> bool {
        self.placeholder_shown
    }

    pub fn editor_for(&self, tab: TabId, cx: &App) -> Option<Entity<EditorPanel>> {
        self.editors
            .iter()
            .find(|editor| editor.read(cx).tab() == tab)
            .cloned()
    }

    pub fn result_panel(&self, result: ResultId, cx: &App) -> Option<Entity<ResultPanel>> {
        self.results
            .iter()
            .find(|panel| panel.read(cx).result() == result)
            .cloned()
    }

    pub fn browse_panel(&self, browse: BrowseId, cx: &App) -> Option<Entity<BrowsePanel>> {
        self.browses
            .iter()
            .find(|panel| panel.read(cx).browse() == browse)
            .cloned()
    }

    fn browse_panel_of_result(&self, result: ResultId, cx: &App) -> Option<Entity<BrowsePanel>> {
        self.browses
            .iter()
            .find(|panel| panel.read(cx).result() == Some(result))
            .cloned()
    }

    /// The browse tab on screen, unless an editor tab is.
    pub fn active_browse(&self, cx: &App) -> Option<Entity<BrowsePanel>> {
        let browse = self.state.read(cx).browses.active()?;
        self.browse_panel(browse, cx)
    }

    pub fn active_editor(&self, cx: &App) -> Option<Entity<EditorPanel>> {
        let tab = self.state.read(cx).tabs.active_id()?;
        self.editor_for(tab, cx)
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
            if let Event::RowsWindow {
                result,
                start,
                rows,
            } = event
            {
                self.route_rows(result, start, rows, window, cx);
                continue;
            }
            let produced = self.state.update(cx, |state, cx| {
                cx.notify();
                state.apply(event)
            });
            commands.extend(produced);
        }
        self.sync_panels(window, cx);
        self.dispatch(commands, cx);
        cx.notify();
    }

    fn route_rows(
        &mut self,
        result: ResultId,
        start: u64,
        rows: Vec<Vec<dbased_commands::Value>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.result_panel(result, cx) {
            panel.update(cx, |panel, cx| panel.apply_window(start, rows, cx));
            return;
        }
        if let Some(panel) = self.browse_panel_of_result(result, cx) {
            panel.update(cx, |panel, cx| panel.apply_window(start, rows, window, cx));
        }
    }

    fn dispatch(&mut self, commands: Vec<Command>, cx: &mut Context<Self>) {
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    /// Makes the panels match the state: one editor panel per tab, one result panel per
    /// result.
    fn sync_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_editors(window, cx);
        self.sync_browses(window, cx);
        self.sync_results(window, cx);
        self.sync_bottom_dock(window, cx);
    }

    /// A browse tab has no results, so it gets the whole center.
    fn sync_bottom_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.state.read(cx).browses.active().is_none();
        self.dock.update(cx, |dock, cx| {
            if dock.is_dock_open(DockPlacement::Bottom) != wanted {
                dock.toggle_dock(DockPlacement::Bottom, window, cx);
            }
        });
    }

    fn sync_browses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open: Vec<BrowseId> = self.state.read(cx).browses.iter().map(|b| b.id).collect();
        let stale: Vec<Entity<BrowsePanel>> = self
            .browses
            .iter()
            .filter(|panel| !open.contains(&panel.read(cx).browse()))
            .cloned()
            .collect();
        for panel in stale {
            self.browses.retain(|known| known != &panel);
            self.dock
                .update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
        for browse in open {
            if self.browse_panel(browse, cx).is_some() {
                continue;
            }
            self.add_browse(browse, window, cx);
        }
    }

    fn add_browse(&mut self, browse: BrowseId, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let sink = self.sink.clone();
        let panel = cx.new(|cx| BrowsePanel::new(browse, state, sink, window, cx));
        self.browses.push(panel.clone());
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(
                panel_handle(panel.clone()),
                DockPlacement::Center,
                None,
                window,
                cx,
            );
        });
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    /// Brings an open browse tab to the front of the center dock and gives it the keyboard.
    fn show_browse(
        &mut self,
        panel: &Entity<BrowsePanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        self.dock
            .update(cx, |dock, cx| dock.select_panel(id, window, cx));
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    fn sync_editors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open: Vec<TabId> = self.state.read(cx).tabs.iter().map(|tab| tab.id).collect();
        let stale: Vec<Entity<EditorPanel>> = self
            .editors
            .iter()
            .filter(|panel| !open.contains(&panel.read(cx).tab()))
            .cloned()
            .collect();
        for panel in stale {
            self.editors.retain(|known| known != &panel);
            self.dock
                .update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
        for tab in open {
            if self.editor_for(tab, cx).is_some() {
                continue;
            }
            self.add_editor(tab, window, cx);
        }
    }

    fn add_editor(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let sink = self.sink.clone();
        let panel = cx.new(|cx| EditorPanel::new(tab, state, sink, window, cx));
        let subscription = cx.subscribe_in(
            &panel,
            window,
            |workspace, panel, event: &EditorPanelEvent, window, cx| match event {
                EditorPanelEvent::ConnectionPicked(connection) => {
                    workspace.rebind_editor(panel.clone(), *connection, window, cx);
                }
                EditorPanelEvent::CloseRequested => {
                    let tab = panel.read(cx).tab();
                    workspace.close_tab_asking(tab, window, cx);
                }
            },
        );
        self.subscriptions.push(subscription);
        self.editors.push(panel.clone());
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(
                panel_handle(panel.clone()),
                DockPlacement::Center,
                None,
                window,
                cx,
            );
        });
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    fn rebind_editor(
        &mut self,
        panel: Entity<EditorPanel>,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = panel.read(cx).tab();
        let rebound = self.state.update(cx, |state, cx| {
            cx.notify();
            state.rebind_tab(tab, connection)
        });
        let Some((fresh, commands)) = rebound else {
            return;
        };
        panel.update(cx, |panel, cx| {
            panel.set_tab(fresh);
            cx.notify();
        });
        self.sync_panels(window, cx);
        self.dispatch(commands, cx);
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    fn sync_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted: Vec<ResultId> = {
            let state = self.state.read(cx);
            state
                .tabs
                .iter()
                .flat_map(|tab| tab.results.iter().copied())
                .collect()
        };
        let stale: Vec<Entity<ResultPanel>> = self
            .results
            .iter()
            .filter(|panel| !wanted.contains(&panel.read(cx).result()))
            .cloned()
            .collect();
        for panel in stale {
            self.results.retain(|known| known != &panel);
            self.dock
                .update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
        if !wanted.is_empty() {
            self.set_placeholder(false, window, cx);
        }
        for result in wanted {
            if self.result_panel(result, cx).is_some() {
                continue;
            }
            let state = self.state.clone();
            let sink = self.sink.clone();
            let panel = cx.new(|cx| ResultPanel::new(result, state, sink, window, cx));
            self.results.push(panel.clone());
            self.dock.update(cx, |dock, cx| {
                dock.add_panel_view(
                    panel_handle(panel),
                    DockPlacement::Bottom,
                    Some(px(RESULTS_HEIGHT)),
                    window,
                    cx,
                );
            });
        }
        if self.results.is_empty() {
            self.set_placeholder(true, window, cx);
        }
    }

    fn set_placeholder(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.placeholder_shown == shown {
            return;
        }
        self.placeholder_shown = shown;
        let placeholder = self.placeholder.clone();
        self.dock.update(cx, |dock, cx| {
            if shown {
                dock.add_panel_view(
                    panel_handle(placeholder),
                    DockPlacement::Bottom,
                    Some(px(RESULTS_HEIGHT)),
                    window,
                    cx,
                );
            } else {
                dock.remove_panel(placeholder, window, cx);
            }
        });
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
        }
    }

    /// Opens the dialog the Core's events asked for. One password prompt at a time.
    fn sync_dialogs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompting = self.state.read(cx).flow.password_prompt.is_some();
        if !prompting || self.password_dialog.upgrade().is_some() {
            return;
        }
        let opened = password_dialog::open(self.state.clone(), self.sink.clone(), window, cx);
        if let Some(dialog) = opened {
            self.password_dialog = dialog.downgrade();
        }
    }

    /// Opens the connection dialog: a new connection, or `editing`'s settings.
    pub fn open_connection_dialog(
        &mut self,
        editing: Option<ConnectionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = match editing {
            None => ConnectionForm::new(),
            Some(connection) => {
                let state = self.state.read(cx);
                let Some(summary) = state.connections.get(connection) else {
                    return;
                };
                ConnectionForm::from_summary(summary)
            }
        };
        let dialog =
            connection_dialog::open(self.state.clone(), self.sink.clone(), form, window, cx);
        self.connection_dialog = dialog.downgrade();
    }

    /// Asks before deleting; confirming closes the connection's tabs and deletes it.
    pub fn confirm_delete(
        &mut self,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(confirmation) = self.state.read(cx).delete_confirmation(connection) else {
            return;
        };
        let message = confirmation.message();
        let state = self.state.clone();
        let sink = self.sink.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let state = state.clone();
            let sink = sink.clone();
            alert
                .title("Delete connection")
                .description(message.clone())
                .confirm()
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let commands = state.update(cx, |state, cx| {
                        cx.notify();
                        state.delete_connection(connection)
                    });
                    client::dispatch(&sink, &state, commands, cx);
                    true
                })
        });
    }

    /// Asks before retrying a connection without TLS; confirming changes only that connection.
    pub fn confirm_unencrypted(
        &mut self,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.state.read(cx).connections.name(connection);
        let state = self.state.clone();
        let sink = self.sink.clone();
        unencrypted_alert::open(
            &name,
            move |_, cx| {
                let commands = state.update(cx, |state, cx| {
                    cx.notify();
                    state.connect_unencrypted(connection)
                });
                client::dispatch(&sink, &state, commands, cx);
            },
            window,
            cx,
        );
    }

    pub fn connect(&mut self, connection: ConnectionId, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.connect(connection)
        });
        self.dispatch(commands, cx);
    }

    /// Disconnects; asks first when it would roll a transaction back.
    pub fn disconnect(
        &mut self,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let transactions = self.state.read(cx).transaction_count_of(connection);
        if transactions == 0 {
            self.disconnect_now(connection, cx);
            return;
        }
        let workspace = cx.entity();
        discard_alert::confirm(
            "Disconnect?",
            rollback_consequence(transactions),
            "Disconnect",
            move |_, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.disconnect_now(connection, cx);
                });
            },
            window,
            cx,
        );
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
        let already_open = self.state.read(cx).browses.find(connection, &table);
        let opened = self.state.update(cx, |state, cx| {
            cx.notify();
            state.open_browse(connection, table)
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

    pub fn run(&mut self, mode: RunMode, cx: &mut Context<Self>) {
        if self.state.read(cx).browses.active().is_some() {
            return;
        }
        let Some(editor) = self.active_editor(cx) else {
            return;
        };
        let (tab, script, target) = {
            let editor = editor.read(cx);
            let (script, target) = editor.run_request(mode, cx);
            (editor.tab(), script, target)
        };
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.execute(tab, script, target)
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

    pub fn close_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        if !self.state.read(cx).tab_in_transaction(tab) {
            self.close_tab_now(tab, window, cx);
            return;
        }
        let workspace = cx.entity();
        discard_alert::confirm(
            "Close the tab?",
            rollback_consequence(1),
            "Roll back and close",
            move |window, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.close_tab_now(tab, window, cx);
                });
            },
            window,
            cx,
        );
    }

    fn close_tab_now(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.close_tab(tab)
        });
        self.sync_panels(window, cx);
        self.dispatch(commands, cx);
    }

    /// Whether the window may close at once. With an open transaction it asks first and
    /// closes the window itself on a "yes".
    fn close_window_asking(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let transactions = self.state.read(cx).transaction_count();
        if transactions == 0 {
            return true;
        }
        discard_alert::confirm(
            "Quit DBased?",
            rollback_consequence(transactions),
            "Roll back and quit",
            |window, _| window.remove_window(),
            window,
            cx,
        );
        false
    }

    /// Closes a browse tab; with staged changes it asks before throwing them away.
    fn close_browse_asking(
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
            "Close the table and discard the changes?",
            pending,
            "Discard and close",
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

    fn render_status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let tab_text = state.status_text();
        let notice = state.notice.clone();
        let offer = state.notice_offer;
        let danger = cx.theme().danger;
        let muted = cx.theme().muted_foreground;
        h_flex()
            .h(px(24.0))
            .px_3()
            .gap_3()
            .flex_shrink_0()
            .items_center()
            .text_xs()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().status_bar)
            .child(div().text_color(muted).child(SharedString::from(tab_text)))
            .children(notice.map(|message| {
                h_flex()
                    .id("notice")
                    .gap_2()
                    .text_color(danger)
                    .child(SharedString::from(message))
                    .child(div().cursor_pointer().child("×"))
                    .on_click(cx.listener(|workspace, _, _, cx| {
                        workspace.state.update(cx, |state, cx| {
                            state.dismiss_notice();
                            cx.notify();
                        });
                    }))
            }))
            .children(offer.map(|connection| {
                Button::new("connect-unencrypted")
                    .label(unencrypted_alert::ACTION_LABEL)
                    .outline()
                    .xsmall()
                    .on_click(cx.listener(move |workspace, _, window, cx| {
                        workspace.confirm_unencrypted(connection, window, cx);
                    }))
            }))
            .into_any_element()
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let export_strip = self.render_export_strip(cx);
        let status_bar = self.render_status_bar(cx);
        let root = v_flex()
            .id("workspace")
            .size_full()
            .key_context(context.as_str())
            .track_focus(&self.focus_handle)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|workspace, _: &RunCurrent, _, cx| {
                workspace.run(RunMode::Current, cx);
            }))
            .on_action(cx.listener(|workspace, _: &RunAll, _, cx| {
                workspace.run(RunMode::All, cx);
            }))
            .on_action(cx.listener(|workspace, _: &CancelExecution, _, cx| {
                workspace.cancel(cx);
            }))
            .on_action(cx.listener(|workspace, _: &NewTab, _, cx| workspace.new_tab(cx)))
            .on_action(cx.listener(|workspace, _: &CloseActiveTab, window, cx| {
                workspace.close_active_tab(window, cx);
            }));
        Self::register_palette_actions(root, cx)
            .child(div().flex_1().min_h_0().child(self.dock.clone()))
            .children(export_strip)
            .child(status_bar)
    }
}
