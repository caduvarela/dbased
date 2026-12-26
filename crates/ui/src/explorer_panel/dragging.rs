//! Dragging connections and folders to their place (docs/PROJECT.md 17.2). Nothing moves on
//! screen before the Core answers.

use dbased_commands::{ConnectionId, FolderId};
use gpui::{
    AnyElement, AppContext as _, Context, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, WeakEntity, Window, div,
};
use gpui_component::ActiveTheme as _;

use super::ExplorerPanel;

#[derive(Debug, Clone)]
pub(super) struct DraggedConnection {
    id: ConnectionId,
    name: SharedString,
}

#[derive(Debug, Clone)]
pub(super) struct DraggedFolder {
    id: FolderId,
    name: SharedString,
}

/// What a drop on a row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RowDrop {
    /// A connection goes into the folder; a folder goes before or after it.
    Folder(FolderId),
    /// A connection goes before or after this one.
    Connection(ConnectionId),
    /// The row of an empty folder: into it.
    IntoFolder(FolderId),
    /// A row inside a connection: nothing, rather than what empty space does.
    Nothing,
}

/// The label that follows the pointer.
struct DragPreview(SharedString);

impl Render for DragPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_0p5()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_sm()
            .text_color(cx.theme().popover_foreground)
            .child(self.0.clone())
    }
}

#[derive(Debug, Clone, Copy)]
enum Half {
    Upper,
    Lower,
}

/// Makes `row` draggable where it can be, and a target for what may be dropped on it.
pub(super) fn draggable(
    row: Div,
    index: usize,
    role: RowDrop,
    name: SharedString,
    panel: WeakEntity<ExplorerPanel>,
) -> AnyElement {
    // @NOTE: no width of its own, so that a long row is cut to the panel instead of
    // widening the tree's row.
    let row = row.relative().w_0().min_w_full().overflow_hidden();
    match role {
        RowDrop::Connection(id) => {
            let dragged = DraggedConnection { id, name };
            let row = row
                .child(connection_half(index, Half::Upper, id, panel.clone()))
                .child(connection_half(index, Half::Lower, id, panel));
            row.id(("explorer-drag", index))
                .on_drag(dragged, |dragged, _, _, cx| {
                    cx.new(|_| DragPreview(dragged.name.clone()))
                })
                .into_any_element()
        }
        RowDrop::Folder(id) => {
            let dragged = DraggedFolder { id, name };
            folder_target(row, index, id, panel)
                .on_drag(dragged, |dragged, _, _, cx| {
                    cx.new(|_| DragPreview(dragged.name.clone()))
                })
                .into_any_element()
        }
        RowDrop::IntoFolder(folder) => row
            .drag_over::<DraggedConnection>(|style, _, _, cx| style.bg(cx.theme().drop_target))
            .on_drop(move |dragged: &DraggedConnection, _, cx| {
                panel
                    .update(cx, |panel, cx| {
                        panel.move_connection(dragged.id, Some(folder), None, cx);
                    })
                    .ok();
            })
            .into_any_element(),
        RowDrop::Nothing => row
            .on_drop(|_: &DraggedConnection, _, _| {})
            .on_drop(|_: &DraggedFolder, _, _| {})
            .into_any_element(),
    }
}

/// Half of a connection's row: the line shows on the side the connection would go.
fn connection_half(
    index: usize,
    half: Half,
    target: ConnectionId,
    panel: WeakEntity<ExplorerPanel>,
) -> impl IntoElement {
    let side = div().absolute().left_0().right_0().h(gpui::relative(0.5));
    let side = match half {
        Half::Upper => side
            .top_0()
            .debug_selector(move || format!("drop-above-{index}"))
            .drag_over::<DraggedConnection>(|style, _, _, cx| {
                style.border_t_2().border_color(cx.theme().drag_border)
            }),
        Half::Lower => side
            .bottom_0()
            .debug_selector(move || format!("drop-below-{index}"))
            .drag_over::<DraggedConnection>(|style, _, _, cx| {
                style.border_b_2().border_color(cx.theme().drag_border)
            }),
    };
    side.on_drop(move |dragged: &DraggedConnection, _, cx| {
        let after = matches!(half, Half::Lower);
        panel
            .update(cx, |panel, cx| {
                panel.drop_beside(dragged.id, target, after, cx);
            })
            .ok();
    })
    // @NOTE: a folder is never put among a folder's connections.
    .on_drop(|_: &DraggedFolder, _, _| {})
}

fn folder_target(
    row: Div,
    index: usize,
    folder: FolderId,
    panel: WeakEntity<ExplorerPanel>,
) -> Stateful<Div> {
    let half = |half: Half| {
        let panel = panel.clone();
        let side = div().absolute().left_0().right_0().h(gpui::relative(0.5));
        let side = match half {
            Half::Upper => side
                .top_0()
                .debug_selector(move || format!("drop-above-{index}"))
                .drag_over::<DraggedFolder>(|style, _, _, cx| {
                    style.border_t_2().border_color(cx.theme().drag_border)
                }),
            Half::Lower => side
                .bottom_0()
                .debug_selector(move || format!("drop-below-{index}"))
                .drag_over::<DraggedFolder>(|style, _, _, cx| {
                    style.border_b_2().border_color(cx.theme().drag_border)
                }),
        };
        side.on_drop(move |dragged: &DraggedFolder, _, cx| {
            let after = matches!(half, Half::Lower);
            panel
                .update(cx, |panel, cx| {
                    panel.drop_folder(dragged.id, folder, after, cx);
                })
                .ok();
        })
    };
    let upper = half(Half::Upper);
    let lower = half(Half::Lower);
    row.child(upper)
        .child(lower)
        .id(("explorer-drag", index))
        .drag_over::<DraggedConnection>(|style, _, _, cx| style.bg(cx.theme().drop_target))
        .on_drop(move |dragged: &DraggedConnection, _, cx| {
            panel
                .update(cx, |panel, cx| {
                    panel.move_connection(dragged.id, Some(folder), None, cx);
                })
                .ok();
        })
}

impl ExplorerPanel {
    /// Before or after `target`, in its folder.
    fn drop_beside(
        &mut self,
        id: ConnectionId,
        target: ConnectionId,
        after: bool,
        cx: &mut Context<Self>,
    ) {
        if id == target {
            return;
        }
        let connections = &self.state.read(cx).connections;
        let folder = connections.folder_of(target);
        let before = if after {
            let siblings = connections.ids_in(folder);
            siblings
                .skip_while(|sibling| *sibling != target)
                .skip(1)
                .find(|sibling| *sibling != id)
        } else {
            Some(target)
        };
        self.move_connection(id, folder, before, cx);
    }

    fn drop_folder(&mut self, id: FolderId, target: FolderId, after: bool, cx: &mut Context<Self>) {
        if id == target {
            return;
        }
        let folders = self.state.read(cx).connections.folders();
        let before = if after {
            folders
                .iter()
                .map(|folder| folder.id)
                .skip_while(|folder| *folder != target)
                .skip(1)
                .find(|folder| *folder != id)
        } else {
            Some(target)
        };
        self.send(cx, |state| state.move_folder(id, before));
    }

    /// A drop on the space below the rows: out of any folder, last.
    pub(super) fn drop_on_empty_space(
        &mut self,
        dragged: &DraggedConnection,
        cx: &mut Context<Self>,
    ) {
        self.move_connection(dragged.id, None, None, cx);
    }
}
