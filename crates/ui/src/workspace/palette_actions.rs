//! What the workspace does for the actions that arrived with the command palette.

use dbased_commands::{ConnectionId, ConnectionState, CopyFormat};
use gpui::{App, Context, Entity, InteractiveElement, Window};
use gpui_component::ActiveTheme as _;

use super::{Workspace, zoom::Zoom};
use crate::actions::CheckForUpdates;
use crate::{
    actions::{
        AddRow, ApplyChanges, AutosizeColumns, ConnectSelected, CopyLineDown, CopyLineUp,
        DeleteRow, DeleteSelectedConnection, DiscardChanges, DisconnectSelected, EditCell,
        EditSelectedConnection, ExportResult, FocusEditor, FocusExplorer, FocusResults, FormatSql,
        GoToKey, MoveLineDown, MoveLineUp, NewConnection, OpenCommandPalette, OpenHistory,
        OpenKeyInNewTab, OpenSearch, OpenSelectedTable, OpenSettings, PreviewChanges, Quit,
        RefreshMetadata, ReopenClosedTab, RevertRow, SelectAllOccurrences, SelectColumns,
        SelectNextOccurrence, SelectNextStatement, SelectPreviousStatement, SelectRows,
        SetCellDefault, SetCellNull, ShowAbout, SkipOccurrence, StepBack, StepForward,
        ToggleExplorer, ToggleLineComment, ToggleTheme, UndoLastCursor, UseDarkTheme,
        UseLightTheme, UseSystemTheme,
    },
    actions::{ExportConnections, ImportConnections},
    browse_panel::BrowsePanel,
    editor_panel::{CursorCommand, EditorPanel, LineCommand, Step},
    grid::Grid,
    grid_copy::listen_to_copy_as,
    registry::ActionId,
    results_panel::ResultPanel,
    state::{COMMAND_PREFIX, Direction},
    theme::ThemeChoice,
};

