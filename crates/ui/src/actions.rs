use gpui::{App, KeyBinding, actions};

use crate::registry::ACTIONS;

actions!(
    dbased,
    [
        OpenCommandPalette,
        OpenSearch,
        RunCurrent,
        RunAll,
        CancelExecution,
        ExportCsv,
        AutosizeColumns,
        NewTab,
        CloseActiveTab,
        NewConnection,
        EditSelectedConnection,
        DeleteSelectedConnection,
        ConnectSelected,
        DisconnectSelected,
        RefreshMetadata,
        OpenSelectedTable,
        ToggleTheme,
        FocusExplorer,
        FocusEditor,
        SelectPreviousStatement,
        SelectNextStatement,
        MoveLineUp,
        MoveLineDown,
        CopyLineUp,
        CopyLineDown,
        FocusResults,
        EditCell,
        SetCellNull,
        SetCellDefault,
        AddRow,
        DeleteRow,
        RevertRow,
        DiscardChanges,
        PreviewChanges,
        ApplyChanges,
        OpenSettings,
        ShowAbout,
        Quit,
        UseLightTheme,
        UseDarkTheme,
        UseSystemTheme,
        ToggleExplorer,
        OpenMenuBar,
        PreviousMenu,
        NextMenu,
        InsertSelectedName
    ]
);

/// Around the search box, so that its own keys are deeper than its input's.
pub const SEARCH_CONTEXT: &str = "SearchBox";
pub const EXPLORER_CONTEXT: &str = "Explorer";
pub const WORKSPACE_CONTEXT: &str = "Workspace";
/// Key context of the menu bar, around the menus it has open.
pub const MENU_BAR_CONTEXT: &str = "MenuBar";
/// Key context of a browse tab's grid, cell editor included.
pub const BROWSE_GRID_CONTEXT: &str = "BrowseGrid";
/// Added to the workspace context while the active tab runs, so Esc cancels only then.
pub const RUNNING_CONTEXT: &str = "Running";

/// Binds the default keymap from the action registry (docs/PROJECT.md 9.4).
/// Must be called after `gpui_component::init`: the editor binds some of the same keys
/// in its own context, and later bindings win a tie.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys(ACTIONS.iter().flat_map(|spec| spec.key_bindings()));
    // @NOTE: F2 is the registry's shortcut; Enter edits only with the grid focused, where
    // the cell editor's own Enter binding is deeper and wins.
    cx.bind_keys([KeyBinding::new(
        "enter",
        EditCell,
        Some(BROWSE_GRID_CONTEXT),
    )]);
    // @NOTE: the menu bar is chrome, not an action of its own, so it is not in the registry.
    cx.bind_keys([
        KeyBinding::new("f10", OpenMenuBar, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new("f10", OpenMenuBar, Some("Workspace > Input")),
        KeyBinding::new("left", PreviousMenu, Some(MENU_BAR_CONTEXT)),
        KeyBinding::new("right", NextMenu, Some(MENU_BAR_CONTEXT)),
    ]);
    // @NOTE: a key of the box itself, like the menu bar's.
    cx.bind_keys([KeyBinding::new(
        crate::registry::INSERT_NAME_KEYS,
        InsertSelectedName,
        Some(&format!("{SEARCH_CONTEXT} > Input")),
    )]);
}
