use crate::value_panel::VALUE_PANEL_CONTEXT;
use gpui::{App, KeyBinding, actions};
use gpui_base::input::{AddCursorAbove, AddCursorBelow};
use gpui_component::input::Escape;

use crate::registry::{ACTIONS, SUGGEST_NAMES_ALTERNATE};

actions!(
    dbased,
    [
        OpenCommandPalette,
        OpenSearch,
        RunCurrent,
        RunAll,
        RunIntoNewTab,
        NewQueryHere,
        SaveQuery,
        RenameQuery,
        PickConnection,
        DismissNotice,
        RunWithOtherValues,
        ToggleAskingParameters,
        CancelExecution,
        CommitTransaction,
        RollbackTransaction,
        UseTransactionOff,
        UseTransactionSmart,
        UseTransactionManual,
        ExportResult,
        GoToKey,
        OpenKeyInNewTab,
        StepBack,
        StepForward,
        AutosizeColumns,
        NewTab,
        CloseActiveTab,
        ReopenClosedTab,
        NextTab,
        PreviousTab,
        ZoomIn,
        ZoomOut,
        ResetZoom,
        NewConnection,
        EditSelectedConnection,
        DeleteSelectedConnection,
        ConnectSelected,
        DisconnectSelected,
        RefreshMetadata,
        OpenSelectedTable,
        NewFolder,
        ExportConnections,
        ImportConnections,
        NewConnectionHere,
        RenameFolder,
        DeleteFolder,
        MoveToFolder,
        MoveRowUp,
        MoveRowDown,
        ToggleTheme,
        FocusExplorer,
        FocusEditor,
        SelectPreviousStatement,
        SelectNextStatement,
        MoveLineUp,
        MoveLineDown,
        CopyLineUp,
        CopyLineDown,
        ToggleLineComment,
        SelectNextOccurrence,
        SkipOccurrence,
        UndoLastCursor,
        SelectAllOccurrences,
        SuggestNames,
        FormatSql,
        AcceptSuggestion,
        AcceptHighlightedSuggestion,
        PreviousSuggestion,
        NextSuggestion,
        CloseSuggestions,
        FocusResults,
        ToggleValueViewer,
        FocusValueViewer,
        LeaveValueViewer,
        SaveValueAs,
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
        CheckForUpdates,
        Quit,
        UseLightTheme,
        UseDarkTheme,
        UseSystemTheme,
        ToggleExplorer,
        OpenMenuBar,
        PreviousMenu,
        NextMenu,
        InsertSelectedName,
        // Table details (docs/PROJECT.md Part 19).
        ShowStructure,
        ViewData,
        ViewColumns,
        ViewIndexes,
        ViewKeys,
        ViewTriggers,
        ViewDdl,
        CopyDefinition,
        CopyDdl,
        OpenCopyAs,
        CopyWithHeaders,
        CopyAsCsv,
        CopyAsJson,
        CopyAsMarkdown,
        CopyAsInsert,
        CopyAsInList,
        SelectRows,
        SelectColumns,
        OpenDdlInQuery,
        FollowReference,
        NextList,
        // Query history (docs/PROJECT.md Part 20).
        OpenHistory,
        CopyHistoryEntry,
        RemoveHistoryEntry,
        // What runs in the background (docs/PROJECT.md 33.4).
        ShowBackgroundTasks,
        NextTask,
        PreviousTask,
        GoToTask,
        CancelTask,
        OpenTaskFolder,
        CloseBackgroundTasks,
        CloseUpdateNotice
    ]
);

/// Around a query tab's editor, so that zoom keys do nothing in other inputs.
pub const SQL_EDITOR_CONTEXT: &str = "SqlEditor";
/// Around the search box, so that its own keys are deeper than its input's.
pub const SEARCH_CONTEXT: &str = "SearchBox";
/// Around the Query History dialog, for the same reason.
pub const HISTORY_CONTEXT: &str = "HistoryDialog";
pub const EXPLORER_CONTEXT: &str = "Explorer";
pub const WORKSPACE_CONTEXT: &str = "Workspace";
/// Around the list of background tasks.
pub const BACKGROUND_CONTEXT: &str = "BackgroundTasks";
/// Around the notice of a new version, while it is open.
pub const UPDATE_CONTEXT: &str = "UpdateNotice";
/// Key context of the menu bar, around the menus it has open.
pub const MENU_BAR_CONTEXT: &str = "MenuBar";
/// Key context of the lists of a structure view.
pub const DETAIL_LIST_CONTEXT: &str = "DetailList";
/// Key context of a browse tab's grid, cell editor included.
pub const BROWSE_GRID_CONTEXT: &str = "BrowseGrid";
/// Added to the workspace context while the active tab runs, so Esc cancels only then.
pub const RUNNING_CONTEXT: &str = "Running";
/// Around a query tab while its editor has several cursors, so that Escape leaves the others
/// before it cancels a run.
pub const SEVERAL_CURSORS_CONTEXT: &str = "SeveralCursors";
/// Around the editor while the suggestion popup has rows.
pub const SUGGESTING_CONTEXT: &str = "Suggesting";
/// Around the editor while the popup only says why it has none.
pub const SUGGESTING_REASON_CONTEXT: &str = "SuggestingReason";