impl Workspace {
    pub(super) fn register_palette_actions<E: InteractiveElement>(
        element: E,
        cx: &mut Context<Self>,
    ) -> E {
        let element = Self::register_transaction_actions(element, cx);
        Self::register_grid_actions(element, cx)
            .on_action(
                cx.listener(|workspace, _: &OpenCommandPalette, window, cx| {
                    workspace.open_search(&COMMAND_PREFIX.to_string(), window, cx);
                }),
            )
            .on_action(cx.listener(|workspace, _: &OpenSearch, window, cx| {
                workspace.open_search("", window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &OpenHistory, window, cx| {
                workspace.open_history(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &NewConnection, window, cx| {
                workspace.open_connection_dialog(None, window, cx);
            }))
            .on_action(
                cx.listener(|workspace, _: &EditSelectedConnection, window, cx| {
                    if let Some(connection) = workspace.connection_target(cx) {
                        workspace.open_connection_dialog(Some(connection), window, cx);
                    }
                }),
            )
            .on_action(
                cx.listener(|workspace, _: &DeleteSelectedConnection, window, cx| {
                    if let Some(connection) = workspace.connection_target(cx) {
                        workspace.confirm_delete(connection, window, cx);
                    }
                }),
            )
            .on_action(cx.listener(|workspace, _: &ConnectSelected, _, cx| {
                if let Some(connection) = workspace.connection_target(cx) {
                    workspace.connect(connection, cx);
                }
            }))
            .on_action(
                cx.listener(|workspace, _: &DisconnectSelected, window, cx| {
                    if let Some(connection) = workspace.connection_target(cx) {
                        workspace.disconnect(connection, window, cx);
                    }
                }),
            )
            .on_action(cx.listener(|workspace, _: &OpenSelectedTable, window, cx| {
                let table = workspace.explorer.read(cx).selected_table(cx);
                let Some((connection, table)) = table else {
                    // @NOTE: Enter on any other row is left to whoever else binds it.
                    if !workspace.open_selected_routine(window, cx) {
                        cx.propagate();
                    }
                    return;
                };
                workspace.open_table(connection, table, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &RefreshMetadata, _, cx| {
                workspace.refresh_metadata(cx);
            }))
            .on_action(cx.listener(|workspace, _: &GoToKey, window, cx| {
                workspace.follow_key(false, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &OpenKeyInNewTab, window, cx| {
                workspace.follow_key(true, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &StepBack, window, cx| {
                if let Some(panel) = workspace.browse_on_data(cx) {
                    panel.update(cx, |panel, cx| panel.step(false, window, cx));
                }
            }))
            .on_action(cx.listener(|workspace, _: &StepForward, window, cx| {
                if let Some(panel) = workspace.browse_on_data(cx) {
                    panel.update(cx, |panel, cx| panel.step(true, window, cx));
                }
            }))
            .on_action(cx.listener(|workspace, _: &ExportResult, window, cx| {
                if let Some(panel) = workspace.browse_on_data(cx) {
                    panel.update(cx, |panel, cx| panel.open_export(window, cx));
                } else if workspace.active_browse(cx).is_some() {
                } else if let Some(panel) = workspace.shown_result(cx) {
                    panel.update(cx, |panel, cx| panel.open_export(window, cx));
                }
            }))
            .on_action(cx.listener(|workspace, _: &AutosizeColumns, window, cx| {
                if let Some(panel) = workspace.browse_on_data(cx) {
                    panel.update(cx, |panel, cx| panel.autosize_columns(window, cx));
                } else if let Some(panel) = workspace.shown_result(cx) {
                    panel.update(cx, |panel, cx| panel.autosize_columns(window, cx));
                }
            }))
            .on_action(cx.listener(|workspace, _: &ToggleTheme, window, cx| {
                workspace.toggle_theme(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &UseLightTheme, window, cx| {
                workspace.choose_theme(ThemeChoice::Light, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &UseDarkTheme, window, cx| {
                workspace.choose_theme(ThemeChoice::Dark, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &UseSystemTheme, window, cx| {
                workspace.choose_theme(ThemeChoice::System, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &OpenSettings, window, cx| {
                workspace.open_settings(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ExportConnections, window, cx| {
                workspace.export_connections(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ImportConnections, window, cx| {
                workspace.import_connections(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &CheckForUpdates, window, cx| {
                workspace.check_for_update_now(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ShowAbout, window, cx| {
                workspace.show_about(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &Quit, window, cx| {
                workspace.quit(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ToggleExplorer, window, cx| {
                workspace.toggle_explorer(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ReopenClosedTab, window, cx| {
                workspace.reopen_closed_tab(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &EditCell, window, cx| {
                workspace.on_browse(cx, |panel, cx| panel.start_edit(None, window, cx));
            }))
            .on_action(cx.listener(|workspace, _: &SetCellNull, window, cx| {
                workspace.on_browse(cx, |panel, cx| panel.set_cell_null(window, cx));
            }))
            .on_action(cx.listener(|workspace, _: &SetCellDefault, window, cx| {
                workspace.on_browse(cx, |panel, cx| panel.set_cell_default(window, cx));
            }))
            .on_action(cx.listener(|workspace, _: &AddRow, window, cx| {
                workspace.on_browse(cx, |panel, cx| panel.add_row(window, cx));
            }))
            .on_action(cx.listener(|workspace, _: &DeleteRow, window, cx| {
                workspace.on_browse(cx, |panel, cx| panel.delete_row(window, cx));
            }))
            .on_action(cx.listener(|workspace, _: &RevertRow, window, cx| {
                workspace.on_browse(cx, |panel, cx| panel.revert_row(window, cx));
            }))
            .on_action(cx.listener(|workspace, _: &DiscardChanges, window, cx| {
                workspace.on_browse(cx, |panel, cx| panel.discard_changes(window, cx));
            }))
            .on_action(cx.listener(|workspace, _: &PreviewChanges, window, cx| {
                workspace.on_browse(cx, |panel, cx| panel.preview_changes(window, cx));
            }))
            .on_action(cx.listener(|workspace, _: &ApplyChanges, window, cx| {
                // @NOTE: on a query tab the keys, the same, save the query.
                if workspace.state.read(cx).browses.active().is_none() {
                    workspace.save_query(window, cx);
                    return;
                }
                workspace.on_browse(cx, |panel, cx| panel.apply_changes(window, cx));
            }))
            .on_action(cx.listener(|workspace, _: &FocusExplorer, window, cx| {
                workspace.show_explorer(cx);
                workspace
                    .explorer
                    .update(cx, |explorer, cx| explorer.focus_tree(window, cx));
            }))
            .on_action(cx.listener(|workspace, _: &FocusEditor, window, cx| {
                // @NOTE: a browse tab hides the editor, which could not take the keyboard.
                if workspace.focus_object_tab(window, cx) {
                    return;
                }
                if let Some(editor) = workspace.active_editor(cx) {
                    editor.update(cx, |editor, cx| editor.focus(window, cx));
                }
            }))
            .on_action(
                cx.listener(|workspace, _: &SelectPreviousStatement, window, cx| {
                    workspace.select_statement(Step::Previous, window, cx);
                }),
            )
            .on_action(
                cx.listener(|workspace, _: &SelectNextStatement, window, cx| {
                    workspace.select_statement(Step::Next, window, cx);
                }),
            )
            .on_action(cx.listener(|workspace, _: &MoveLineUp, window, cx| {
                workspace.run_line_command(LineCommand::MoveUp, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &MoveLineDown, window, cx| {
                workspace.run_line_command(LineCommand::MoveDown, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &CopyLineUp, window, cx| {
                workspace.run_line_command(LineCommand::CopyUp, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &CopyLineDown, window, cx| {
                workspace.run_line_command(LineCommand::CopyDown, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ToggleLineComment, window, cx| {
                workspace.run_line_command(LineCommand::ToggleComment, window, cx);
            }))
            .on_action(
                cx.listener(|workspace, _: &SelectNextOccurrence, window, cx| {
                    workspace.run_cursor_command(CursorCommand::SelectNext, window, cx);
                }),
            )
            .on_action(cx.listener(|workspace, _: &SkipOccurrence, window, cx| {
                workspace.run_cursor_command(CursorCommand::Skip, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &UndoLastCursor, window, cx| {
                workspace.run_cursor_command(CursorCommand::UndoLast, window, cx);
            }))
            .on_action(
                cx.listener(|workspace, _: &SelectAllOccurrences, window, cx| {
                    workspace.run_cursor_command(CursorCommand::SelectAll, window, cx);
                }),
            )
            .on_action(cx.listener(|workspace, _: &FormatSql, window, cx| {
                if let Some(editor) = workspace.editor_on_screen(cx) {
                    editor.update(cx, |editor, cx| editor.format_sql(window, cx));
                }
            }))
            .on_action(cx.listener(|workspace, _: &FocusResults, window, cx| {
                workspace.focus_results(window, cx);
            }))
    }

    /// What reaches the workspace acts on the grid on screen: the palette and the menus, when
    /// no grid has the keyboard.
    fn register_grid_actions<E: InteractiveElement>(element: E, cx: &mut Context<Self>) -> E {
        let element = listen_to_copy_as(element, cx, Self::copy_as, Self::open_copy_menu);
        element
            .on_action(cx.listener(|workspace, _: &SelectRows, _, cx| {
                if let Some(table) = workspace.grid_on_screen(cx) {
                    table.update(cx, |table, cx| table.select_rows(cx));
                }
            }))
            .on_action(cx.listener(|workspace, _: &SelectColumns, _, cx| {
                if let Some(table) = workspace.grid_on_screen(cx) {
                    table.update(cx, |table, cx| table.select_columns(cx));
                }
            }))
    }

    /// The grid of the tab on screen: a table's Data, or else the result shown.
    pub(super) fn grid_on_screen(&self, cx: &App) -> Option<Entity<Grid>> {
        if self.active_browse(cx).is_some() {
            return self.browse_on_data(cx)?.read(cx).table().cloned();
        }
        self.shown_result(cx)?.read(cx).table().cloned()
    }

    fn copy_as(&mut self, format: CopyFormat, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.browse_on_data(cx) {
            panel.update(cx, |panel, cx| panel.copy_as(format, window, cx));
        } else if self.active_browse(cx).is_none()
            && let Some(panel) = self.shown_result(cx)
        {
            panel.update(cx, |panel, cx| panel.copy_as(format, window, cx));
        }
    }

    fn open_copy_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.browse_on_data(cx) {
            panel.update(cx, |panel, cx| panel.open_copy_menu(window, cx));
        } else if self.active_browse(cx).is_none()
            && let Some(panel) = self.shown_result(cx)
        {
            panel.update(cx, |panel, cx| panel.open_copy_menu(window, cx));
        }
    }

    /// How many columns the grid on screen has selected.
    fn columns_selected_on_screen(&self, cx: &App) -> usize {
        let Some(table) = self.grid_on_screen(cx) else {
            return 0;
        };
        let grid = table.read(cx);
        grid.selection(cx)
            .column_count(grid.delegate(cx).extent(cx))
    }

    fn select_statement(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor_on_screen(cx) {
            editor.update(cx, |editor, cx| editor.select_statement(step, window, cx));
        }
    }

    fn run_cursor_command(
        &mut self,
        command: CursorCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.editor_on_screen(cx) {
            editor.update(cx, |editor, cx| {
                editor.run_cursor_command(command, window, cx)
            });
        }
    }

    fn run_line_command(
        &mut self,
        command: LineCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.editor_on_screen(cx) {
            editor.update(cx, |editor, cx| {
                editor.run_line_command(command, window, cx)
            });
        }
    }

    /// The editor an editing command acts on; none while a browse tab is in front, whose
    /// cell editor binds the same keys.
    pub(super) fn editor_on_screen(&self, cx: &App) -> Option<Entity<EditorPanel>> {
        if self.state.read(cx).browses.active().is_some() {
            return None;
        }
        self.active_editor(cx)
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if cx.theme().is_dark() {
            ThemeChoice::Light
        } else {
            ThemeChoice::Dark
        };
        self.choose_theme(next, window, cx);
    }

    pub(crate) fn is_available(&self, id: ActionId, cx: &App) -> bool {
        let state = self.state.read(cx);
        let active = state.tabs.active_id();
        let editing = state.browses.active().is_none();
        let target = self.connection_target(cx);
        let target_state = state.connections.state_of(target);
        match id {
            ActionId::CommandPalette
            | ActionId::Search
            | ActionId::History
            | ActionId::BackgroundTasks
            | ActionId::NewFolder
            | ActionId::NewConnection
            | ActionId::ToggleTheme
            | ActionId::FocusExplorer
            | ActionId::Settings
            | ActionId::ExportConnections
            | ActionId::ImportConnections
            | ActionId::About
            | ActionId::CheckForUpdates
            | ActionId::Quit
            | ActionId::LightTheme
            | ActionId::DarkTheme
            | ActionId::SystemTheme
            | ActionId::ToggleExplorer => true,
            // @NOTE: these depend on what has the keyboard, which `EditTargets` answers.
            ActionId::Undo
            | ActionId::Redo
            | ActionId::Cut
            | ActionId::Copy
            | ActionId::Paste
            | ActionId::SelectAll
            | ActionId::Find => false,
            ActionId::NewConnectionInFolder | ActionId::RenameFolder | ActionId::DeleteFolder => {
                self.explorer.read(cx).selected_folder(cx).is_some()
            }
            ActionId::MoveToFolder => target_state.is_some(),
            ActionId::MoveRowUp => self.can_move_row(Direction::Up, cx),
            ActionId::MoveRowDown => self.can_move_row(Direction::Down, cx),
            ActionId::NewTab => state.default_connection().is_some(),
            ActionId::NewQueryHere => self.connection_here(cx).is_some(),
            ActionId::SaveQuery | ActionId::RenameQuery => editing && active.is_some(),
            ActionId::CloseTab => active.is_some() || !editing,
            ActionId::ReopenTab => self.has_closed_tabs(),
            ActionId::NextTab | ActionId::PreviousTab => self.can_cycle_tabs(),
            ActionId::ZoomIn => self.can_zoom(Zoom::In, cx),
            ActionId::ZoomOut => self.can_zoom(Zoom::Out, cx),
            ActionId::ResetZoom => self.can_zoom(Zoom::Reset, cx),
            ActionId::FocusEditor => active.is_some(),
            ActionId::SelectPreviousStatement
            | ActionId::SelectNextStatement
            | ActionId::MoveLineUp
            | ActionId::MoveLineDown
            | ActionId::CopyLineUp
            | ActionId::CopyLineDown
            | ActionId::ToggleComment
            | ActionId::SelectNextOccurrence
            | ActionId::SkipOccurrence
            | ActionId::UndoLastCursor
            | ActionId::SelectAllOccurrences
            | ActionId::SuggestNames
            | ActionId::FormatSql => editing && active.is_some(),
            ActionId::RunCurrent
            | ActionId::RunAll
            | ActionId::RunIntoNewTab
            | ActionId::RunWithOtherValues => {
                editing && active.is_some_and(|tab| state.can_run(tab))
            }
            ActionId::AskParameters | ActionId::PickConnection => editing && active.is_some(),
            ActionId::Cancel => editing && active.is_some_and(|tab| state.can_cancel(tab)),
            ActionId::Commit => editing && active.is_some_and(|tab| state.can_commit(tab)),
            ActionId::Rollback => editing && active.is_some_and(|tab| state.can_roll_back(tab)),
            ActionId::TransactionOff | ActionId::TransactionSmart | ActionId::TransactionManual => {
                editing && active.is_some()
            }
            ActionId::OpenTable => {
                let table = self.explorer.read(cx).selected_table(cx);
                table.is_some_and(|(connection, _)| {
                    state.connections.state_of(Some(connection)) == Some(ConnectionState::Connected)
                })
            }
            ActionId::EditConnection | ActionId::DeleteConnection => target_state.is_some(),
            ActionId::Connect => target_state == Some(ConnectionState::Disconnected),
            ActionId::Disconnect => {
                target_state.is_some_and(|state| state != ConnectionState::Disconnected)
            }
            ActionId::RefreshMetadata => {
                let target = self.metadata_target(cx);
                state.connections.state_of(target) == Some(ConnectionState::Connected)
            }
            ActionId::FocusResults => !self.results.is_empty(),
            ActionId::AutosizeColumns => match self.active_browse(cx) {
                Some(_) => self
                    .browse_on_data(cx)
                    .is_some_and(|panel| panel.read(cx).has_grid()),
                None => self
                    .shown_result(cx)
                    .is_some_and(|panel| panel.read(cx).has_grid()),
            },
            ActionId::ViewData
            | ActionId::ViewColumns
            | ActionId::ViewIndexes
            | ActionId::ViewKeys
            | ActionId::ViewTriggers
            | ActionId::ViewDdl => self.active_browse(cx).is_some(),
            ActionId::ShowStructure => {
                let routine = self.explorer.read(cx).selected_routine(cx);
                routine.is_some() || self.is_available(ActionId::OpenTable, cx)
            }
            ActionId::CopyDefinition => self
                .active_details(cx)
                .is_some_and(|details| details.read(cx).has_definition(cx)),
            ActionId::CopyDdl | ActionId::OpenDdlInQuery => self
                .active_details(cx)
                .is_some_and(|details| details.read(cx).shown_ddl(cx).is_some()),
            ActionId::SetCellNull | ActionId::SetCellDefault => {
                let several = self
                    .browse_on_data(cx)
                    .is_some_and(|panel| panel.read(cx).has_several_cells(cx));
                self.browse_can_edit(cx) && !several
            }
            ActionId::EditCell | ActionId::AddRow | ActionId::DeleteRow | ActionId::RevertRow => {
                self.browse_can_edit(cx)
            }
            ActionId::DiscardChanges | ActionId::PreviewChanges | ActionId::ApplyChanges => {
                let on_data = self.browse_on_data(cx).map(|_| ());
                let Some(browse) = on_data.and(state.browses.active()) else {
                    return false;
                };
                let staged = state.staged_change_count(browse) > 0;
                let can_send = id == ActionId::DiscardChanges || self.browse_can_edit(cx);
                staged && can_send && !state.browse(browse).is_some_and(|model| model.is_busy())
            }
            ActionId::ShowValue => true,
            ActionId::GoToValue | ActionId::SaveValueAs => self.has_value_grid(cx),
            ActionId::CopyAs
            | ActionId::CopyWithHeaders
            | ActionId::CopyAsCsv
            | ActionId::CopyAsJson
            | ActionId::CopyAsMarkdown
            | ActionId::CopyAsInsert => self.columns_selected_on_screen(cx) > 0,
            ActionId::CopyAsInList => self.columns_selected_on_screen(cx) == 1,
            ActionId::SelectRows | ActionId::SelectColumns => {
                !cfg!(feature = "table-grid") && self.columns_selected_on_screen(cx) > 0
            }
            ActionId::ExportResult => match self.active_browse(cx) {
                Some(_) => self
                    .browse_on_data(cx)
                    .is_some_and(|panel| panel.read(cx).can_export(cx)),
                None => self
                    .shown_result(cx)
                    .is_some_and(|panel| panel.read(cx).can_export(cx)),
            },
            ActionId::GoToKey => self.can_follow_key(false, cx),
            ActionId::OpenKeyInNewTab => self.can_follow_key(true, cx),
            ActionId::StepBack | ActionId::StepForward => {
                let forward = id == ActionId::StepForward;
                self.browse_on_data(cx)
                    .is_some_and(|panel| panel.read(cx).can_step(forward, cx))
            }
        }
    }

    /// Runs `act` on the browse tab on screen, if there is one.
    fn on_browse(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut BrowsePanel, &mut Context<BrowsePanel>),
    ) {
        // @NOTE: the keys of row editing work only in Data.
        if let Some(panel) = self.browse_on_data(cx) {
            panel.update(cx, act);
        }
    }

    fn browse_can_edit(&self, cx: &App) -> bool {
        if self.browse_on_data(cx).is_none() {
            return false;
        }
        let state = self.state.read(cx);
        state
            .browses
            .active()
            .is_some_and(|browse| state.browse_can_edit(browse))
    }

    pub(super) fn connection_target(&self, cx: &App) -> Option<ConnectionId> {
        self.explorer.read(cx).connection_target(cx)
    }

    /// Like the connection target, but a refresh also works before any tab is open.
    fn metadata_target(&self, cx: &App) -> Option<ConnectionId> {
        self.connection_target(cx)
            .or_else(|| self.state.read(cx).default_connection())
    }

    fn refresh_metadata(&mut self, cx: &mut Context<Self>) {
        let Some(connection) = self.metadata_target(cx) else {
            return;
        };
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.refresh_metadata(connection)
        });
        self.dispatch(commands, cx);
    }

    pub(super) fn shown_result(&self, cx: &App) -> Option<Entity<ResultPanel>> {
        self.results
            .iter()
            .find(|panel| panel.read(cx).is_shown())
            .or_else(|| self.results.last())
            .cloned()
    }

    fn focus_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.shown_result(cx) {
            panel.update(cx, |panel, cx| panel.focus(window, cx));
        }
    }
}
