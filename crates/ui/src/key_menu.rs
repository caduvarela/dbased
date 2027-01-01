//! The menus that lead along foreign keys (docs/PROJECT.md 33.1).

use gpui::{App, Context, FocusHandle, Pixels, Point, SharedString, WeakEntity, Window};
use gpui_base::actions::SelectDown;
use gpui_component::menu::{PopupMenu, PopupMenuItem};

use crate::{
    follow::Jump,
    menus::{self, EntryState},
    popup::Popup,
    registry::ActionId,
};

/// A panel whose rows can lead elsewhere.
pub trait Follows: Sized + 'static {
    fn jump_to(&mut self, jump: Jump, window: &mut Window, cx: &mut Context<Self>);
    fn close_key_menu(&mut self);
}

/// The entries of a cell menu that lead to other tables.
pub struct KeyEntries {
    /// A result has no tab of its own to go in.
    pub always_new_tab: bool,
    pub keys: Vec<(String, Jump)>,
    pub referenced_by: Vec<(String, Jump)>,
    /// The server may have hidden tables that refer here.
    pub only_visible: bool,
}

fn item<P: Follows>(label: SharedString, jump: Jump, panel: WeakEntity<P>) -> PopupMenuItem {
    PopupMenuItem::new(label).on_click(move |_, window, cx: &mut App| {
        let jump = jump.clone();
        panel
            .update(cx, |panel, cx| panel.jump_to(jump, window, cx))
            .ok();
    })
}

/// Adds "Go to", "Open in a new tab" and "Referenced by" to the menu of a cell.
pub fn add_key_entries<P: Follows>(
    mut menu: PopupMenu,
    entries: &KeyEntries,
    panel: WeakEntity<P>,
    target: &FocusHandle,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    if entries.keys.is_empty() && entries.referenced_by.is_empty() {
        return menu;
    }
    for (index, (table, jump)) in entries.keys.iter().enumerate() {
        let go = SharedString::from(tr!("keys.go_to", table = table));
        let open = SharedString::from(tr!("keys.open_new", table = table));
        let in_new_tab = Jump {
            new_tab: true,
            ..jump.clone()
        };
        // @NOTE: the first key is the one the shortcuts take, which its entries show.
        if index == 0 {
            let titled = |id, title| {
                let mut state = EntryState::new(id, true);
                state.title = Some(title);
                state
            };
            if !entries.always_new_tab {
                menu = menus::entry(menu, titled(ActionId::GoToKey, go), target);
            }
            menu = menus::entry(menu, titled(ActionId::OpenKeyInNewTab, open), target);
            continue;
        }
        if !entries.always_new_tab {
            menu = menu.item(item(go, jump.clone(), panel.clone()));
        }
        menu = menu.item(item(open, in_new_tab, panel.clone()));
    }
    if !entries.referenced_by.is_empty() {
        let references = entries.referenced_by.clone();
        let only_visible = entries.only_visible;
        let title = crate::i18n::text("keys.referenced_by");
        menu = menu.submenu(title, window, cx, move |submenu, _, _| {
            let submenu = references.iter().fold(submenu, |menu, (label, jump)| {
                menu.item(item(label.clone().into(), jump.clone(), panel.clone()))
            });
            if only_visible {
                return submenu
                    .separator()
                    .label(crate::i18n::text("keys.visible_only"));
            }
            submenu
        });
    }
    menu.separator()
}

/// The list a cell with several keys opens.
pub fn open_keys<P: Follows>(
    jumps: Vec<(String, Jump)>,
    focus: FocusHandle,
    corner: Option<Point<Pixels>>,
    window: &mut Window,
    cx: &mut Context<P>,
) -> Popup {
    let panel = cx.weak_entity();
    let popup = Popup::open(
        focus,
        move |menu| {
            jumps.into_iter().fold(menu, |menu, (label, jump)| {
                menu.item(item(label.into(), jump, panel.clone()))
            })
        },
        |panel: &mut P, cx| {
            panel.close_key_menu();
            cx.notify();
        },
        window,
        cx,
    );
    // @NOTE: highlights the first key, so that Enter takes it. A frame callback runs before
    // its frame is drawn, and the menu must have been drawn to hear the action.
    cx.on_next_frame(window, |_, window, _| {
        window.on_next_frame(|window, cx| window.dispatch_action(Box::new(SelectDown), cx));
        window.refresh();
    });
    match corner {
        Some(corner) => popup.at(corner),
        None => popup,
    }
}
