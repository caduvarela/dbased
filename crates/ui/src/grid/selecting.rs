//! Selecting with the pointer on a painted grid (docs/PROJECT.md 22.2): a press selects at
//! once, a drag extends, and past an edge the grid scrolls on its own.

use std::time::Instant;

use gpui::{
    Context, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Window, point,
    px,
};

use super::{GridEvent, input::PressedLink, view::GridView};
use crate::state::{
    GridHit, GridSelection, GridTarget, SelectModifiers, SelectionDrag, edge_speed,
};

/// A button held since a press that selected.
pub(super) struct Dragging {
    drag: SelectionDrag,
    /// Where the pointer is in the window, the edges aside.
    pointer: Point<Pixels>,
    /// When the grid was scrolled last, while it scrolls on its own.
    scrolled_at: Option<Instant>,
}

impl GridView {
    /// Selects what was pressed, and remembers it in case a drag follows.
    pub(super) fn press(
        &mut self,
        target: GridTarget,
        modifiers: Modifiers,
        pointer: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.follow_new_rows(cx);
        let modifiers = SelectModifiers {
            extend: modifiers.shift,
            toggle: modifiers.secondary(cx),
        };
        let extent = self.delegate.extent(cx);
        let (selection, drag) = self.selection.press(target, modifiers, extent);
        self.dragging = drag.map(|drag| Dragging {
            drag,
            pointer,
            scrolled_at: None,
        });
        self.apply_selection(selection, cx);
    }

    /// A row number pressed by assistive technology.
    pub(super) fn change_to_row(&mut self, row: usize, cx: &mut Context<Self>) {
        self.press(
            GridTarget::Row(row),
            Modifiers::none(),
            Point::default(),
            cx,
        );
        self.dragging = None;
    }

    pub(super) fn press_body(
        &mut self,
        event: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.target_at(event.position, cx) else {
            return;
        };
        // @NOTE: a press in the open field moves its caret.
        if let GridTarget::Cell(row, column) = target
            && self.delegate.editor_at(row, column).is_some()
        {
            return;
        }
        let mut modifiers = event.modifiers;
        self.pressed_link = None;
        if let GridTarget::Cell(row, column) = target {
            let cell = (row, column);
            // @NOTE: the arrow never selects, so copying a cell is as it always was.
            if self.on_arrow(row, column, event.position, cx) {
                self.pressed_link = Some(PressedLink {
                    cell,
                    on_arrow: true,
                });
                return;
            }
            if modifiers.secondary(cx) && self.delegate.has_arrow(row, column, cx) {
                self.pressed_link = Some(PressedLink {
                    cell,
                    on_arrow: false,
                });
                modifiers = Modifiers::none();
            }
        }
        self.press(target, modifiers, event.position, cx);
    }

    /// A right press keeps a selection it lands in, and otherwise selects what is under it.
    pub(super) fn right_press(
        &mut self,
        target: GridTarget,
        pointer: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        self.follow_new_rows(cx);
        if !is_selected(&self.selection, target) {
            self.press(target, Modifiers::none(), pointer, cx);
            self.dragging = None;
        }
        // @NOTE: a header has a menu of its own.
        if matches!(target, GridTarget::Column(_)) {
            return;
        }
        if let Some((row, column)) = self.selection.active() {
            cx.emit(GridEvent::RightClickedCell(row, column));
        }
    }

    pub(super) fn right_press_body(
        &mut self,
        event: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(target) = self.target_at(event.position, cx) {
            self.right_press(target, event.position, cx);
        }
    }

    fn target_at(&self, position: Point<Pixels>, cx: &Context<Self>) -> Option<GridTarget> {
        match self.hit(position, cx) {
            GridHit::Cell(row, column) => Some(GridTarget::Cell(row, column)),
            GridHit::Row(row) => Some(GridTarget::Row(row)),
            GridHit::Outside => None,
        }
    }

