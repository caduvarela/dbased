//! The single registry of user actions: what each one is called, which GPUI action
//! carries it out and its default keystrokes (docs/PROJECT.md 9.4). The keymap and the
//! command palette are both built from it.

use crate::i18n;
use gpui::{Action, KeyBinding, Keystroke};
use gpui_component::{
    input::{Copy, Cut, Paste, Redo, Search, SelectAll, Undo},
    kbd::Kbd,
};

use crate::actions::CheckForUpdates;
use crate::actions::ShowBackgroundTasks;
use crate::actions::ToggleLineComment;
use crate::actions::{
    AddRow, ApplyChanges, AutosizeColumns, CancelExecution, CloseActiveTab, ConnectSelected,
    CopyLineDown, CopyLineUp, DeleteFolder, DeleteRow, DeleteSelectedConnection, DiscardChanges,
    DisconnectSelected, EditCell, EditSelectedConnection, ExportResult, FocusEditor, FocusExplorer,
    FocusResults, FormatSql, MoveLineDown, MoveLineUp, MoveRowDown, MoveRowUp, MoveToFolder,
    NewConnection, NewConnectionHere, NewFolder, NewTab, NextTab, OpenCommandPalette, OpenHistory,
    OpenSearch, OpenSelectedTable, OpenSettings, PreviewChanges, PreviousTab, Quit,
    RUNNING_CONTEXT, RefreshMetadata, RenameFolder, ReopenClosedTab, RevertRow, RunAll, RunCurrent,
    RunWithOtherValues, SelectNextStatement, SelectPreviousStatement, SetCellDefault, SetCellNull,
    ShowAbout, SuggestNames, ToggleAskingParameters, ToggleExplorer, ToggleTheme, UseDarkTheme,
    UseLightTheme, UseSystemTheme, WORKSPACE_CONTEXT,
};
use crate::actions::{
    CommitTransaction, RollbackTransaction, UseTransactionManual, UseTransactionOff,
    UseTransactionSmart,
};
use crate::actions::{
    CopyAsCsv, CopyAsInList, CopyAsInsert, CopyAsJson, CopyAsMarkdown, CopyWithHeaders, OpenCopyAs,
    SelectColumns, SelectRows,
};
use crate::actions::{
    CopyDdl, CopyDefinition, OpenDdlInQuery, ShowStructure, ViewColumns, ViewData, ViewDdl,
    ViewIndexes, ViewKeys, ViewTriggers,
};
use crate::actions::{ExportConnections, ImportConnections};
use crate::actions::{FocusValueViewer, SaveValueAs, ToggleValueViewer};
use crate::actions::{GoToKey, OpenKeyInNewTab, StepBack, StepForward};
use crate::actions::{NewQueryHere, RenameQuery, RunIntoNewTab, SaveQuery};
use crate::actions::{PickConnection, ResetZoom, ZoomIn, ZoomOut};
use crate::actions::{SelectAllOccurrences, SelectNextOccurrence, SkipOccurrence, UndoLastCursor};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionId {
    CommandPalette,
    Search,
    NewTab,
    NewQueryHere,
    SaveQuery,
    RenameQuery,
    CloseTab,
    ReopenTab,
    History,
    BackgroundTasks,
    NextTab,
    PreviousTab,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    RunCurrent,
    RunAll,
    RunIntoNewTab,
    RunWithOtherValues,
    AskParameters,
    Cancel,
    Commit,
    Rollback,
    TransactionOff,
    TransactionSmart,
    TransactionManual,
    SelectPreviousStatement,
    SelectNextStatement,
    MoveLineUp,
    MoveLineDown,
    CopyLineUp,
    CopyLineDown,
    ToggleComment,
    SelectNextOccurrence,
    SkipOccurrence,
    UndoLastCursor,
    SelectAllOccurrences,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    SelectRows,
    SelectColumns,
    CopyAs,
    CopyWithHeaders,
    CopyAsCsv,
    CopyAsJson,
    CopyAsMarkdown,
    CopyAsInsert,
    CopyAsInList,
    SuggestNames,
    FormatSql,
    Find,
    PickConnection,
    ExportResult,
    GoToKey,
    OpenKeyInNewTab,
    StepBack,
    StepForward,
    AutosizeColumns,
    NewConnection,
    EditConnection,
    DeleteConnection,
    Connect,
    Disconnect,
    RefreshMetadata,
    OpenTable,
    NewFolder,
    ExportConnections,
    ImportConnections,
    NewConnectionInFolder,
    RenameFolder,
    DeleteFolder,
    MoveToFolder,
    MoveRowUp,
    MoveRowDown,
    ToggleTheme,
    FocusExplorer,
    FocusEditor,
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
    Settings,
    About,
    CheckForUpdates,
    Quit,
    LightTheme,
    DarkTheme,
    SystemTheme,
    ToggleExplorer,
    ShowValue,
    GoToValue,
    SaveValueAs,
    ShowStructure,
    ViewData,
    ViewColumns,
    ViewIndexes,
    ViewKeys,
    ViewTriggers,
    ViewDdl,
    CopyDefinition,
    CopyDdl,
    OpenDdlInQuery,
}

