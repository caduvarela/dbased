//! What the pointer and the keys do to a painted grid.

use gpui::{
    AppContext as _, ClickEvent, Context, DragMoveEvent, Empty, EntityId, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Render, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, px,
};
use gpui_base::actions::{
    Cancel, SelectDown, SelectFirst, SelectLast, SelectNextColumn, SelectPageDown, SelectPageUp,
    SelectPrevColumn, SelectUp,
};
use gpui_component::h_flex;

use super::{
    GridEvent,
    view::{GridView, Outline},
};
use crate::state::{GridHit, GridMove, GridSelection};

/// A column edge being dragged.
#[derive(Debug, Clone, Copy)]
pub(super) struct ResizeColumn {
    view: EntityId,
    column: usize,
}

impl Render for ResizeColumn {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

#[derive(Debug, Default)]
pub(super) struct Resize {
    /// The pointer and the column width at the press on an edge.
    origin: Option<(Pixels, f32)>,
    // @NOTE: a drag right after a double-click fit would pull the edge back to the pointer.
    fitted: Option<usize>,
}

impl GridView {
    fn hit(&self, position: Point<Pixels>, cx: &Context<Self>) -> GridHit {
        let viewport = self.scroll.bounds();
        if !viewport.contains(&position) {
            return GridHit::Outside;
        }
        let local = position - viewport.origin;
        let offset = self.scroll.offset();
        self.layout().hit(
            (f32::from(local.x), f32::from(local.y)),
            (f32::from(offset.x), f32::from(offset.y)),
            self.delegate.rows_count(cx),
        )
    }

    /// A press and a release in the same cell. A second one selects its row.
    fn click(&mut self, event: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let ClickEvent::Mouse(mouse) = event else {
            return;
        };
        let pressed = self.hit(mouse.down.position, cx);
        if pressed != self.hit(mouse.up.position, cx) {
            return;
        }
        let modifiers = event.modifiers();
        let plain = !(modifiers.secondary(cx) || modifiers.shift);
        match pressed {
            GridHit::Cell(row, column) => {
                let double = event.click_count() == 2;
                let again = self.selection.single_cell() == Some((row, column));
                if again && !double && plain {
                    self.select_row(row, cx);
                    return;
                }
                self.select_cell(row, column, cx);
                if double {
                    cx.emit(GridEvent::DoubleClickedCell(row, column));
                }
            }
            GridHit::Row(row) if plain => self.select_row(row, cx),
            GridHit::Row(_) | GridHit::Outside => {}
        }
    }

    fn right_click(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match self.hit(event.position, cx) {
            GridHit::Cell(row, column) => {
                cx.stop_propagation();
                self.outline = Some(Outline::Cell(row, column));
                cx.emit(GridEvent::RightClickedCell(row, column));
            }
            GridHit::Row(row) => self.outline = Some(Outline::Row(row)),
            GridHit::Outside => return,
        }
        cx.notify();
    }

    /// Redraws only when the pointer reaches another row.
    fn hover(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let row = match self.hit(event.position, cx) {
            GridHit::Cell(row, _) | GridHit::Row(row) => Some(row),
            GridHit::Outside => None,
        };
        self.set_hovered_row(row, cx);
    }

    fn set_hovered_row(&mut self, row: Option<usize>, cx: &mut Context<Self>) {
        if self.hovered_row != row {
            self.hovered_row = row;
            cx.notify();
        }
    }

    pub(super) fn listen_to_mouse<E>(&self, body: E, cx: &mut Context<Self>) -> E
    where
        E: gpui::StatefulInteractiveElement,
    {
        body.on_click(cx.listener(Self::click))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right_click))
            .on_mouse_move(cx.listener(Self::hover))
            .on_hover(cx.listener(|view, hovered: &bool, _, cx| {
                if !hovered {
                    view.set_hovered_row(None, cx);
                }
            }))
    }

    pub(super) fn listen_to_keys(
        &self,
        table: Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        table
            .on_action(cx.listener(|view, _: &Cancel, _, cx| {
                if view.selection == GridSelection::None {
                    cx.propagate();
                    return;
                }
                view.clear_selection(cx);
            }))
            .on_action(cx.listener(|view, _: &SelectUp, _, cx| {
                view.move_selection(GridMove::Up, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectDown, _, cx| {
                view.move_selection(GridMove::Down, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectPrevColumn, _, cx| {
                view.move_selection(GridMove::Left, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectNextColumn, _, cx| {
                view.move_selection(GridMove::Right, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectFirst, _, cx| {
                view.move_selection(GridMove::Home, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectLast, _, cx| {
                view.move_selection(GridMove::End, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectPageUp, _, cx| {
                view.move_selection(GridMove::PageUp(view.page_rows()), cx);
            }))
            .on_action(cx.listener(|view, _: &SelectPageDown, _, cx| {
                view.move_selection(GridMove::PageDown(view.page_rows()), cx);
            }))
            .on_drag_move(cx.listener(Self::drag_edge))
    }

    /// The grab area on one side of the right edge of `column`.
    pub(super) fn resize_band(
        &self,
        column: usize,
        side: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let drag = ResizeColumn {
            view: cx.entity_id(),
            column,
        };
        h_flex()
            .id((side, column))
            .occlude()
            .cursor_col_resize()
            .on_drag(drag, |drag, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| *drag)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                    let width = view.widths.get(column).copied();
                    view.resize.origin = width.map(|width| (event.position.x, width));
                    view.resize.fitted = None;
                    if event.click_count == 2 {
                        view.fit_column(column, window, cx);
                        view.resize.fitted = Some(column);
                    }
                }),
            )
    }

    fn drag_edge(
        &mut self,
        event: &DragMoveEvent<ResizeColumn>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let drag = *event.drag(cx);
        if drag.view != cx.entity_id() || self.resize.fitted == Some(drag.column) {
            return;
        }
        let Some((start, width)) = self.resize.origin else {
            return;
        };
        let pointer = event.event.position.x;
        self.set_width(drag.column, width + f32::from(pointer - start), cx);
        self.scroll_at_edge(drag.column, pointer);
    }

    /// Follows an edge dragged past the left side of the grid.
    fn scroll_at_edge(&self, column: usize, pointer: Pixels) {
        let viewport = self.scroll.bounds();
        if pointer >= viewport.left() {
            return;
        }
        let layout = self.layout();
        let mut offset = self.scroll.offset();
        let edge = viewport.left()
            + offset.x
            + px(layout.column_left(column) + layout.column_width(column));
        if edge < viewport.left() + px(20.) {
            offset.x += px(1.);
            self.scroll.set_offset(offset);
        }
    }
}
