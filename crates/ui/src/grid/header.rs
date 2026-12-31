//! The header of a painted grid: elements, for the columns in view only, moved by the body's
//! horizontal offset.

use dbased_commands::SortDirection;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ClickEvent, Context, Element, ElementId, Entity,
    GlobalElementId, InspectorElementId, InteractiveElement as _, IntoElement, LayoutId, Modifiers,
    MouseButton, MouseDownEvent, ParentElement as _, Pixels, Point, Position, SharedString,
    StatefulInteractiveElement as _, Style, Styled as _, Window, accesskit, div,
    prelude::FluentBuilder as _, px, relative,
};
use gpui_component::{ActiveTheme as _, Icon, Sizable as _, Size, StyleSized as _, h_flex};
use gpui_kit_assets::IconName;

use super::{delegate::GridColumn, gutter, view::GridView};
use crate::{
    colors::Palette,
    icons::with_hint,
    state::{GridSelection, GridTarget, ValueKind},
};

/// Grab room on each side of a column edge.
const HANDLE_PADDING: Pixels = px(4.);
/// Columns built past the right side, so a fast scroll shows no gap.
const OVERDRAW: f32 = 200.0;

/// The header, built only once the body has limited the offset it follows. The wheel may
/// leave it past an end until then, and a header built earlier would stay there, apart from
/// its columns. It must come after the body among its siblings.
pub(super) struct HeaderLayer {
    view: Entity<GridView>,
}

impl HeaderLayer {
    pub(super) fn new(view: Entity<GridView>) -> Self {
        Self { view }
    }
}

impl Element for HeaderLayer {
    type RequestLayoutState = ();
    type PrepaintState = AnyElement;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        style.size.width = relative(1.).into();
        style.size.height = self.view.read(cx).heights.header.into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let mut header = self
            .view
            .update(cx, |view, cx| render(view, window, cx).into_any_element());
        let room = bounds.size.map(AvailableSpace::Definite);
        header.layout_as_root(room, window, cx);
        header.prepaint_at(bounds.origin, window, cx);
        header
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        header: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        header.paint(window, cx);
    }
}

fn render(
    view: &GridView,
    window: &mut Window,
    cx: &mut Context<GridView>,
) -> impl IntoElement + use<> {
    let layout = view.layout();
    let offset_x = f32::from(view.scroll.offset().x);
    // @NOTE: nothing is laid out before the first frame; the window is the widest it can be.
    let mut width = view.scroll.bounds().size.width;
    if width <= px(0.) {
        width = window.viewport_size().width;
    }
    let columns = layout.visible_columns(offset_x, f32::from(width) + OVERDRAW);
    let columns = columns.filter(|column| !view.delegate.column(*column).hidden);
    let cells = columns.map(|column| {
        let left = px(layout.column_left(column) + offset_x);
        let width = px(layout.column_width(column));
        div()
            .absolute()
            .top_0()
            .h_full()
            .left(left)
            .child(column_header(view, column, width, cx))
    });
    let cells: Vec<_> = cells.collect();
    div()
        .relative()
        .w_full()
        .h(view.heights.header)
        .flex_shrink_0()
        .overflow_hidden()
        .bg(cx.theme().tokens.table_head)
        .text_color(cx.theme().table_head_foreground)
        .border_b_1()
        .border_color(cx.theme().border)
        .children(cells)
        .when(layout.gutter() > 0., |this| {
            this.child(gutter::corner(view, cx))
        })
}

/// One column: its name, and the handles of the two edges that meet its sides.
fn column_header(
    view: &GridView,
    column: usize,
    width: Pixels,
    cx: &mut Context<GridView>,
) -> impl IntoElement {
    let shown = view.delegate.column(column);
    let name = shown.name.clone();
    let numeric = shown.numeric;
    let title = column_title(view, column, name.clone(), cx);
    let cell = div()
        .w(width)
        .h_full()
        .flex_shrink_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .table_cell_size(Size::default())
        .py_0()
        .when(numeric, |this| this.text_right())
        .id(("col-header", column))
        .role(gpui::Role::ColumnHeader)
        .aria_label(name)
        .aria_column_index(column)
        .when(is_selected(view, column), |this| {
            this.bg(cx.theme().tokens.table_active)
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                let target = GridTarget::Column(column);
                view.press(target, event.modifiers, event.position, cx);
            }),
        )
        .on_click(cx.listener(move |view, event: &ClickEvent, _, cx| {
            view.header_clicked(column, event, cx);
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                view.right_press(GridTarget::Column(column), event.position, cx);
                let position = event.position;
                // @NOTE: after the press, which gives the grid the keyboard.
                cx.defer_in(window, move |view, window, cx| {
                    view.open_header_menu(column, position, window, cx);
                });
            }),
        )
        .on_a11y_action(accesskit::Action::Click, select_on_request(column, cx))
        .child(
            h_flex()
                .size_full()
                .justify_between()
                .items_center()
                .child(title),
        );
    let before = (0..column).rev();
    let previous = before.filter(|before| !view.delegate.column(*before).hidden);
    let leading = previous.take(1).next().map(|previous| {
        view.resize_band(previous, "resizable-handle-leading", cx)
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .w(HANDLE_PADDING)
    });
    h_flex()
        .debug_selector(move || format!("column-header-{column}"))
        .h_full()
        .child(cell)
        .child(handle(view, column, cx))
        .children(leading)
}