/// The platform's main modifier in front of `keys`: Cmd on macOS, Ctrl elsewhere.
#[cfg(target_os = "macos")]
macro_rules! secondary {
    ($keys:literal) => {
        concat!("cmd-", $keys)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! secondary {
    ($keys:literal) => {
        concat!("ctrl-", $keys)
    };
}

// @NOTE: the one line command that differs from VS Code, which moves with Alt: here
// Alt+Up/Down select statements. On macOS Ctrl+arrows belong to the system.
#[cfg(target_os = "macos")]
const MOVE_LINE_UP: &str = "ctrl-cmd-up";
#[cfg(target_os = "macos")]
const MOVE_LINE_DOWN: &str = "ctrl-cmd-down";
#[cfg(not(target_os = "macos"))]
const MOVE_LINE_UP: &str = "ctrl-up";
#[cfg(not(target_os = "macos"))]
const MOVE_LINE_DOWN: &str = "ctrl-down";

// @NOTE: on macOS Alt+digit types a symbol; Cmd+1 and Cmd+2 already move the focus.
#[cfg(target_os = "macos")]
macro_rules! view_keys {
    ($digit:literal) => {
        concat!("ctrl-", $digit)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! view_keys {
    ($digit:literal) => {
        concat!("alt-", $digit)
    };
}

/// The second binding of "Suggest names": input methods often take Ctrl+Space.
pub const SUGGEST_NAMES_ALTERNATE: &str = secondary!("i");

/// The search box's second way to act on a row (docs/PROJECT.md 14.5).
pub const INSERT_NAME_KEYS: &str = secondary!("enter");

/// Opens the folder of the highlighted background task.
pub const OPEN_TASK_FOLDER_KEYS: &str = secondary!("enter");
/// The Query History's keys for the highlighted entry.
pub const COPY_HISTORY_KEYS: &str = secondary!("shift-c");
pub const REMOVE_HISTORY_KEYS: &str = "shift-delete";

#[cfg(target_os = "macos")]
const REDO: &str = "cmd-shift-z";
#[cfg(not(target_os = "macos"))]
const REDO: &str = "ctrl-y";

/// A default binding.
#[derive(Debug, Clone, Copy)]
pub struct Shortcut {
    pub keys: &'static str,
    /// Also bound, never shown.
    pub alternates: &'static [&'static str],
    /// Key context predicates the keystrokes are bound in.
    pub contexts: &'static [&'static str],
}

pub struct ActionSpec {
    pub id: ActionId,
    /// Where the title is in the locale files.
    pub key: &'static str,
    pub shortcut: Option<Shortcut>,
    action: fn() -> Box<dyn Action>,
    binding: fn(&'static str, &'static str) -> KeyBinding,
}

impl ActionSpec {
    /// The title in the current language.
    pub fn title(&self) -> &'static str {
        i18n::text(self.key)
    }

    /// The title the palette also searches by, whatever the language.
    pub fn english_title(&self) -> &'static str {
        i18n::text_in(i18n::ENGLISH, self.key)
    }

    pub fn action(&self) -> Box<dyn Action> {
        (self.action)()
    }

    pub fn key_bindings(&self) -> Vec<KeyBinding> {
        let Some(shortcut) = self.shortcut else {
            return Vec::new();
        };
        shortcut
            .all_keys()
            .flat_map(|keys| {
                let bind = move |context: &&'static str| (self.binding)(keys, context);
                shortcut.contexts.iter().map(bind)
            })
            .collect()
    }

    /// The default keystroke, for showing next to the title.
    pub fn keystroke(&self) -> Option<Keystroke> {
        Keystroke::parse(self.shortcut?.keys).ok()
    }

    /// The box lists neither the actions that open it nor the ones about the text or
    /// cell that has the keyboard, which the box takes away.
    pub fn listed_in_search(&self) -> bool {
        !matches!(
            self.id,
            ActionId::CommandPalette
                | ActionId::Search
                | ActionId::Undo
                | ActionId::Redo
                | ActionId::Cut
                | ActionId::Copy
                | ActionId::Paste
                | ActionId::SelectAll
                | ActionId::Find
                | ActionId::CopyDefinition
        )
    }
}

