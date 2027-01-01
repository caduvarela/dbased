//! What the menu bar and the right-click menus hold (docs/PROJECT.md 6.4). Every entry is an
//! action of the registry, so its title and shortcut are the ones the palette shows.

use gpui::{
    Context, FocusHandle, ParentElement as _, SharedString, Styled as _, Window, div,
    prelude::FluentBuilder as _,
};
use gpui_component::{
    ActiveTheme as _, h_flex,
    kbd::Kbd,
    menu::{PopupMenu, PopupMenuItem},
    v_flex,
};

use crate::registry::{self, ActionId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Action(ActionId),
    Separator,
    /// A list of its own, opened by the action too.
    Submenu(ActionId, &'static MenuSpec),
}

#[derive(Debug, PartialEq, Eq)]
pub struct MenuSpec {
    /// Where the menu's name is in the locale files.
    pub key: &'static str,
    /// Names the menu's button for tests and screenshots.
    pub selector: &'static str,
    pub entries: &'static [Entry],
}

impl MenuSpec {
    /// The name in the current language.
    pub fn title(&self) -> &'static str {
        crate::i18n::text(self.key)
    }
}

const DISABLED_OPACITY: f32 = 0.5;

use ActionId as Id;
use Entry::{Action, Separator, Submenu};

pub const COPY_AS: MenuSpec = MenuSpec {
    key: "menu.copy_as",
    selector: "menu-copy-as",
    entries: &[
        Action(Id::CopyWithHeaders),
        Action(Id::CopyAsCsv),
        Action(Id::CopyAsJson),
        Action(Id::CopyAsMarkdown),
        Action(Id::CopyAsInsert),
        Action(Id::CopyAsInList),
    ],
};

pub const MENUS: &[MenuSpec] = &[
    MenuSpec {
        key: "menu.file",
        selector: "menu-file",
        entries: &[
            Action(Id::NewTab),
            Action(Id::NewQueryHere),
            Action(Id::CloseTab),
            Action(Id::ReopenTab),
            Separator,
            Action(Id::SaveQuery),
            Action(Id::RenameQuery),
            Separator,
            Action(Id::ExportResult),
            Action(Id::SaveValueAs),
            Separator,
            Action(Id::ExportConnections),
            Action(Id::ImportConnections),
            Separator,
            Action(Id::Settings),
            Separator,
            Action(Id::Quit),
        ],
    },
    MenuSpec {
        key: "menu.edit",
        selector: "menu-edit",
        entries: &[
            Action(Id::Undo),
            Action(Id::Redo),
            Separator,
            Action(Id::Cut),
            Action(Id::Copy),
            Action(Id::Paste),
            Action(Id::SelectAll),
            Separator,
            Action(Id::SelectNextOccurrence),
            Action(Id::SkipOccurrence),
            Action(Id::UndoLastCursor),
            Action(Id::SelectAllOccurrences),
            Separator,
            Action(Id::ToggleComment),
            Action(Id::FormatSql),
            Separator,
            Action(Id::Find),
        ],
    },
    MenuSpec {
        key: "menu.view",
        selector: "menu-view",
        entries: &[
            Action(Id::Search),
            Action(Id::History),
            Separator,
            Action(Id::ToggleExplorer),
            Action(Id::ShowValue),
            Action(Id::BackgroundTasks),
            Separator,
            Action(Id::ViewData),
            Action(Id::ViewColumns),
            Action(Id::ViewIndexes),
            Action(Id::ViewKeys),
            Action(Id::ViewTriggers),
            Action(Id::ViewDdl),
            Separator,
            Action(Id::ZoomIn),
            Action(Id::ZoomOut),
            Action(Id::ResetZoom),
            Separator,
            Action(Id::LightTheme),
            Action(Id::DarkTheme),
            Action(Id::SystemTheme),
        ],
    },
    MenuSpec {
        key: "menu.go",
        selector: "menu-go",
        entries: &[
            Action(Id::FocusEditor),
            Action(Id::FocusResults),
            Action(Id::FocusExplorer),
            Action(Id::GoToValue),
            Separator,
            Action(Id::GoToKey),
            Action(Id::OpenKeyInNewTab),
            Action(Id::StepBack),
            Action(Id::StepForward),
            Separator,
            Action(Id::NextTab),
            Action(Id::PreviousTab),
            Separator,
            Action(Id::PickConnection),
        ],
    },
    MenuSpec {
        key: "menu.connection",
        selector: "menu-connection",
        entries: &[
            Action(Id::NewConnection),
            Action(Id::NewConnectionInFolder),
            Action(Id::NewFolder),
            Separator,
            Action(Id::Connect),
            Action(Id::Disconnect),
            Action(Id::EditConnection),
            Action(Id::DeleteConnection),
            Separator,
            Action(Id::RenameFolder),
            Action(Id::DeleteFolder),
            Action(Id::MoveToFolder),
            Action(Id::MoveRowUp),
            Action(Id::MoveRowDown),
            Separator,
            Action(Id::OpenTable),
            Action(Id::ShowStructure),
            Action(Id::RefreshMetadata),
        ],
    },
    MenuSpec {
        key: "menu.query",
        selector: "menu-query",
        entries: &[
            Action(Id::RunCurrent),
            Action(Id::RunIntoNewTab),
            Action(Id::RunAll),
            Action(Id::RunWithOtherValues),
            Action(Id::AskParameters),
            Action(Id::Cancel),
            Separator,
            Action(Id::Commit),
            Action(Id::Rollback),
            Separator,
            Action(Id::TransactionOff),
            Action(Id::TransactionSmart),
            Action(Id::TransactionManual),
            Separator,
            Action(Id::SelectPreviousStatement),
            Action(Id::SelectNextStatement),
            Action(Id::SuggestNames),
        ],
    },
    MenuSpec {
        key: "menu.data",
        selector: "menu-data",
        entries: &[
            Submenu(Id::CopyAs, &COPY_AS),
            Action(Id::SelectRows),
            Action(Id::SelectColumns),
            Action(Id::AutosizeColumns),
            Separator,
            Action(Id::EditCell),
            Action(Id::SetCellNull),
            Action(Id::SetCellDefault),
            Separator,
            Action(Id::AddRow),
            Action(Id::DeleteRow),
            Action(Id::RevertRow),
            Separator,
            Action(Id::PreviewChanges),
            Action(Id::ApplyChanges),
            Action(Id::DiscardChanges),
            Separator,
            Action(Id::CopyDefinition),
            Action(Id::CopyDdl),
            Action(Id::OpenDdlInQuery),
        ],
    },
    MenuSpec {
        key: "menu.help",
        selector: "menu-help",
        entries: &[
            Action(Id::CommandPalette),
            Action(Id::CheckForUpdates),
            Action(Id::About),
        ],
    },
];

