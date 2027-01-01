//! The application menus, in the title bar or in a row of their own (docs/PROJECT.md 6.4). The upstream
//! `AppMenuBar` cannot be opened from the keyboard, so this one draws the same popup menus
//! and adds F10.

use gpui::{
    AnyElement, App, Context, Focusable as _, InteractiveElement, IntoElement, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use gpui_component::{
    ActiveTheme as _, Selectable as _, Sizable as _, TITLE_BAR_HEIGHT, button::ButtonVariants as _,
    h_flex,
};

use dbased_commands::TransactionMode;

use super::{Workspace, edit_menu::EditTargets};
use crate::{
    actions::{DismissNotice, MENU_BAR_CONTEXT, NextMenu, OpenMenuBar, PreviousMenu},
    menus::{self, Entry, EntryState, MENUS},
    popup::Popup,
    registry::ActionId,
    search_box,
    theme::ThemeChoice,
    transaction_texts::mode_summary,
};

/// One entry of a menu, as it stood when the menu opened.
enum Shown {
    Entry(EntryState),
    Separator,
    Submenu(EntryState, Vec<EntryState>),
}

/// The menu that is down.
pub(super) struct OpenMenu {
    index: usize,
    popup: Popup,
    edit: EditTargets,
}

impl Workspace {
    pub(super) fn register_menu_actions<E: InteractiveElement>(
        element: E,
        cx: &mut Context<Self>,
    ) -> E {
        let element = element.on_action(cx.listener(|workspace, _: &DismissNotice, _, cx| {
            workspace.state.update(cx, |state, cx| {
                if state.notice.is_none() {
                    cx.propagate();
                    return;
                }
                state.dismiss_notice();
                cx.notify();
            });
        }));
        element.on_action(cx.listener(|workspace, _: &OpenMenuBar, window, cx| {
            if workspace.menu.is_some() {
                workspace.close_menu(window, cx);
            } else {
                workspace.open_menu(0, window, cx);
            }
        }))
    }

    pub fn open_menu(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = MENUS.get(index) else {
            return;
        };
        let (previous_focus, edit) = match self.menu.take() {
            Some(open) => (open.popup.previous_focus, open.edit),
            None => {
                let edit = self.edit_targets(window, cx);
                let focused = window.focused(cx);
                (focused.unwrap_or_else(|| self.focus_handle.clone()), edit)
            }
        };
        let entries: Vec<Shown> = spec
            .entries
            .iter()
            .map(|entry| match entry {
                Entry::Action(id) => Shown::Entry(self.entry_state(*id, edit, cx)),
                Entry::Separator => Shown::Separator,
                Entry::Submenu(opener, _) => Shown::Submenu(
                    self.entry_state(*opener, edit, cx),
                    self.copy_as_states(previous_focus.clone(), cx),
                ),
            })
            .collect();
        let target = self.focus_handle(cx);
        let edit_target = previous_focus.clone();
        let popup = Popup::open_with(
            previous_focus,
            move |menu, window, cx| {
                // @NOTE: text and cell actions go back to where the keyboard was.
                let target_of = |id| match edit.allows(id) {
                    Some(_) => &edit_target,
                    None => &target,
                };
                entries.into_iter().fold(menu, |menu, shown| match shown {
                    Shown::Entry(state) => {
                        let target = target_of(state.id);
                        menus::entry(menu, state, target)
                    }
                    Shown::Separator => menu.separator(),
                    Shown::Submenu(opener, states) => {
                        let target = target_of(opener.id);
                        menus::submenu(menu, opener, states, target, window, cx)
                    }
                })
            },
            |workspace: &mut Self, cx| {
                workspace.menu = None;
                cx.notify();
            },
            window,
            cx,
        );
        self.menu = Some(OpenMenu { index, popup, edit });
        cx.notify();
    }

    pub(super) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.menu.take() {
            open.popup.previous_focus.focus(window, cx);
            cx.notify();
        }
    }

    /// Opens the menu `steps` to the right of the one that is down, wrapping around.
    fn move_menu(&mut self, steps: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = &self.menu {
            let index = (open.index + steps) % MENUS.len();
            self.open_menu(index, window, cx);
        }
    }

    pub(crate) fn entry_state(&self, id: ActionId, edit: EditTargets, cx: &App) -> EntryState {
        let checked = match id {
            ActionId::LightTheme => self.settings.theme == ThemeChoice::Light,
            ActionId::DarkTheme => self.settings.theme == ThemeChoice::Dark,
            ActionId::SystemTheme => self.settings.theme == ThemeChoice::System,
            ActionId::ToggleExplorer => self.explorer_shown,
            ActionId::ShowValue => self.state.read(cx).viewer.open,
            ActionId::ViewData
            | ActionId::ViewColumns
            | ActionId::ViewIndexes
            | ActionId::ViewKeys
            | ActionId::ViewTriggers
            | ActionId::ViewDdl => self.shown_view_is(id, cx),
            ActionId::TransactionOff | ActionId::TransactionSmart | ActionId::TransactionManual => {
                self.tab_mode_is(id, cx)
            }
            ActionId::AskParameters => {
                let state = self.state.read(cx);
                state
                    .tabs
                    .active_id()
                    .is_some_and(|tab| state.asks_parameters(tab))
            }
            _ => false,
        };
        EntryState {
            id,
            enabled: edit.allows(id).unwrap_or_else(|| self.is_available(id, cx)),
            checked,
            title: self.connection_entry_title(id, cx),
            description: transaction_description(id),
        }
    }

    /// The connection entries name the connection they will act on.
    fn connection_entry_title(&self, id: ActionId, cx: &App) -> Option<SharedString> {
        if matches!(id, ActionId::DeleteRow | ActionId::RevertRow) {
            return self.browse_on_data(cx)?.read(cx).rows_title(id, cx);
        }
        let key = match id {
            ActionId::DeleteFolder => {
                let folder = self.selected_folder(cx)?;
                let connections = &self.state.read(cx).connections;
                connections.ids_in(Some(folder)).next()?;
                return Some(crate::i18n::text("explorer.delete_folder_keeps").into());
            }
            ActionId::Connect => "action.connect_named",
            ActionId::Disconnect => "action.disconnect_named",
            ActionId::EditConnection => "action.edit_connection_named",
            ActionId::DeleteConnection => "action.delete_connection_named",
            _ => return None,
        };
        let target = self.connection_target(cx)?;
        let name = &self.state.read(cx).connections.get(target)?.settings.name;
        Some(tr!(key, name = name).into())
    }

    /// The row under the system's title bar. Nothing on macOS, where the same menus are in
    /// the system's menu bar.
    pub(super) fn render_menu_bar(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if cfg!(target_os = "macos") {
            return None;
        }
        let row = h_flex()
            .id("menu-bar")
            .h(TITLE_BAR_HEIGHT)
            .px_2()
            .flex_shrink_0()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().title_bar)
            .child(self.render_menu_words(cx))
            .child(div().flex_1())
            .child(search_box::entry_button(cx));
        Some(row.into_any_element())
    }

    /// The menus' names, with the one that is down under its name.
    pub(super) fn render_menu_words(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.menu.as_ref().map(|open| open.index);
        let buttons: Vec<_> = MENUS
            .iter()
            .enumerate()
            .map(|(index, spec)| {
                let popup = self
                    .menu
                    .as_ref()
                    .filter(|open| open.index == index)
                    .map(|open| open.popup.element(cx));
                let button = crate::focus::button(spec.selector, cx)
                    .label(SharedString::from(spec.title()))
                    .small()
                    .compact()
                    .ghost()
                    .selected(open == Some(index))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |workspace, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            if workspace
                                .menu
                                .as_ref()
                                .is_some_and(|open| open.index == index)
                            {
                                workspace.close_menu(window, cx);
                            } else {
                                workspace.open_menu(index, window, cx);
                            }
                        }),
                    );
                div()
                    .id(spec.selector)
                    .debug_selector(move || spec.selector.to_string())
                    .on_hover(cx.listener(move |workspace, hovered, window, cx| {
                        let other = workspace
                            .menu
                            .as_ref()
                            .is_some_and(|open| open.index != index);
                        if *hovered && other {
                            workspace.open_menu(index, window, cx);
                        }
                    }))
                    .child(button)
                    .child(div().h_0().children(popup))
            })
            .collect();
        h_flex()
            .id("menu-words")
            .key_context(MENU_BAR_CONTEXT)
            .on_action(cx.listener(|workspace, _: &PreviousMenu, window, cx| {
                workspace.move_menu(MENUS.len() - 1, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &NextMenu, window, cx| {
                workspace.move_menu(1, window, cx);
            }))
            .gap_1()
            .items_center()
            .children(buttons)
            .into_any_element()
    }
}