pub fn find(id: ActionId) -> Option<&'static ActionSpec> {
    ACTIONS.iter().find(|spec| spec.id == id)
}

/// What a control for `id` says on hover: the action's title and its default shortcut.
pub fn tooltip(id: ActionId) -> String {
    let Some(spec) = find(id) else {
        return String::new();
    };
    match spec.keystroke() {
        Some(keystroke) => format!("{}  {}", spec.title(), Kbd::format(&keystroke)),
        None => spec.title().to_string(),
    }
}

const WORKSPACE: &[&str] = &[WORKSPACE_CONTEXT];
// @NOTE: inputs bind these keys themselves; the shortcut is only shown next to the title.
const BOUND_BY_INPUTS: &[&str] = &[];
// @NOTE: the cell editor's own binding is deeper and wins while a cell is being edited.
const IN_GRID: &[&str] = &["DataTable"];
// @NOTE: the field of a cell being edited keeps its own keys.
const IN_GRID_NOT_EDITING: &[&str] = &["DataTable && !Input"];
// @NOTE: the editor owns some keys in its "Input" context, so they are bound there too.
const EDITOR_AND_WORKSPACE: &[&str] = &["Input", WORKSPACE_CONTEXT];
// @NOTE: scoped to inputs inside the workspace, so dialog inputs keep their own keys.
const ANYWHERE_IN_WORKSPACE: &[&str] = &["Workspace > Input", WORKSPACE_CONTEXT];
const IN_EDITOR: &[&str] = &["Workspace > Input"];
const IN_SQL_EDITOR: &[&str] = &["SqlEditor > Input"];
// @NOTE: deeper than the tree's own "Tree" context, so Enter reaches this action first; it
// passes the key on when the selected row is not a table.
const IN_EXPLORER_TREE: &[&str] = &["Explorer > Tree"];
const WHILE_RUNNING: &[&str] = &["Running > Input", RUNNING_CONTEXT];

impl Shortcut {
    /// The shown keystroke, then the others.
    fn all_keys(self) -> impl Iterator<Item = &'static str> {
        std::iter::once(self.keys).chain(self.alternates.iter().copied())
    }
}

const fn bound(keys: &'static str, contexts: &'static [&'static str]) -> Option<Shortcut> {
    bound_also(keys, &[], contexts)
}

const fn bound_also(
    keys: &'static str,
    alternates: &'static [&'static str],
    contexts: &'static [&'static str],
) -> Option<Shortcut> {
    Some(Shortcut {
        keys,
        alternates,
        contexts,
    })
}

fn boxed<A: Action + Default>() -> Box<dyn Action> {
    Box::new(A::default())
}

