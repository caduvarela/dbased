//! Draws each value panel over the room its tab keeps for it. A panel inside a tab would be
//! built again with every redraw of that tab, which the dock caches as a whole: every step of
//! a scroll would pay for it (docs/PROJECT.md 23.9).

use gpui::{
    AnyElement, AnyView, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, Entity,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Position, Style,
    StyleRefinement, Styled as _, Window,
};

use super::Workspace;

/// An element of no size, to be placed after the dock: it reads where the tabs of this same
/// frame left their room.
pub(super) struct ValueLayer {
    workspace: Entity<Workspace>,
}

impl ValueLayer {
    pub(super) fn new(workspace: Entity<Workspace>) -> Self {
        Self { workspace }
    }
}

impl IntoElement for ValueLayer {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for ValueLayer {
    type RequestLayoutState = ();
    type PrepaintState = Vec<(Bounds<Pixels>, AnyElement)>;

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
        let style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let placed = self.workspace.read(cx).placed_values(cx);
        placed
            .into_iter()
            .map(|(panel, bounds)| {
                let view = AnyView::from(panel).cached(StyleRefinement::default().size_full());
                let mut view = view.into_any_element();
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    let room = bounds.size.map(AvailableSpace::Definite);
                    view.layout_as_root(room, window, cx);
                    view.prepaint_at(bounds.origin, window, cx);
                });
                (bounds, view)
            })
            .collect()
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        panels: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (bounds, view) in panels {
            let mask = ContentMask { bounds: *bounds };
            window.with_content_mask(Some(mask), |window| view.paint(window, cx));
        }
    }
}
