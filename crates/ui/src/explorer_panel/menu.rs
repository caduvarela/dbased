//! The right-click menus of the tree.

use dbased_commands::{ConnectionId, FolderId};
use gpui::{ClipboardItem, FocusHandle, WeakEntity};
use gpui_component::menu::{PopupMenu, PopupMenuItem};

use crate::{
    menus::{self, EntryState},
    registry::ActionId,
    state::{Direction, ExplorerItem, NodeKey, SourceObject, UiState},
};

use super::{ExplorerEvent, ExplorerPanel};

/// The right-click menu of one row.
pub(super) struct RowMenu {
    pub connection: ConnectionId,
    pub connected: bool,
    pub disconnected: bool,
    pub focus: FocusHandle,
    pub panel: WeakEntity<ExplorerPanel>,
}

impl RowMenu {
    pub fn build(&self, menu: PopupMenu, key: &NodeKey, state: &UiState) -> PopupMenu {
        let menu = match key {
            NodeKey::Connection(_) => {
                let menu = self.connection_entries(menu);
                self.ordering_entries(menu, state)
            }
            NodeKey::Table { .. } => {
                let menu = self.entry(menu, ActionId::OpenTable, self.connected);
                self.entry(menu, ActionId::ShowStructure, self.connected)
                    .separator()
            }
            _ => menu,
        };
        self.entry(menu, ActionId::RefreshMetadata, self.connected)
    }

    /// The menu of a row that opens a DDL tab: nothing here changes the object.
    pub fn build_for_source(&self, menu: PopupMenu, source: &SourceObject) -> PopupMenu {
        let mut show = EntryState::new(ActionId::ShowStructure, self.connected);
        show.title = Some(crate::i18n::text("explorer.show_ddl").into());
        let menu = menus::entry(menu, show, &self.focus);
        let name = source.name().to_string();
        let copy =
            PopupMenuItem::new(crate::i18n::text("sort.copy_name")).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(name.clone()))
            });
        let menu = menu.item(copy).separator();
        self.entry(menu, ActionId::RefreshMetadata, self.connected)
    }

    /// Where the connection goes in the explorer.
    fn ordering_entries(&self, menu: PopupMenu, state: &UiState) -> PopupMenu {
        let item = ExplorerItem::Connection(self.connection);
        let up = state.can_move_item(item, Direction::Up);
        let down = state.can_move_item(item, Direction::Down);
        let menu = self.entry(menu, ActionId::MoveToFolder, true);
        let menu = self.entry(menu, ActionId::MoveRowUp, up);
        self.entry(menu, ActionId::MoveRowDown, down).separator()
    }

    fn connection_entries(&self, menu: PopupMenu) -> PopupMenu {
        let panel = self.panel.clone();
        let connection = self.connection;
        let new_tab = PopupMenuItem::new(crate::i18n::text("explorer.new_query_tab")).on_click(
            move |_, _, cx| {
                panel
                    .update(cx, |_, cx| cx.emit(ExplorerEvent::NewTab(connection)))
                    .ok();
            },
        );
        let toggle = if self.disconnected {
            ActionId::Connect
        } else {
            ActionId::Disconnect
        };
        let menu = menu.item(new_tab).separator();
        let menu = self.entry(menu, toggle, true);
        let menu = self.entry(menu, ActionId::EditConnection, true);
        self.entry(menu, ActionId::DeleteConnection, true)
            .separator()
    }

    fn entry(&self, menu: PopupMenu, id: ActionId, enabled: bool) -> PopupMenu {
        menus::entry(menu, EntryState::new(id, enabled), &self.focus)
    }
}

/// The right-click menu of a folder.
pub(super) fn folder_menu(
    menu: PopupMenu,
    folder: FolderId,
    state: &UiState,
    focus: &FocusHandle,
) -> PopupMenu {
    let item = ExplorerItem::Folder(folder);
    let keeps = state.connections.ids_in(Some(folder)).next().is_some();
    let mut delete = EntryState::new(ActionId::DeleteFolder, true);
    delete.title = keeps.then(|| crate::i18n::text("explorer.delete_folder_keeps").into());
    let entry = |menu, id, enabled| menus::entry(menu, EntryState::new(id, enabled), focus);
    let menu = entry(menu, ActionId::NewConnectionInFolder, true);
    let menu = entry(menu.separator(), ActionId::RenameFolder, true);
    let menu = menus::entry(menu, delete, focus);
    let up = state.can_move_item(item, Direction::Up);
    let menu = entry(menu.separator(), ActionId::MoveRowUp, up);
    let down = state.can_move_item(item, Direction::Down);
    let menu = entry(menu, ActionId::MoveRowDown, down);
    entry(menu.separator(), ActionId::NewFolder, true)
}
