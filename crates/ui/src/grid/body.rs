//! The body of a painted grid: one element as large as all the rows, which lays out and
//! paints only what is in view.

use std::ops::Range;

use gpui::{
    AnyElement, App, AvailableSpace, Background, BorderStyle, Bounds, ContentMask, Element,
    ElementId, Entity, GlobalElementId, Hsla, InspectorElementId, LayoutId, MouseButton,
    MouseMoveEvent, MouseUpEvent, Pixels, Style, Window, accesskit, fill, px, quad, size,
};

use super::{
    gutter,
    painter::{Geometry, Line, Painter},
    view::GridView,
};

pub(super) struct GridBody {
    view: Entity<GridView>,
    width: Pixels,
    height: Pixels,
}

impl GridBody {
    pub(super) fn new(view: Entity<GridView>, width: Pixels, height: Pixels) -> Self {
        Self {
            view,
            width,
            height,
        }
    }
}

/// What one frame paints, in the order it is painted.
#[derive(Default)]
pub(super) struct Frame {
    pub(super) mask: Bounds<Pixels>,
    pub(super) backgrounds: Vec<(Bounds<Pixels>, Background)>,
    /// Marks of staged changes, under the text.
    pub(super) marks: Vec<(Bounds<Pixels>, Background)>,
    pub(super) lines: Vec<Line>,
    pub(super) editor: Option<AnyElement>,
    /// Bounds, fill and border of the selected and the right-clicked cell.
    pub(super) selected: Vec<(Bounds<Pixels>, Background, Hsla)>,
    pub(super) row_borders: Vec<(Bounds<Pixels>, Hsla)>,
    /// The row numbers, over whatever scrolled under them.
    pub(super) gutter: Vec<(Bounds<Pixels>, Background)>,
    pub(super) gutter_lines: Vec<Line>,
    pub(super) cells: Vec<AccessibleCell>,
    /// The nodes of those cells, once they are in the tree.
    pub(super) nodes: Vec<(accesskit::NodeId, usize, usize)>,
}

pub(super) struct AccessibleCell {
    pub(super) row: usize,
    pub(super) column: usize,
    pub(super) node: accesskit::Node,
}

/// The cells in view as assistive technology is told of them.
pub(super) fn accessible_cells(view: &GridView, cx: &App) -> Vec<AccessibleCell> {
    let delegate = &view.delegate;
    let rows = view.shown_rows.clone();
    rows.flat_map(|row| {
        let columns = view.shown_columns.clone();
        let shown = columns.filter(|column| !delegate.column(*column).hidden);
        shown.map(move |column| {
            let mut node = accesskit::Node::new(accesskit::Role::GridCell);
            node.set_label(delegate.cell_view(row, column, cx).text());
            // @NOTE: row 0 is the header row.
            node.set_row_index(row + 1);
            node.set_column_index(column);
            node.set_selected(view.selection.contains(row, column));
            AccessibleCell { row, column, node }
        })
    })
    .collect()
}

/// Tells assistive technology where each cell is, in device pixels.
fn place(cells: &mut [AccessibleCell], geometry: &Geometry, scale: f32) {
    let device = |length: Pixels| f64::from(f32::from(length) * scale);
    for cell in cells {
        let bounds = match cell.column {
            gutter::ROW_HEADER => gutter::row_header_bounds(geometry, cell.row),
            column => geometry.cell_bounds(cell.row, column, false),
        };
        cell.node.set_bounds(accesskit::Rect {
            x0: device(bounds.left()),
            y0: device(bounds.top()),
            x1: device(bounds.right()),
            y1: device(bounds.bottom()),
        });
    }
}

impl GridBody {
    fn geometry(&self, bounds: Bounds<Pixels>, cx: &App) -> Geometry {
        let view = self.view.read(cx);
        let viewport = view.scroll.bounds();
        let rows = view.delegate.rows_count(cx);
        let row_height = view.heights.row;
        let spare = viewport.size.height - row_height * rows as f32;
        let filler = if rows > 0 && spare > px(0.) {
            (spare / row_height).floor() as usize
        } else {
            0
        };
        Geometry {
            layout: view.layout(),
            viewport,
            origin: bounds.origin,
            rows,
            filler,
            row_height,
        }
    }

    /// The rows in view, the filler included, and the columns.
    fn in_view(geometry: &Geometry) -> (Range<usize>, Range<usize>) {
        let offset = geometry.origin - geometry.viewport.origin;
        let size = geometry.viewport.size;
        let rows = geometry.layout.visible_rows(
            f32::from(offset.y),
            f32::from(size.height),
            geometry.rows + geometry.filler,
        );
        let columns = geometry
            .layout
            .visible_columns(f32::from(offset.x), f32::from(size.width));
        (rows, columns)
    }
}