/// Lets a screen reader click a column header, which sorts as a click does.
fn select_on_request(
    column: usize,
    cx: &Context<GridView>,
) -> impl FnMut(Option<&accesskit::ActionData>, &mut Window, &mut App) + 'static {
    let view = cx.entity();
    move |_, _, cx| {
        view.update(cx, |view, cx| {
            let target = GridTarget::Column(column);
            view.press(target, Modifiers::none(), Point::default(), cx);
            view.end_drag();
            view.sort_next(column, cx);
        });
    }
}

/// Whether whole columns are selected and this is one.
fn is_selected(view: &GridView, column: usize) -> bool {
    let whole = matches!(
        view.selection,
        GridSelection::Columns { .. } | GridSelection::All { .. }
    );
    whole && view.selection.contains(0, column)
}

fn column_title(
    view: &GridView,
    column: usize,
    name: SharedString,
    cx: &Context<GridView>,
) -> AnyElement {
    let shown = view.delegate.column(column);
    let title = h_flex()
        .w_full()
        .min_w_0()
        .gap_1p5()
        .items_center()
        .when(shown.numeric, |title| title.justify_end())
        .child(column_icon(shown, column, cx))
        .child(div().min_w_0().truncate().child(name))
        .children(sort_mark(view, column, cx));
    let Some(key_label) = view.delegate.key_label(column, cx) else {
        return title.into_any_element();
    };
    with_hint(("key-column", column), key_label, title)
        .debug_selector(move || format!("key-column-{column}"))
        .w_full()
        .into_any_element()
}

/// The arrow of the column the rows are sorted by.
fn sort_mark(view: &GridView, column: usize, cx: &App) -> Option<impl IntoElement + use<>> {
    let sort = view.delegate.sort_mark(cx)?;
    if sort.column as usize != column {
        return None;
    }
    let (icon, selector) = match sort.direction {
        SortDirection::Ascending => (IconName::ArrowUp, "sort-ascending"),
        SortDirection::Descending => (IconName::ArrowDown, "sort-descending"),
    };
    let mark = div()
        .flex_shrink_0()
        .debug_selector(move || format!("{selector}-{column}"))
        .child(Icon::new(icon).small().text_color(cx.theme().foreground));
    Some(mark)
}

/// The type of a column, or the key that identifies its rows.
fn column_icon(shown: &GridColumn, column: usize, cx: &App) -> impl IntoElement + use<> {
    let (icon, color) = if shown.key {
        (IconName::KeyRound, Palette::of(cx).key())
    } else {
        (type_icon(shown.kind), cx.theme().muted_foreground)
    };
    let selector = if shown.key { "key-icon" } else { "type-icon" };
    div()
        .flex_shrink_0()
        .debug_selector(move || format!("{selector}-{column}"))
        .child(Icon::new(icon).small().text_color(color))
}

fn type_icon(kind: ValueKind) -> IconName {
    match kind {
        ValueKind::Number => IconName::Hash,
        ValueKind::DateTime => IconName::Calendar,
        ValueKind::Boolean => IconName::ToggleLeft,
        ValueKind::Json => IconName::Braces,
        ValueKind::Text => IconName::Type,
        ValueKind::Other => IconName::Columns3,
    }
}

/// The half of an edge's grab area that lies inside its column, with the line that marks it.
fn handle(view: &GridView, column: usize, cx: &mut Context<GridView>) -> impl IntoElement {
    let group = SharedString::from(format!("resizable-handle:{column}"));
    let hovered = cx.theme().muted_foreground;
    let line = div()
        .h_full()
        .justify_center()
        .bg(cx.theme().input)
        .group_hover(&group, |this| this.bg(hovered).h_full())
        .w(px(1.));
    view.resize_band(column, "resizable-handle", cx)
        .group(group)
        .h_full()
        .w(HANDLE_PADDING)
        .ml(-HANDLE_PADDING)
        .justify_end()
        .items_center()
        .child(line)
}
