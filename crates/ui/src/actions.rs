use gpui::{App, actions};

use crate::registry::ACTIONS;

actions!(
    dbased,
    [
        OpenCommandPalette,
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
        FocusResults
    ]
);

/// Key context of the explorer panel.
pub const EXPLORER_CONTEXT: &str = "Explorer";
/// Key context of the workspace root.
pub const WORKSPACE_CONTEXT: &str = "Workspace";
/// Added to the workspace context while the active tab runs, so Esc cancels only then.
pub const RUNNING_CONTEXT: &str = "Running";

/// Binds the default keymap from the action registry (docs/PROJECT.md 9.4).
/// Must be called after `gpui_component::init`: the editor binds some of the same keys
/// in its own context, and later bindings win a tie.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys(ACTIONS.iter().flat_map(|spec| spec.key_bindings()));
}