    /// The pointer moved anywhere, the button of a drag possibly let go unseen.
    pub(super) fn drag_to(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.end_drag();
            return;
        }
        if let Some(pressed) = self.pressed_link.filter(|pressed| !pressed.on_arrow)
            && self.hit(event.position, cx) != GridHit::Cell(pressed.cell.0, pressed.cell.1)
        {
            self.pressed_link = None;
        }
        let Some(dragging) = &mut self.dragging else {
            return;
        };
        dragging.pointer = event.position;
        self.extend_to_pointer(cx);
        self.scroll_past_edges(window, cx);
    }

    pub(super) fn end_drag(&mut self) {
        self.dragging = None;
    }

    fn extend_to_pointer(&mut self, cx: &mut Context<Self>) {
        let Some(dragging) = &self.dragging else {
            return;
        };
        let viewport = self.scroll.bounds();
        let local = dragging.pointer - viewport.origin;
        let offset = self.scroll.offset();
        let cell = self.layout().nearest(
            (f32::from(local.x), f32::from(local.y)),
            (f32::from(offset.x), f32::from(offset.y)),
            (
                f32::from(viewport.size.width),
                f32::from(viewport.size.height),
            ),
            self.delegate.rows_count(cx),
        );
        if let Some(cell) = cell {
            let selection = dragging.drag.to(cell);
            self.apply_selection(selection, cx);
        }
    }

    /// Pixels a second on each axis the drag goes along, from how far past the edge it is.
    fn edge_velocity(&self) -> Point<f32> {
        let Some(dragging) = &self.dragging else {
            return Point::default();
        };
        let viewport = self.scroll.bounds();
        let first_column = viewport.left() + px(self.layout().gutter());
        let pointer = dragging.pointer;
        let past = |position: Pixels, start: Pixels, end: Pixels| {
            if position < start {
                -edge_speed(f32::from(start - position))
            } else if position > end {
                edge_speed(f32::from(position - end))
            } else {
                0.0
            }
        };
        let mut velocity = point(
            past(pointer.x, first_column, viewport.right()),
            past(pointer.y, viewport.top(), viewport.bottom()),
        );
        if !dragging.drag.kind.spans_columns() {
            velocity.x = 0.0;
        }
        if !dragging.drag.kind.spans_rows() {
            velocity.y = 0.0;
        }
        velocity
    }

    /// Where `velocity` leads after `seconds`, within what there is to scroll.
    fn scrolled_by(&self, velocity: Point<f32>, seconds: f32) -> Point<Pixels> {
        let offset = self.scroll.offset();
        let hidden = self.scroll.max_offset();
        let along = |offset: Pixels, speed: f32, hidden: Pixels| {
            (offset - px(speed * seconds))
                .max(-hidden.max(px(0.)))
                .min(px(0.))
        };
        point(
            along(offset.x, velocity.x, hidden.x),
            along(offset.y, velocity.y, hidden.y),
        )
    }

    /// Starts the frames of edge scrolling, when there is somewhere to scroll to.
    pub(super) fn scroll_past_edges(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let velocity = self.edge_velocity();
        let can_move = self.scrolled_by(velocity, 1.0) != self.scroll.offset();
        let Some(dragging) = &mut self.dragging else {
            return;
        };
        if !can_move {
            dragging.scrolled_at = None;
            return;
        }
        if dragging.scrolled_at.is_some() {
            return;
        }
        dragging.scrolled_at = Some(cx.background_executor().now());
        cx.on_next_frame(window, Self::scroll_frame);
    }

    fn scroll_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let velocity = self.edge_velocity();
        let Some(dragging) = &mut self.dragging else {
            return;
        };
        let Some(last) = dragging.scrolled_at.take() else {
            return;
        };
        let elapsed = now.saturating_duration_since(last).as_secs_f32();
        let offset = self.scrolled_by(velocity, elapsed);
        self.scroll.set_offset(offset);
        self.extend_to_pointer(cx);
        cx.notify();
        let can_move = self.scrolled_by(velocity, 1.0) != offset;
        if let Some(dragging) = &mut self.dragging
            && can_move
        {
            dragging.scrolled_at = Some(now);
            cx.on_next_frame(window, Self::scroll_frame);
        }
    }
}

/// Whether what was right-pressed is already part of the selection.
fn is_selected(selection: &GridSelection, target: GridTarget) -> bool {
    match (target, selection) {
        (GridTarget::Cell(row, column), _) => selection.contains(row, column),
        (GridTarget::Row(row), GridSelection::Rows { .. }) => selection.contains(row, 0),
        (GridTarget::Column(column), GridSelection::Columns { .. }) => {
            selection.contains(0, column)
        }
        (GridTarget::Row(_) | GridTarget::Column(_), GridSelection::All { .. }) => true,
        (GridTarget::Corner, _) => matches!(selection, GridSelection::All { .. }),
        _ => false,
    }
}
