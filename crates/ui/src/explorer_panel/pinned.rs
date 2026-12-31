//! The pinned path (docs/PROJECT.md 32.4): the open ancestors of the first visible row, drawn
//! over the top of the tree.

use std::{cell::RefCell, rc::Rc};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Style, UniformListScrollHandle, Window, px, relative,
    size,
};

/// The path never takes more than this many rows.
const ROW_LIMIT: usize = 4;
/// Nor more than this share of the tree's height.
const HEIGHT_SHARE: f32 = 3.0;
/// Left free at the right, so that the scrollbar stays visible and takes the pointer.
pub(super) const SCROLLBAR_ROOM: Pixels = px(12.0);
/// The line under the last row.
pub(super) const LINE: Pixels = px(1.0);

/// What the path needs to know of a row of the tree, kept from one frame to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Outlined {
    pub depth: usize,
    pub parent: Option<usize>,
}

/// The outline of a tree from the depth of each row, in display order.
pub(super) fn outline(depths: impl Iterator<Item = usize>) -> Vec<Outlined> {
    let mut ancestors: Vec<usize> = Vec::new();
    depths
        .enumerate()
        .map(|(index, depth)| {
            ancestors.truncate(depth);
            let parent = ancestors.last().copied();
            ancestors.push(index);
            Outlined { depth, parent }
        })
        .collect()
}

pub(super) fn most_rows(viewport: Pixels, row_height: Pixels) -> usize {
    if row_height <= px(0.0) {
        return 0;
    }
    let fitting = (viewport / HEIGHT_SHARE / row_height).floor();
    (fitting.max(0.0) as usize).min(ROW_LIMIT)
}

/// The rows to pin when the tree is scrolled `scrolled` down. Each place of the path takes
/// the ancestor, at that level, of the lowest row it touches: a row arriving at its own level
/// is never covered.
pub(super) fn pinned_rows(
    outlined: &[Outlined],
    scrolled: Pixels,
    row_height: Pixels,
    limit: usize,
) -> Vec<usize> {
    let mut pinned = Vec::new();
    if scrolled <= px(0.0) || row_height <= px(0.0) {
        return pinned;
    }
    let top = (scrolled / row_height).floor() as usize;
    let part_hidden = usize::from(scrolled - row_height * top as f32 > px(0.5));
    for level in 0..limit {
        let lowest = top + level + part_hidden;
        let Some(ancestor) = ancestor_at(outlined, lowest, level) else {
            break;
        };
        let parent = outlined.get(ancestor).and_then(|row| row.parent);
        if parent != pinned.last().copied() {
            break;
        }
        pinned.push(ancestor);
    }
    pinned
}

/// The ancestor of the row at `index` that is at `level`; none for a row not under that level.
fn ancestor_at(outlined: &[Outlined], index: usize, level: usize) -> Option<usize> {
    let mut row = *outlined.get(index)?;
    if row.depth <= level {
        return None;
    }
    let mut found = index;
    while row.depth > level {
        found = row.parent?;
        row = *outlined.get(found)?;
    }
    Some(found)
}

type Draw = Box<dyn Fn(&[usize], &mut Window, &mut App) -> AnyElement>;

/// Laid over the tree and painted after it, so that it reads the offset of this frame.
pub(super) struct PinnedPath {
    pub outline: Rc<RefCell<Vec<Outlined>>>,
    pub scroll: UniformListScrollHandle,
    pub row_height: Pixels,
    pub draw: Draw,
}

impl Element for PinnedPath {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            position: gpui::Position::Absolute,
            ..Style::default()
        };
        style.inset.top = px(0.0).into();
        style.inset.left = px(0.0).into();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let scrolled = -self.scroll.0.borrow().base_handle.offset().y;
        let limit = most_rows(bounds.size.height, self.row_height);
        let pinned = pinned_rows(&self.outline.borrow(), scrolled, self.row_height, limit);
        if pinned.is_empty() {
            return None;
        }
        let mut path = (self.draw)(&pinned, window, cx);
        let width = (bounds.size.width - SCROLLBAR_ROOM).max(px(0.0));
        let height = self.row_height * pinned.len() as f32 + LINE;
        let space = size(
            AvailableSpace::Definite(width),
            AvailableSpace::Definite(height),
        );
        path.layout_as_root(space, window, cx);
        path.prepaint_at(bounds.origin, window, cx);
        Some(path)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _layout: &mut (),
        path: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(path) = path {
            path.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests;