/// How one entry stands at the moment its menu opens.
#[derive(Debug, Clone)]
pub struct EntryState {
    pub id: ActionId,
    pub enabled: bool,
    pub checked: bool,
    /// Replaces the action's title, to say what exactly it will act on.
    pub title: Option<SharedString>,
    /// A line under the title, for choices whose names do not say enough.
    pub description: Option<&'static str>,
}

impl EntryState {
    pub fn new(id: ActionId, enabled: bool) -> Self {
        Self {
            id,
            enabled,
            checked: false,
            title: None,
            description: None,
        }
    }
}

/// Adds `opener`'s submenu, or its plain disabled entry when nothing in it applies.
pub fn submenu(
    menu: PopupMenu,
    opener: EntryState,
    entries: Vec<EntryState>,
    target: &FocusHandle,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(spec) = registry::find(opener.id) else {
        return menu;
    };
    if !opener.enabled {
        return entry(menu, opener, target);
    }
    let target = target.clone();
    menu.submenu(spec.title(), window, cx, move |submenu, _, _| {
        entries
            .iter()
            .fold(submenu, |menu, state| entry(menu, state.clone(), &target))
    })
}

/// Adds the entry for an action: title, shortcut and, on click, the action sent to `target`.
pub fn entry(menu: PopupMenu, state: EntryState, target: &FocusHandle) -> PopupMenu {
    let Some(spec) = registry::find(state.id) else {
        return menu;
    };
    let title = state
        .title
        .unwrap_or_else(|| SharedString::from(spec.title()));
    let shortcut = spec
        .keystroke()
        .map(|keystroke| SharedString::from(Kbd::format(&keystroke)));
    let description = state.description;
    let action = spec.action();
    let target = target.clone();
    let enabled = state.enabled;
    let item = PopupMenuItem::element(move |_, cx| {
        let muted = cx.theme().muted_foreground;
        let line = h_flex()
            .w_full()
            .gap_8()
            .justify_between()
            .child(title.clone())
            .children(
                shortcut
                    .clone()
                    .map(|shortcut| div().text_xs().text_color(muted).child(shortcut)),
            );
        v_flex()
            .w_full()
            // @NOTE: the theme's disabled colour is too close to the enabled one to tell apart.
            .when(!enabled, |row| row.opacity(DISABLED_OPACITY))
            .child(line)
            .children(
                description.map(|description| div().text_xs().text_color(muted).child(description)),
            )
    })
    .checked(state.checked)
    .disabled(!state.enabled)
    .on_click(move |_, window, cx| target.dispatch_action(action.as_ref(), window, cx));
    menu.item(item)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::registry::ACTIONS;

    #[test]
    fn every_action_is_in_one_menu_at_most_and_none_is_lost() {
        let mut listed = HashSet::new();
        let mut pending: Vec<&MenuSpec> = MENUS.iter().collect();
        while let Some(menu) = pending.pop() {
            for item in menu.entries {
                let id = match item {
                    Action(id) => *id,
                    Submenu(id, submenu) => {
                        pending.push(submenu);
                        *id
                    }
                    Separator => continue,
                };
                let title = registry::find(id).map(|spec| spec.title());
                assert!(listed.insert(title), "{title:?} is in two menus");
            }
        }
        for spec in ACTIONS {
            assert!(
                listed.contains(&Some(spec.title())) || spec.listed_in_search(),
                "{} is in no menu and not in the palette",
                spec.title()
            );
        }
    }

    #[test]
    fn edit_holds_only_what_changes_or_finds_text() {
        let edit = &MENUS[1];

        let entries: Vec<ActionId> = edit
            .entries
            .iter()
            .filter_map(|entry| match entry {
                Action(id) => Some(*id),
                _ => None,
            })
            .collect();

        let expected = [
            Id::Undo,
            Id::Redo,
            Id::Cut,
            Id::Copy,
            Id::Paste,
            Id::SelectAll,
            Id::SelectNextOccurrence,
            Id::SkipOccurrence,
            Id::UndoLastCursor,
            Id::SelectAllOccurrences,
            Id::ToggleComment,
            Id::FormatSql,
            Id::Find,
        ];
        assert_eq!(entries, expected);
    }
}
