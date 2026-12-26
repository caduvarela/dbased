//! What the workspace does for the actions of explorer folders (docs/PROJECT.md 17.2).

use dbased_commands::{ConnectionId, FolderId};
use gpui::{App, Context, InteractiveElement, Window};

use super::Workspace;
use crate::{
    actions::{
        DeleteFolder, MoveRowDown, MoveRowUp, MoveToFolder, NewConnectionHere, NewFolder,
        RenameFolder,
    },
    folder_dialog,
    state::Direction,
};

impl Workspace {
    pub(super) fn register_folder_actions<E: InteractiveElement>(
        element: E,
        cx: &mut Context<Self>,
    ) -> E {
        element
            .on_action(cx.listener(|workspace, _: &NewFolder, window, cx| {
                workspace.name_folder(None, None, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &NewConnectionHere, window, cx| {
                if let Some(folder) = workspace.selected_folder(cx) {
                    workspace.new_connection_in(folder, window, cx);
                }
            }))
            .on_action(cx.listener(|workspace, _: &RenameFolder, window, cx| {
                match workspace.selected_folder(cx) {
                    Some(folder) => workspace.name_folder(Some(folder), None, window, cx),
                    None => cx.propagate(),
                }
            }))
            .on_action(cx.listener(|workspace, _: &DeleteFolder, _, cx| {
                match workspace.selected_folder(cx) {
                    Some(folder) => workspace.delete_folder(folder, cx),
                    None => cx.propagate(),
                }
            }))
            .on_action(cx.listener(|workspace, _: &MoveToFolder, window, cx| {
                if let Some(connection) = workspace.connection_target(cx) {
                    workspace.choose_folder(connection, window, cx);
                }
            }))
            .on_action(cx.listener(|workspace, _: &MoveRowUp, _, cx| {
                workspace.move_row(Direction::Up, cx);
            }))
            .on_action(cx.listener(|workspace, _: &MoveRowDown, _, cx| {
                workspace.move_row(Direction::Down, cx);
            }))
    }

    pub(super) fn selected_folder(&self, cx: &App) -> Option<FolderId> {
        self.explorer.read(cx).selected_folder(cx)
    }

    /// The name dialog: a new folder, one that `moving` goes into, or `folder` renamed.
    pub(super) fn name_folder(
        &mut self,
        folder: Option<FolderId>,
        moving: Option<ConnectionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (state, sink) = (self.state.clone(), self.sink.clone());
        let dialog = folder_dialog::open_name(state, sink, folder, moving, window, cx);
        self.folder_dialog = dialog.downgrade();
    }

    fn choose_folder(
        &mut self,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        folder_dialog::open_move(
            self.state.clone(),
            self.sink.clone(),
            connection,
            window,
            cx,
        );
    }

    fn delete_folder(&mut self, folder: FolderId, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.delete_folder(folder)
        });
        self.dispatch(commands, cx);
    }

    pub(super) fn can_move_row(&self, direction: Direction, cx: &App) -> bool {
        let item = self.explorer.read(cx).selected_item(cx);
        item.is_some_and(|item| self.state.read(cx).can_move_item(item, direction))
    }

    fn move_row(&mut self, direction: Direction, cx: &mut Context<Self>) {
        let Some(item) = self.explorer.read(cx).selected_item(cx) else {
            return;
        };
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.move_item(item, direction)
        });
        self.dispatch(commands, cx);
    }
}