/// Binds the default keymap from the action registry (docs/PROJECT.md 9.4).
/// Must be called after `gpui_component::init`: the editor binds some of the same keys
/// in its own context, and later bindings win a tie.
pub fn bind_keys(cx: &mut App) {
    // @NOTE: first, so that whatever else takes Escape on the same view wins, as cancelling
    // a query does. An editor passes its Escape on when nothing needs it.
    cx.bind_keys([KeyBinding::new(
        "escape",
        DismissNotice,
        Some(WORKSPACE_CONTEXT),
    )]);
    cx.bind_keys(ACTIONS.iter().flat_map(|spec| spec.key_bindings()));
    // @NOTE: after "Cancel", whose depth it matches, and before the suggestions' own Escape.
    cx.bind_keys([KeyBinding::new(
        "escape",
        Escape,
        Some(&format!("{SEVERAL_CURSORS_CONTEXT} > Input")),
    )]);
    bind_suggestion_keys(cx);
    crate::grid_keys::bind(cx);
    // @NOTE: F2 is the registry's shortcut; Enter edits only with the grid focused, where
    // the cell editor's own Enter binding is deeper and wins.
    cx.bind_keys([KeyBinding::new(
        "enter",
        EditCell,
        Some(BROWSE_GRID_CONTEXT),
    )]);
    // @NOTE: like the grid's Enter, a key of the list and not an action of its own.
    cx.bind_keys([
        KeyBinding::new("enter", FollowReference, Some(DETAIL_LIST_CONTEXT)),
        KeyBinding::new("tab", NextList, Some("DetailList > DataTable")),
        KeyBinding::new("shift-tab", NextList, Some("DetailList > DataTable")),
    ]);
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
    bind_history_keys(cx);
    bind_cursor_keys(cx);
    bind_background_keys(cx);
}

/// The keys of the list of background tasks, while it has the keyboard.
fn bind_background_keys(cx: &mut App) {
    let list = Some(BACKGROUND_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", PreviousTask, list),
        KeyBinding::new("down", NextTask, list),
        KeyBinding::new("enter", GoToTask, list),
        KeyBinding::new(crate::registry::OPEN_TASK_FOLDER_KEYS, OpenTaskFolder, list),
        KeyBinding::new("delete", CancelTask, list),
        KeyBinding::new("backspace", CancelTask, list),
        KeyBinding::new("escape", CloseBackgroundTasks, list),
        KeyBinding::new("escape", CloseUpdateNotice, Some(UPDATE_CONTEXT)),
    ]);
}

/// The library adds a cursor above or below with these keys on Windows only.
fn bind_cursor_keys(cx: &mut App) {
    if cfg!(any(target_os = "linux", target_os = "freebsd")) {
        let context = Some("SqlEditor > Input");
        cx.bind_keys([
            KeyBinding::new("ctrl-alt-up", AddCursorAbove, context),
            KeyBinding::new("ctrl-alt-down", AddCursorBelow, context),
        ]);
    }
}

/// The dialog's own keys (docs/PROJECT.md 20.2), deeper than its input's `Shift+Delete`.
fn bind_history_keys(cx: &mut App) {
    let input = format!("{HISTORY_CONTEXT} > Input");
    cx.bind_keys([
        KeyBinding::new(
            crate::registry::COPY_HISTORY_KEYS,
            CopyHistoryEntry,
            Some(&input),
        ),
        KeyBinding::new(
            crate::registry::REMOVE_HISTORY_KEYS,
            RemoveHistoryEntry,
            Some(&input),
        ),
    ]);
}

/// After the registry's bindings: the popup's keys match as deep as the editor's own and as
/// `Running > Input`, and the last one bound wins.
fn bind_suggestion_keys(cx: &mut App) {
    bind_value_viewer_keys(cx);
    let rows = Some("Suggesting > Input");
    cx.bind_keys([
        KeyBinding::new("tab", AcceptSuggestion, rows),
        KeyBinding::new("enter", AcceptHighlightedSuggestion, rows),
        KeyBinding::new("up", PreviousSuggestion, rows),
        KeyBinding::new("down", NextSuggestion, rows),
        KeyBinding::new("escape", CloseSuggestions, rows),
        KeyBinding::new("escape", CloseSuggestions, Some("SuggestingReason > Input")),
        KeyBinding::new(
            SUGGEST_NAMES_ALTERNATE,
            SuggestNames,
            Some("Workspace > Input"),
        ),
    ]);
}

/// Deeper than `Running`, so that Escape leaves the panel before it cancels a query.
fn bind_value_viewer_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", LeaveValueViewer, Some(VALUE_PANEL_CONTEXT)),
        KeyBinding::new("escape", LeaveValueViewer, Some("ValuePanel > Input")),
    ]);
}
