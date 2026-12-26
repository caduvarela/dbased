//! The single registry of user actions: what each one is called, which GPUI action
//! carries it out and its default keystrokes (docs/PROJECT.md 9.4). The keymap and the
//! command palette are both built from it.

use gpui::{Action, KeyBinding, Keystroke};
use gpui_component::kbd::Kbd;

use crate::actions::{
    AddRow, ApplyChanges, AutosizeColumns, CancelExecution, CloseActiveTab, ConnectSelected,
    CopyLineDown, CopyLineUp, DeleteRow, DeleteSelectedConnection, DiscardChanges,
    DisconnectSelected, EditCell, EditSelectedConnection, ExportCsv, FocusEditor, FocusExplorer,
    FocusResults, MoveLineDown, MoveLineUp, NewConnection, NewTab, OpenCommandPalette,
    OpenSelectedTable, OpenSettings, PreviewChanges, Quit, RUNNING_CONTEXT, RefreshMetadata,
    RevertRow, RunAll, RunCurrent, SelectNextStatement, SelectPreviousStatement, SetCellDefault,
    SetCellNull, ShowAbout, ToggleExplorer, ToggleTheme, UseDarkTheme, UseLightTheme,
    UseSystemTheme, WORKSPACE_CONTEXT,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionId {
    CommandPalette,
    NewTab,
    CloseTab,
    RunCurrent,
    RunAll,
    Cancel,
    SelectPreviousStatement,
    SelectNextStatement,
    MoveLineUp,
    MoveLineDown,
    CopyLineUp,
    CopyLineDown,
    ExportCsv,
    AutosizeColumns,
    NewConnection,
    EditConnection,
    DeleteConnection,
    Connect,
    Disconnect,
    RefreshMetadata,
    OpenTable,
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
    Quit,
    LightTheme,
    DarkTheme,
    SystemTheme,
    ToggleExplorer,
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

/// A default binding.
#[derive(Debug, Clone, Copy)]
pub struct Shortcut {
    pub keys: &'static str,
    /// Key context predicates the keystrokes are bound in.
    pub contexts: &'static [&'static str],
}

pub struct ActionSpec {
    pub id: ActionId,
    pub title: &'static str,
    pub shortcut: Option<Shortcut>,
    action: fn() -> Box<dyn Action>,
    binding: fn(&'static str, &'static str) -> KeyBinding,
}

impl ActionSpec {
    pub fn action(&self) -> Box<dyn Action> {
        (self.action)()
    }

    pub fn key_bindings(&self) -> Vec<KeyBinding> {
        let Some(shortcut) = self.shortcut else {
            return Vec::new();
        };
        shortcut
            .contexts
            .iter()
            .map(|context| (self.binding)(shortcut.keys, context))
            .collect()
    }

    /// The default keystroke, for showing next to the title.
    pub fn keystroke(&self) -> Option<Keystroke> {
        Keystroke::parse(self.shortcut?.keys).ok()
    }

    /// The palette does not list the action that opens it.
    pub fn listed_in_palette(&self) -> bool {
        self.id != ActionId::CommandPalette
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
        Some(keystroke) => format!("{}  {}", spec.title, Kbd::format(&keystroke)),
        None => spec.title.to_string(),
    }
}

const WORKSPACE: &[&str] = &[WORKSPACE_CONTEXT];
// @NOTE: the editor owns some keys in its "Input" context, so they are bound there too.
const EDITOR_AND_WORKSPACE: &[&str] = &["Input", WORKSPACE_CONTEXT];
// @NOTE: scoped to inputs inside the workspace, so dialog inputs keep their own keys.
const ANYWHERE_IN_WORKSPACE: &[&str] = &["Workspace > Input", WORKSPACE_CONTEXT];
const IN_EDITOR: &[&str] = &["Workspace > Input"];
// @NOTE: deeper than the tree's own "Tree" context, so Enter reaches this action first; it
// passes the key on when the selected row is not a table.
const IN_EXPLORER_TREE: &[&str] = &["Explorer > Tree"];
const WHILE_RUNNING: &[&str] = &["Running > Input", RUNNING_CONTEXT];

const fn bound(keys: &'static str, contexts: &'static [&'static str]) -> Option<Shortcut> {
    Some(Shortcut { keys, contexts })
}

fn boxed<A: Action + Default>() -> Box<dyn Action> {
    Box::new(A::default())
}

fn binding<A: Action + Default>(keys: &'static str, context: &'static str) -> KeyBinding {
    KeyBinding::new(keys, A::default(), Some(context))
}

const fn spec<A: Action + Default>(
    id: ActionId,
    title: &'static str,
    shortcut: Option<Shortcut>,
) -> ActionSpec {
    ActionSpec {
        id,
        title,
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
        "Command palette",
        bound(secondary!("shift-p"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<NewTab>(
        ActionId::NewTab,
        "New tab",
        bound(secondary!("t"), WORKSPACE),
    ),
    spec::<CloseActiveTab>(
        ActionId::CloseTab,
        "Close tab",
        bound(secondary!("w"), WORKSPACE),
    ),
    spec::<RunCurrent>(
        ActionId::RunCurrent,
        "Run current statement",
        bound(secondary!("enter"), EDITOR_AND_WORKSPACE),
    ),
    spec::<RunAll>(
        ActionId::RunAll,
        "Run all",
        bound(secondary!("shift-enter"), EDITOR_AND_WORKSPACE),
    ),
    spec::<CancelExecution>(ActionId::Cancel, "Cancel", bound("escape", WHILE_RUNNING)),
    spec::<SelectPreviousStatement>(
        ActionId::SelectPreviousStatement,
        "Select previous statement",
        bound("alt-up", IN_EDITOR),
    ),
    spec::<SelectNextStatement>(
        ActionId::SelectNextStatement,
        "Select next statement",
        bound("alt-down", IN_EDITOR),
    ),
    spec::<MoveLineUp>(
        ActionId::MoveLineUp,
        "Move line up",
        bound(MOVE_LINE_UP, IN_EDITOR),
    ),
    spec::<MoveLineDown>(
        ActionId::MoveLineDown,
        "Move line down",
        bound(MOVE_LINE_DOWN, IN_EDITOR),
    ),
    spec::<CopyLineUp>(
        ActionId::CopyLineUp,
        "Copy line up",
        bound("shift-alt-up", IN_EDITOR),
    ),
    spec::<CopyLineDown>(
        ActionId::CopyLineDown,
        "Copy line down",
        bound("shift-alt-down", IN_EDITOR),
    ),
    spec::<ExportCsv>(
        ActionId::ExportCsv,
        "Export CSV…",
        bound(secondary!("shift-x"), WORKSPACE),
    ),
    spec::<AutosizeColumns>(ActionId::AutosizeColumns, "Autosize all columns", None),
    spec::<NewConnection>(
        ActionId::NewConnection,
        "New connection…",
        bound(secondary!("shift-n"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<EditSelectedConnection>(
        ActionId::EditConnection,
        "Edit connection…",
        bound("f4", WORKSPACE),
    ),
    spec::<DeleteSelectedConnection>(
        ActionId::DeleteConnection,
        "Delete connection…",
        bound("shift-delete", IN_EXPLORER_TREE),
    ),
    spec::<ConnectSelected>(
        ActionId::Connect,
        "Connect",
        bound(secondary!("shift-o"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<DisconnectSelected>(
        ActionId::Disconnect,
        "Disconnect",
        bound(secondary!("alt-o"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<RefreshMetadata>(
        ActionId::RefreshMetadata,
        "Refresh metadata",
        bound("f5", ANYWHERE_IN_WORKSPACE),
    ),
    spec::<OpenSelectedTable>(
        ActionId::OpenTable,
        "Open table",
        bound("enter", IN_EXPLORER_TREE),
    ),
    spec::<OpenSettings>(
        ActionId::Settings,
        "Settings…",
        bound(secondary!(","), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<UseLightTheme>(ActionId::LightTheme, "Light theme", None),
    spec::<UseDarkTheme>(ActionId::DarkTheme, "Dark theme", None),
    spec::<UseSystemTheme>(ActionId::SystemTheme, "System theme", None),
    spec::<ToggleTheme>(
        ActionId::ToggleTheme,
        "Toggle theme",
        bound(secondary!("shift-d"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<FocusExplorer>(
        ActionId::FocusExplorer,
        "Focus explorer",
        bound(secondary!("shift-e"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<FocusEditor>(
        ActionId::FocusEditor,
        "Focus editor",
        bound(secondary!("1"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<FocusResults>(
        ActionId::FocusResults,
        "Focus results",
        bound(secondary!("2"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<ToggleExplorer>(
        ActionId::ToggleExplorer,
        "Show explorer",
        bound(secondary!("b"), ANYWHERE_IN_WORKSPACE),
    ),
    spec::<EditCell>(ActionId::EditCell, "Edit cell", bound("f2", WORKSPACE)),
    spec::<SetCellNull>(
        ActionId::SetCellNull,
        "Set cell to NULL",
        bound(secondary!("alt-n"), WORKSPACE),
    ),
    spec::<SetCellDefault>(
        ActionId::SetCellDefault,
        "Set cell to its default (new row)",
        None,
    ),
    spec::<AddRow>(ActionId::AddRow, "Add row", bound("alt-insert", WORKSPACE)),
    spec::<DeleteRow>(
        ActionId::DeleteRow,
        "Delete row",
        bound("alt-delete", WORKSPACE),
    ),
    spec::<RevertRow>(
        ActionId::RevertRow,
        "Revert row",
        bound(secondary!("alt-z"), WORKSPACE),
    ),
    spec::<DiscardChanges>(
        ActionId::DiscardChanges,
        "Discard all changes",
        bound(secondary!("alt-backspace"), WORKSPACE),
    ),
    spec::<PreviewChanges>(
        ActionId::PreviewChanges,
        "Preview changes",
        bound(secondary!("shift-s"), WORKSPACE),
    ),
    spec::<ApplyChanges>(
        ActionId::ApplyChanges,
        "Apply changes",
        bound(secondary!("s"), WORKSPACE),
    ),
    spec::<ShowAbout>(ActionId::About, "About DBased", None),
    spec::<Quit>(
        ActionId::Quit,
        "Quit",
        bound(secondary!("q"), ANYWHERE_IN_WORKSPACE),
    ),
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn titles_and_actions_are_unique() {
        let titles: HashSet<&str> = ACTIONS.iter().map(|spec| spec.title).collect();
        assert_eq!(titles.len(), ACTIONS.len());
        for (index, spec) in ACTIONS.iter().enumerate() {
            let action = spec.action();
            let duplicate = ACTIONS[index + 1..]
                .iter()
                .any(|other| other.id == spec.id || other.action().partial_eq(action.as_ref()));
            assert!(!duplicate, "{} is registered twice", spec.title);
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
            for context in shortcut.contexts {
                assert!(
                    taken.insert((shortcut.keys, *context)),
                    "{} is bound twice in {context}",
                    shortcut.keys
                );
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
        assert_eq!(tooltip(ActionId::AutosizeColumns), "Autosize all columns");
    }

    #[test]
    fn only_the_palette_itself_is_left_out_of_the_palette() {
        let hidden: Vec<ActionId> = ACTIONS
            .iter()
            .filter(|spec| !spec.listed_in_palette())
            .map(|spec| spec.id)
            .collect();
        assert_eq!(hidden, vec![ActionId::CommandPalette]);
    }
}
