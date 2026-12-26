//! Up on the first line goes to its start and Down on the last one to its end, with or
//! without Shift (docs/PROJECT.md 9.4). Lines are the ones on screen: a soft-wrapped row
//! counts as one.

use std::ops::Range;

use gpui::{
    Action, Context, Div, Focusable as _, InteractiveElement as _, MouseButton, MouseDownEvent,
    Window,
};
use gpui_base::{
    actions::{SelectDown, SelectUp},
    input::{AddCursorAbove, AddCursorBelow},
};
use gpui_component::input::{
    EditorState, Escape, MoveDown, MoveToEnd, MoveToStart, MoveUp, SelectToEnd, SelectToStart,
};

use super::EditorPanel;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    First,
    Last,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Extend {
    Yes,
    No,
}

impl EditorPanel {
    /// Takes the vertical actions of `element`'s editor before the input sees them.
    pub(super) fn capture_line_edges(element: Div, cx: &mut Context<Self>) -> Div {
        element
            .capture_action(cx.listener(|panel, _: &MoveUp, window, cx| {
                panel.vertical(Edge::First, Extend::No, window, cx);
            }))
            .capture_action(cx.listener(|panel, _: &MoveDown, window, cx| {
                panel.vertical(Edge::Last, Extend::No, window, cx);
            }))
            .capture_action(cx.listener(|panel, _: &SelectUp, window, cx| {
                panel.vertical(Edge::First, Extend::Yes, window, cx);
            }))
            .capture_action(cx.listener(|panel, _: &SelectDown, window, cx| {
                panel.vertical(Edge::Last, Extend::Yes, window, cx);
            }))
            // @NOTE: the input does not say how many cursors it has, and jumping to an edge
            // would drop all but one, so the ways of adding cursors are watched.
            .capture_action(cx.listener(|panel, _: &AddCursorAbove, _, _| {
                panel.may_have_cursors = true;
            }))
            .capture_action(cx.listener(|panel, _: &AddCursorBelow, _, _| {
                panel.may_have_cursors = true;
            }))
            .capture_action(cx.listener(|panel, _: &Escape, _, _| {
                panel.may_have_cursors = false;
            }))
            .capture_any_mouse_down(cx.listener(|panel, event: &MouseDownEvent, _, _| {
                if event.button != MouseButton::Right {
                    panel.may_have_cursors = event.modifiers.alt;
                }
            }))
    }

    fn vertical(
        &mut self,
        edge: Edge,
        extend: Extend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.may_have_cursors {
            return;
        }
        let editor = self.editor.read(cx);
        // @NOTE: the editor's search field sends the same actions from inside the element.
        if !editor.focus_handle(cx).is_focused(window) {
            return;
        }
        // @NOTE: an open menu moves its own selection with these keys.
        if editor.completion_menu_state().open || editor.code_action_menu_state().open {
            return;
        }
        if !is_on_edge_row(editor, moved_end(editor, edge, extend), edge) {
            return;
        }
        // @NOTE: the input's own document motions also set the column that the next
        // vertical move aims for.
        let action: Box<dyn Action> = match (edge, extend) {
            (Edge::First, Extend::No) => Box::new(MoveToStart),
            (Edge::Last, Extend::No) => Box::new(MoveToEnd),
            (Edge::First, Extend::Yes) => Box::new(SelectToStart),
            (Edge::Last, Extend::Yes) => Box::new(SelectToEnd),
        };
        cx.stop_propagation();
        window.dispatch_action(action, cx);
    }
}

/// The offset the input would move from: the caret when extending, else the side of the
/// selection that is in the way of the motion.
fn moved_end(editor: &EditorState, edge: Edge, extend: Extend) -> usize {
    let selection: Range<usize> = editor.selected_range();
    match (extend, edge) {
        (Extend::Yes, _) => editor.cursor(),
        (Extend::No, Edge::First) => selection.start,
        (Extend::No, Edge::Last) => selection.end,
    }
}

/// Whether `offset` is drawn on the first or on the last visual row of the text.
fn is_on_edge_row(editor: &EditorState, offset: usize, edge: Edge) -> bool {
    let text = editor.text().to_string();
    let same_line = match edge {
        Edge::First => !text
            .get(..offset)
            .is_some_and(|before| before.contains('\n')),
        Edge::Last => !text.get(offset..).is_some_and(|after| after.contains('\n')),
    };
    if !same_line {
        return false;
    }
    let edge_offset = match edge {
        Edge::First => 0,
        Edge::Last => text.len(),
    };
    let top = |offset: usize| {
        let bounds = editor.range_to_bounds(&(offset..offset))?;
        Some(bounds.top())
    };
    // @NOTE: a row that is scrolled out of view has no bounds; the whole line then counts.
    top(offset)
        .zip(top(edge_offset))
        .is_none_or(|(row, edge_row)| row == edge_row)
}