#[cfg(test)]
impl Workspace {
    /// The title of the menu that is down.
    pub fn open_menu_title(&self) -> Option<&'static str> {
        self.menu.as_ref().map(|open| MENUS[open.index].title())
    }
}

fn transaction_description(id: ActionId) -> Option<&'static str> {
    let mode = match id {
        ActionId::TransactionOff => TransactionMode::Off,
        ActionId::TransactionSmart => TransactionMode::Smart,
        ActionId::TransactionManual => TransactionMode::Manual,
        _ => return None,
    };
    Some(mode_summary(mode))
}

fn native_menu(spec: &menus::MenuSpec) -> gpui::Menu {
    let items = spec.entries.iter().filter_map(|entry| match entry {
        Entry::Action(id) => crate::registry::find(*id).map(|spec| gpui::MenuItem::Action {
            name: spec.title().into(),
            action: spec.action(),
            os_action: None,
            checked: false,
            disabled: false,
        }),
        Entry::Separator => Some(gpui::MenuItem::Separator),
        Entry::Submenu(_, submenu) => Some(gpui::MenuItem::submenu(native_menu(submenu))),
    });
    gpui::Menu::new(spec.title()).items(items)
}

/// Puts the same menus in the macOS menu bar, which draws its own shortcuts and states.
pub fn install_native_menus(cx: &mut App) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let menus = MENUS.iter().map(native_menu);
    cx.set_menus(menus.collect::<Vec<_>>());
}
