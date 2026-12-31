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
use gpui_component::{h_flex, input::SelectAll};

use super::{GridEvent, view::GridView};
use crate::{
    actions::{SelectColumns, SelectRows},
    grid_keys::{
        ExtendDown, ExtendEnd, ExtendHome, ExtendLeft, ExtendPageDown, ExtendPageUp, ExtendRight,
        ExtendToBottom, ExtendToTop, ExtendUp, JumpToBottom, JumpToTop,
    },
    state::{GridHit, GridMove, GridSelection},
};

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
    pub(super) fn hit(&self, position: Point<Pixels>, cx: &Context<Self>) -> GridHit {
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

    /// The press selected already; only a double click says more.
    fn click(&mut self, event: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let ClickEvent::Mouse(mouse) = event else {
            return;
        };
        if event.click_count() != 2 {
            return;
        }
        let pressed = self.hit(mouse.down.position, cx);
        if pressed != self.hit(mouse.up.position, cx) {
            return;
        }
        if let GridHit::Cell(row, column) = pressed {
            cx.emit(GridEvent::DoubleClickedCell(row, column));
        }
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
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press_body))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right_press_body))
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
                view.move_selection(GridMove::Up, false, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectDown, _, cx| {
                view.move_selection(GridMove::Down, false, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectPrevColumn, _, cx| {
                view.move_selection(GridMove::Left, false, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectNextColumn, _, cx| {
                view.move_selection(GridMove::Right, false, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectFirst, _, cx| {
                view.move_selection(GridMove::Home, false, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectLast, _, cx| {
                view.move_selection(GridMove::End, false, cx);
            }))
            .on_action(cx.listener(|view, _: &ExtendUp, _, cx| {
                view.move_selection(GridMove::Up, true, cx);
            }))
            .on_action(cx.listener(|view, _: &ExtendDown, _, cx| {
                view.move_selection(GridMove::Down, true, cx);
            }))
            .on_action(cx.listener(|view, _: &ExtendLeft, _, cx| {
                view.move_selection(GridMove::Left, true, cx);
            }))
            .on_action(cx.listener(|view, _: &ExtendRight, _, cx| {
                view.move_selection(GridMove::Right, true, cx);
            }))
            .on_action(cx.listener(|view, _: &ExtendHome, _, cx| {
                view.move_selection(GridMove::Home, true, cx);
            }))
            .on_action(cx.listener(|view, _: &ExtendEnd, _, cx| {
                view.move_selection(GridMove::End, true, cx);
            }))
            .on_action(cx.listener(|view, _: &JumpToTop, _, cx| {
                view.move_selection(GridMove::Top, false, cx);
            }))
            .on_action(cx.listener(|view, _: &JumpToBottom, _, cx| {
                view.move_selection(GridMove::Bottom, false, cx);
            }))
            .on_action(cx.listener(|view, _: &ExtendToTop, _, cx| {
                view.move_selection(GridMove::Top, true, cx);
            }))
            .on_action(cx.listener(|view, _: &ExtendToBottom, _, cx| {
                view.move_selection(GridMove::Bottom, true, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectPageUp, _, cx| {
                view.move_selection(GridMove::PageUp(view.page_rows()), false, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectPageDown, _, cx| {
                view.move_selection(GridMove::PageDown(view.page_rows()), false, cx);
            }))
            .on_action(cx.listener(|view, _: &ExtendPageUp, _, cx| {
                view.move_selection(GridMove::PageUp(view.page_rows()), true, cx);
            }))
            .on_action(cx.listener(|view, _: &ExtendPageDown, _, cx| {
                view.move_selection(GridMove::PageDown(view.page_rows()), true, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectAll, _, cx| {
                view.change_selection(GridSelection::all, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectRows, _, cx| {
                view.change_selection(GridSelection::whole_rows, cx);
            }))
            .on_action(cx.listener(|view, _: &SelectColumns, _, cx| {
                view.change_selection(GridSelection::whole_columns, cx);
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
        let first = viewport.left() + px(self.layout().gutter());
        if pointer >= first {
            return;
        }
        let layout = self.layout();
        let mut offset = self.scroll.offset();
        let edge = viewport.left()
            + offset.x
            + px(layout.column_left(column) + layout.column_width(column));
        if edge < first + px(20.) {
            offset.x += px(1.);
            self.scroll.set_offset(offset);
        }
    }
}