fn binding<A: Action + Default>(keys: &'static str, context: &'static str) -> KeyBinding {
    KeyBinding::new(keys, A::default(), Some(context))
}

const fn spec<A: Action + Default>(
    id: ActionId,
    key: &'static str,
    shortcut: Option<Shortcut>,
) -> ActionSpec {
    ActionSpec {
        id,
        key,
        shortcut,
        action: boxed::<A>,
        binding: binding::<A>,
    }
}

/// Every action, in the order the palette lists them for an empty query. The default
/// keymap is VS Code-like.
pub const ACTIONS: &[ActionSpec] = &[
    spec::<OpenCommandPalette>(
        ActionId::CommandPalette,
        "action.command_palette",
        bound(secondary!("shift-p"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<OpenSearch>(
        ActionId::Search,
        "action.search",
        bound_also(secondary!("k"), &[secondary!("p")], ANYWHERE_IN_WORKSPACE),
    ),
    spec::<NewTab>(
        ActionId::NewTab,
        "action.new_tab",
        bound(secondary!("t"), WORKSPACE),
    ),
    spec::<CloseActiveTab>(
        ActionId::CloseTab,
        "action.close_tab",
        bound_also(secondary!("w"), &[secondary!("shift-w")], WORKSPACE),
    ),
    spec::<ReopenClosedTab>(
        ActionId::ReopenTab,
        "action.reopen_tab",
        bound(secondary!("shift-t"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<NewQueryHere>(
        ActionId::NewQueryHere,
        "action.new_query_here",
        bound(secondary!("["), ANYWHERE_IN_WORKSPACE),
    ),
    // @NOTE: deeper than "Apply changes" on the same keys, which also falls back to this.
    spec::<SaveQuery>(
        ActionId::SaveQuery,
        "action.save_query",
        bound(secondary!("s"), IN_SQL_EDITOR),
    ),
    spec::<RenameQuery>(ActionId::RenameQuery, "action.rename_query", None),
    spec::<OpenHistory>(
        ActionId::History,
        "action.history",
        bound(secondary!("shift-h"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<ShowBackgroundTasks>(ActionId::BackgroundTasks, "action.background_tasks", None),
    // @NOTE: Ctrl on macOS too, where Cmd+Tab switches applications.
    spec::<NextTab>(
        ActionId::NextTab,
        "action.next_tab",
        bound("ctrl-tab", ANYWHERE_IN_WORKSPACE),
    ),
    spec::<PreviousTab>(
        ActionId::PreviousTab,
        "action.previous_tab",
        bound("ctrl-shift-tab", ANYWHERE_IN_WORKSPACE),
    ),
    // @NOTE: "+" is shifted on US and ABNT2, and arrives as "+" or "=" without the shift;
    // Windows calls the keypad keys by their characters, Linux "add" and "subtract".
    spec::<ZoomIn>(
        ActionId::ZoomIn,
        "action.zoom_in",
        bound_also(
            secondary!("+"),
            &[secondary!("="), secondary!("shift-+"), secondary!("add")],
            IN_SQL_EDITOR,
        ),
    ),
    spec::<ZoomOut>(
        ActionId::ZoomOut,
        "action.zoom_out",
        bound_also(secondary!("-"), &[secondary!("subtract")], IN_SQL_EDITOR),
    ),
    spec::<ResetZoom>(
        ActionId::ResetZoom,
        "action.reset_zoom",
        bound(secondary!("0"), IN_SQL_EDITOR),
    ),
    spec::<RunCurrent>(
        ActionId::RunCurrent,
        "action.run_current",
        bound(secondary!("enter"), EDITOR_AND_WORKSPACE),
    ),
    spec::<RunIntoNewTab>(
        ActionId::RunIntoNewTab,
        "action.run_into_new_tab",
        bound(secondary!("\\"), EDITOR_AND_WORKSPACE),
    ),
    spec::<RunAll>(
        ActionId::RunAll,
        "action.run_all",
        bound(secondary!("shift-enter"), EDITOR_AND_WORKSPACE),
    ),
    spec::<RunWithOtherValues>(
        ActionId::RunWithOtherValues,
        "action.run_with_values",
        bound(secondary!("alt-enter"), EDITOR_AND_WORKSPACE),
    ),
    spec::<ToggleAskingParameters>(ActionId::AskParameters, "action.ask_parameters", None),
    spec::<CancelExecution>(
        ActionId::Cancel,
        "action.cancel",
        bound("escape", WHILE_RUNNING),
    ),
    // @NOTE: no keys, so that nothing is saved or undone by a slip of the hand.
    spec::<CommitTransaction>(ActionId::Commit, "action.commit", None),
    spec::<RollbackTransaction>(ActionId::Rollback, "action.rollback", None),
    spec::<UseTransactionOff>(ActionId::TransactionOff, "action.transaction_off", None),
    spec::<UseTransactionSmart>(ActionId::TransactionSmart, "action.transaction_smart", None),
    spec::<UseTransactionManual>(
        ActionId::TransactionManual,
        "action.transaction_manual",
        None,
    ),
    spec::<SelectPreviousStatement>(
        ActionId::SelectPreviousStatement,
        "action.select_previous_statement",
        bound("alt-up", IN_EDITOR),
    ),
    spec::<SelectNextStatement>(
        ActionId::SelectNextStatement,
        "action.select_next_statement",
        bound("alt-down", IN_EDITOR),
    ),
    spec::<MoveLineUp>(
        ActionId::MoveLineUp,
        "action.move_line_up",
        bound(MOVE_LINE_UP, IN_EDITOR),
    ),
    spec::<MoveLineDown>(
        ActionId::MoveLineDown,
        "action.move_line_down",
        bound(MOVE_LINE_DOWN, IN_EDITOR),
    ),
    spec::<CopyLineUp>(
        ActionId::CopyLineUp,
        "action.copy_line_up",
        bound("shift-alt-up", IN_EDITOR),
    ),
    spec::<CopyLineDown>(
        ActionId::CopyLineDown,
        "action.copy_line_down",
        bound("shift-alt-down", IN_EDITOR),
    ),
    // @NOTE: an ABNT2 keyboard has a key of its own for `;`, where others have `/`.
    spec::<ToggleLineComment>(
        ActionId::ToggleComment,
        "action.toggle_comment",
        bound_also(secondary!("/"), &[secondary!(";")], IN_EDITOR),
    ),
    spec::<SelectNextOccurrence>(
        ActionId::SelectNextOccurrence,
        "action.select_next_occurrence",
        bound(secondary!("d"), IN_SQL_EDITOR),
    ),
    spec::<SkipOccurrence>(
        ActionId::SkipOccurrence,
        "action.skip_occurrence",
        bound("shift-alt-d", IN_SQL_EDITOR),
    ),
    spec::<UndoLastCursor>(
        ActionId::UndoLastCursor,
        "action.undo_last_cursor",
        bound(secondary!("u"), IN_SQL_EDITOR),
    ),
    spec::<SelectAllOccurrences>(
        ActionId::SelectAllOccurrences,
        "action.select_all_occurrences",
        bound(secondary!("shift-l"), IN_SQL_EDITOR),
    ),
    spec::<Undo>(
        ActionId::Undo,
        "action.undo",
        bound(secondary!("z"), BOUND_BY_INPUTS),
    ),
    spec::<Redo>(ActionId::Redo, "action.redo", bound(REDO, BOUND_BY_INPUTS)),
    spec::<Cut>(
        ActionId::Cut,
        "action.cut",
        bound(secondary!("x"), BOUND_BY_INPUTS),
    ),
    spec::<Copy>(
        ActionId::Copy,
        "action.copy",
        bound(secondary!("c"), IN_GRID),
    ),
    spec::<Paste>(
        ActionId::Paste,
        "action.paste",
        bound(secondary!("v"), BOUND_BY_INPUTS),
    ),
    spec::<SelectAll>(
        ActionId::SelectAll,
        "action.select_all",
        bound(secondary!("a"), IN_GRID_NOT_EDITING),
    ),
    spec::<SelectRows>(
        ActionId::SelectRows,
        "action.select_rows",
        bound("shift-space", IN_GRID_NOT_EDITING),
    ),
    spec::<SelectColumns>(
        ActionId::SelectColumns,
        "action.select_columns",
        bound(secondary!("space"), IN_GRID_NOT_EDITING),
    ),
    spec::<OpenCopyAs>(
        ActionId::CopyAs,
        "action.copy_as",
        bound(secondary!("shift-c"), IN_GRID_NOT_EDITING),
    ),
    spec::<CopyWithHeaders>(ActionId::CopyWithHeaders, "action.copy_with_headers", None),
    spec::<CopyAsCsv>(ActionId::CopyAsCsv, "action.copy_as_csv", None),
    spec::<CopyAsJson>(ActionId::CopyAsJson, "action.copy_as_json", None),
    spec::<CopyAsMarkdown>(ActionId::CopyAsMarkdown, "action.copy_as_markdown", None),
    spec::<CopyAsInsert>(ActionId::CopyAsInsert, "action.copy_as_insert", None),
    spec::<CopyAsInList>(ActionId::CopyAsInList, "action.copy_as_in_list", None),
    spec::<SuggestNames>(
        ActionId::SuggestNames,
        "action.suggest_names",
        bound("ctrl-space", IN_EDITOR),
    ),
    spec::<FormatSql>(
        ActionId::FormatSql,
        "action.format_sql",
        bound("shift-alt-f", IN_EDITOR),
    ),
    // @NOTE: the editor binds these keys; the menu sends the action to it.
    spec::<Search>(
        ActionId::Find,
        "action.find",
        bound(secondary!("f"), BOUND_BY_INPUTS),
    ),
    spec::<PickConnection>(
        ActionId::PickConnection,
        "action.pick_connection",
        bound(secondary!("l"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<ExportResult>(
        ActionId::ExportResult,
        "action.export",
        bound(secondary!("shift-x"), WORKSPACE),
    ),
    spec::<GoToKey>(
        ActionId::GoToKey,
        "action.go_to_key",
        bound("f12", WORKSPACE),
    ),
    spec::<OpenKeyInNewTab>(
        ActionId::OpenKeyInNewTab,
        "action.open_key_in_new_tab",
        bound("shift-f12", WORKSPACE),
    ),
    spec::<StepBack>(
        ActionId::StepBack,
        "action.step_back",
        bound("alt-left", WORKSPACE),
    ),
    spec::<StepForward>(
        ActionId::StepForward,
        "action.step_forward",
        bound("alt-right", WORKSPACE),
    ),
    spec::<AutosizeColumns>(ActionId::AutosizeColumns, "action.autosize_columns", None),
    spec::<NewConnection>(
        ActionId::NewConnection,
        "action.new_connection",
        bound(secondary!("shift-n"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<EditSelectedConnection>(
        ActionId::EditConnection,
        "action.edit_connection",
        bound("f4", WORKSPACE),
    ),
    spec::<DeleteSelectedConnection>(
        ActionId::DeleteConnection,
        "action.delete_connection",
        bound("shift-delete", IN_EXPLORER_TREE),
    ),
    spec::<ConnectSelected>(
        ActionId::Connect,
        "action.connect",
        bound(secondary!("shift-o"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<DisconnectSelected>(
        ActionId::Disconnect,
        "action.disconnect",
        bound(secondary!("alt-o"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<RefreshMetadata>(
        ActionId::RefreshMetadata,
        "action.refresh_metadata",
        bound("f5", ANYWHERE_IN_WORKSPACE),
    ),
    spec::<OpenSelectedTable>(
        ActionId::OpenTable,
        "action.open_table",
        bound("enter", IN_EXPLORER_TREE),
    ),
    spec::<NewFolder>(ActionId::NewFolder, "action.new_folder", None),
    spec::<NewConnectionHere>(
        ActionId::NewConnectionInFolder,
        "action.new_connection_here",
        None,
    ),
    spec::<RenameFolder>(
        ActionId::RenameFolder,
        "action.rename_folder",
        bound("f2", IN_EXPLORER_TREE),
    ),
    spec::<DeleteFolder>(
        ActionId::DeleteFolder,
        "action.delete_folder",
        bound("delete", IN_EXPLORER_TREE),
    ),
    spec::<MoveToFolder>(ActionId::MoveToFolder, "action.move_to_folder", None),
    spec::<MoveRowUp>(
        ActionId::MoveRowUp,
        "action.move_up",
        bound("alt-up", IN_EXPLORER_TREE),
    ),
    spec::<MoveRowDown>(
        ActionId::MoveRowDown,
        "action.move_down",
        bound("alt-down", IN_EXPLORER_TREE),
    ),
    spec::<OpenSettings>(
        ActionId::Settings,
        "action.settings",
        bound(secondary!(","), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<ExportConnections>(
        ActionId::ExportConnections,
        "action.export_connections",
        None,
    ),
    spec::<ImportConnections>(
        ActionId::ImportConnections,
        "action.import_connections",
        None,
    ),
    spec::<UseLightTheme>(ActionId::LightTheme, "action.light_theme", None),
    spec::<UseDarkTheme>(ActionId::DarkTheme, "action.dark_theme", None),
    spec::<UseSystemTheme>(ActionId::SystemTheme, "action.system_theme", None),
    spec::<ToggleTheme>(
        ActionId::ToggleTheme,
        "action.toggle_theme",
        bound(secondary!("shift-d"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<FocusExplorer>(
        ActionId::FocusExplorer,
        "action.focus_explorer",
        bound(secondary!("shift-e"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<FocusEditor>(
        ActionId::FocusEditor,
        "action.focus_editor",
        bound(secondary!("1"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<FocusResults>(
        ActionId::FocusResults,
        "action.focus_results",
        bound(secondary!("2"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<ToggleValueViewer>(
        ActionId::ShowValue,
        "action.show_value",
        bound("f7", ANYWHERE_IN_WORKSPACE),
    ),
    spec::<FocusValueViewer>(
        ActionId::GoToValue,
        "action.go_to_value",
        bound("shift-f7", ANYWHERE_IN_WORKSPACE),
    ),
    spec::<SaveValueAs>(ActionId::SaveValueAs, "action.save_value_as", None),
    spec::<ToggleExplorer>(
        ActionId::ToggleExplorer,
        "action.toggle_explorer",
        bound(secondary!("b"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<EditCell>(
        ActionId::EditCell,
        "action.edit_cell",
        bound("f2", WORKSPACE),
    ),
    spec::<SetCellNull>(
        ActionId::SetCellNull,
        "action.set_cell_null",
        bound(secondary!("alt-n"), WORKSPACE),
    ),
    spec::<SetCellDefault>(ActionId::SetCellDefault, "action.set_cell_default", None),
    spec::<AddRow>(
        ActionId::AddRow,
        "action.add_row",
        bound("alt-insert", WORKSPACE),
    ),
    spec::<DeleteRow>(
        ActionId::DeleteRow,
        "action.delete_row",
        bound("alt-delete", WORKSPACE),
    ),
    spec::<RevertRow>(
        ActionId::RevertRow,
        "action.revert_row",
        bound(secondary!("alt-z"), WORKSPACE),
    ),
    spec::<DiscardChanges>(
        ActionId::DiscardChanges,
        "action.discard_changes",
        bound(secondary!("alt-backspace"), WORKSPACE),
    ),
    spec::<PreviewChanges>(
        ActionId::PreviewChanges,
        "action.preview_changes",
        bound(secondary!("shift-s"), WORKSPACE),
    ),
    spec::<ApplyChanges>(
        ActionId::ApplyChanges,
        "action.apply_changes",
        bound(secondary!("s"), WORKSPACE),
    ),
    // Table details (docs/PROJECT.md Part 19).
    spec::<ShowStructure>(
        ActionId::ShowStructure,
        "action.show_structure",
        bound("alt-enter", IN_EXPLORER_TREE),
    ),
    spec::<ViewData>(
        ActionId::ViewData,
        "action.view_data",
        bound(view_keys!("1"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<ViewColumns>(
        ActionId::ViewColumns,
        "action.view_columns",
        bound(view_keys!("2"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<ViewIndexes>(
        ActionId::ViewIndexes,
        "action.view_indexes",
        bound(view_keys!("3"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<ViewKeys>(
        ActionId::ViewKeys,
        "action.view_keys",
        bound(view_keys!("4"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<ViewTriggers>(
        ActionId::ViewTriggers,
        "action.view_triggers",
        bound(view_keys!("5"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<ViewDdl>(
        ActionId::ViewDdl,
        "action.view_ddl",
        bound(view_keys!("6"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<CopyDefinition>(ActionId::CopyDefinition, "action.copy_definition", None),
    spec::<CopyDdl>(ActionId::CopyDdl, "action.copy_ddl", None),
    spec::<OpenDdlInQuery>(ActionId::OpenDdlInQuery, "action.open_ddl_in_query", None),
    spec::<ShowAbout>(ActionId::About, "action.about", None),
    spec::<CheckForUpdates>(ActionId::CheckForUpdates, "action.check_updates", None),
    spec::<Quit>(
        ActionId::Quit,
        "action.quit",
        bound(secondary!("q"), ANYWHERE_IN_WORKSPACE),
    ),
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn titles_and_actions_are_unique() {
        let titles: HashSet<&str> = ACTIONS.iter().map(|spec| spec.title()).collect();
        assert_eq!(titles.len(), ACTIONS.len());
        for (index, spec) in ACTIONS.iter().enumerate() {
            let action = spec.action();
            let duplicate = ACTIONS[index + 1..]
                .iter()
                .any(|other| other.id == spec.id || other.action().partial_eq(action.as_ref()));
            assert!(!duplicate, "{} is registered twice", spec.title());
        }
    }

    #[test]
    fn every_default_keystroke_parses_and_none_is_taken_twice() {
        let mut taken = HashSet::new();
        for spec in ACTIONS {
            let Some(shortcut) = spec.shortcut else {
                assert!(spec.key_bindings().is_empty());
                continue;
            };
            assert!(spec.keystroke().is_some(), "{}", shortcut.keys);
            for keys in shortcut.all_keys() {
                assert!(Keystroke::parse(keys).is_ok(), "{keys}");
                for context in shortcut.contexts {
                    assert!(
                        taken.insert((keys, *context)),
                        "{keys} is bound twice in {context}"
                    );
                }
            }
        }
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn a_tooltip_is_the_title_and_the_platform_shortcut() {
        assert_eq!(
            tooltip(ActionId::RunCurrent),
            "Run current statement  Ctrl+Enter"
        );
        assert_eq!(tooltip(ActionId::AddRow), "Add row  Alt+Insert");
        assert_eq!(tooltip(ActionId::ZoomIn), "Zoom in editor  Ctrl++");
        assert_eq!(tooltip(ActionId::ZoomOut), "Zoom out editor  Ctrl+-");
        assert_eq!(tooltip(ActionId::AutosizeColumns), "Autosize all columns");
    }

    #[test]
    fn the_box_leaves_out_what_opens_it_and_what_needs_the_keyboard() {
        let hidden: Vec<ActionId> = ACTIONS
            .iter()
            .filter(|spec| !spec.listed_in_search())
            .map(|spec| spec.id)
            .collect();
        let expected = vec![
            ActionId::CommandPalette,
            ActionId::Search,
            ActionId::Undo,
            ActionId::Redo,
            ActionId::Cut,
            ActionId::Copy,
            ActionId::Paste,
            ActionId::SelectAll,
            ActionId::Find,
            ActionId::CopyDefinition,
        ];
        assert_eq!(hidden, expected);
    }
}