impl Element for GridBody {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

    fn id(&self) -> Option<ElementId> {
        Some("grid-body".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<accesskit::Role> {
        Some(accesskit::Role::RowGroup)
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        node.set_multiselectable();
    }

    fn a11y_synthetic_children(
        &mut self,
        frame: &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        for cell in frame.cells.drain(..) {
            let id = builder.synthetic_node_id((cell.row, cell.column));
            let mut node = cell.node;
            node.add_action(accesskit::Action::Click);
            if builder.push_child(id, node) {
                frame.nodes.push((id, cell.row, cell.column));
            }
        }
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = self.width.into();
        style.size.height = self.height.into();
        style.flex_shrink = 0.;
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let geometry = self.geometry(bounds, cx);
        let (rows, columns) = Self::in_view(&geometry);
        let shown = rows.start.min(geometry.rows)..rows.end.min(geometry.rows);
        self.view.update(cx, |view, cx| {
            view.shown_columns = columns.clone();
            view.rows_shown(shown, window, cx);
            // @NOTE: rows that arrived under a drag held past the edge resume its scroll.
            view.scroll_past_edges(window, cx);
        });

        let mut frame = Frame {
            mask: geometry.viewport,
            ..Frame::default()
        };
        if geometry.rows == 0 {
            return frame;
        }
        let view = self.view.read(cx);
        let painter = Painter::new(view, &geometry, window, cx);
        for row in rows.clone() {
            painter.row(row, columns.clone(), &mut frame, window, cx);
        }
        painter.column_lines(columns.clone(), &mut frame, cx);
        painter.selection(rows.clone(), columns.clone(), &mut frame, cx);
        if geometry.layout.gutter() > 0. {
            gutter::paint(view, &geometry, rows, &mut frame, window, cx);
        }
        if window.is_a11y_active() {
            frame.cells = accessible_cells(view, cx);
            frame.cells.extend(gutter::accessible_rows(view, cx));
            place(&mut frame.cells, &geometry, window.scale_factor());
        }
        let editor = painter.editor(columns, window.line_height(), cx);
        frame.editor = editor.map(|(mut element, cell)| {
            let available = size(
                AvailableSpace::Definite(cell.size.width),
                AvailableSpace::Definite(cell.size.height),
            );
            element.layout_as_root(available, window, cx);
            window.with_content_mask(Some(ContentMask { bounds: cell }), |window| {
                element.prepaint_at(cell.origin, window, cx);
            });
            element
        });
        frame
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        frame: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (id, row, column) in frame.nodes.drain(..) {
            select_on_request(&self.view, id, (row, column), window);
        }
        follow_drag(&self.view, window);
        window.with_content_mask(Some(ContentMask { bounds: frame.mask }), |window| {
            for (bounds, color) in frame.backgrounds.iter().chain(&frame.marks) {
                window.paint_quad(fill(*bounds, *color));
            }
            for line in &frame.lines {
                line.paint(window, cx);
            }
            if let Some(editor) = frame.editor.as_mut() {
                editor.paint(window, cx);
            }
            for (bounds, color, border) in &frame.selected {
                window.paint_quad(quad(
                    *bounds,
                    px(0.),
                    *color,
                    px(1.),
                    *border,
                    BorderStyle::default(),
                ));
            }
            for (bounds, color) in &frame.row_borders {
                window.paint_quad(fill(*bounds, *color));
            }
            for (bounds, color) in &frame.gutter {
                window.paint_quad(fill(*bounds, *color));
            }
            for line in &frame.gutter_lines {
                line.paint(window, cx);
            }
        });
    }
}

/// Follows the pointer of a drag wherever it goes in the window and beyond.
fn follow_drag(view: &Entity<GridView>, window: &mut Window) {
    let moved = view.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase.bubble() && moved.read(cx).dragging.is_some() {
            moved.update(cx, |view, cx| view.drag_to(event, window, cx));
        }
    });
    let released = view.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, _, _, cx| {
        if event.button == MouseButton::Left && released.read(cx).dragging.is_some() {
            released.update(cx, |view, _| view.end_drag());
        }
    });
}

/// Lets a screen reader click a painted cell or row number.
fn select_on_request(
    view: &Entity<GridView>,
    id: accesskit::NodeId,
    (row, column): (usize, usize),
    window: &mut Window,
) {
    let view = view.clone();
    window.on_a11y_action(id, accesskit::Action::Click, move |_, _, cx| {
        view.update(cx, |view, cx| match column {
            gutter::ROW_HEADER => view.change_to_row(row, cx),
            column => view.select_cell(row, column, cx),
        });
    });
}
