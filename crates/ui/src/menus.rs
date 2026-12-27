//! What the menu bar and the right-click menus hold (docs/PROJECT.md 6.4). Every entry is an
//! action of the registry, so its title and shortcut are the ones the palette shows.

use gpui::{
    FocusHandle, ParentElement as _, SharedString, Styled as _, div, prelude::FluentBuilder as _,
};
use gpui_component::{
    ActiveTheme as _, h_flex,
    kbd::Kbd,
    menu::{PopupMenu, PopupMenuItem},
};

use crate::registry::{self, ActionId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Action(ActionId),
    Separator,
}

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
use Entry::{Action, Separator};

pub const MENUS: &[MenuSpec] = &[
    MenuSpec {
        key: "menu.file",
        selector: "menu-file",
        entries: &[
            Action(Id::NewTab),
            Action(Id::CloseTab),
            Action(Id::ReopenTab),
            Separator,
            Action(Id::ExportResult),
            Action(Id::SaveValueAs),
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
            Action(Id::CopyDefinition),
            Action(Id::CopyDdl),
            Action(Id::OpenDdlInQuery),
            Separator,
            Action(Id::MoveLineUp),
            Action(Id::MoveLineDown),
            Action(Id::CopyLineUp),
            Action(Id::CopyLineDown),
            Separator,
            Action(Id::SuggestNames),
            Action(Id::FormatSql),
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
            Separator,
            Action(Id::ViewData),
            Action(Id::ViewColumns),
            Action(Id::ViewIndexes),
            Action(Id::ViewKeys),
            Action(Id::ViewTriggers),
            Action(Id::ViewDdl),
            Separator,
            Action(Id::FocusExplorer),
            Action(Id::FocusEditor),
            Action(Id::FocusResults),
            Action(Id::GoToValue),
            Separator,
            Action(Id::ZoomIn),
            Action(Id::ZoomOut),
            Action(Id::ResetZoom),
            Separator,
            Action(Id::NextTab),
            Action(Id::PreviousTab),
            Separator,
            Action(Id::AutosizeColumns),
            Separator,
            Action(Id::LightTheme),
            Action(Id::DarkTheme),
            Action(Id::SystemTheme),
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
            Action(Id::RunAll),
            Action(Id::Cancel),
            Separator,
            Action(Id::SelectPreviousStatement),
            Action(Id::SelectNextStatement),
        ],
    },
    MenuSpec {
        key: "menu.help",
        selector: "menu-help",
        entries: &[Action(Id::CommandPalette), Action(Id::About)],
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
}

impl EntryState {
    pub fn new(id: ActionId, enabled: bool) -> Self {
        Self {
            id,
            enabled,
            checked: false,
            title: None,
        }
    }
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
    let action = spec.action();
    let target = target.clone();
    let enabled = state.enabled;
    let item = PopupMenuItem::element(move |_, cx| {
        h_flex()
            .w_full()
            // @NOTE: the theme's disabled colour is too close to the enabled one to tell apart.
            .when(!enabled, |row| row.opacity(DISABLED_OPACITY))
            .gap_8()
            .justify_between()
            .child(title.clone())
            .children(shortcut.clone().map(|shortcut| {
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(shortcut)
            }))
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
    fn every_action_but_the_theme_toggle_is_in_exactly_one_menu() {
        let mut listed = HashSet::new();
        for menu in MENUS {
            for item in menu.entries {
                if let Action(id) = item {
                    let title = registry::find(*id).map(|spec| spec.title());
                    assert!(listed.insert(title), "{title:?} is in two menus");
                }
            }
        }
        // @NOTE: the three theme entries are enough; the toggle is its shortcut, shown by the
        // status bar's theme button and the palette.
        for spec in ACTIONS.iter().filter(|spec| spec.id != Id::ToggleTheme) {
            assert!(
                listed.contains(&Some(spec.title())),
                "{} is in no menu",
                spec.title()
            );
        }
    }
}
