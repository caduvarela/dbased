//! The one ring that says where the keyboard is (docs/PROJECT.md 33.7). Every button of the
//! app is made here. Text fields keep the library's tinted border.

use gpui::{
    App, BoxShadow, ElementId, FocusHandle, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, StyleRefinement, Styled as _, Window, div, point,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{ActiveTheme as _, FocusableExt as _, button::Button, switch::Switch};

const WIDTH: f32 = 2.0;
/// Keeps the ring apart from a fill of its own color.
const GAP: f32 = 1.0;
/// How far around a switch its ring is drawn, outside the layout.
const AROUND_SWITCH: f32 = 3.0;

/// A `Button` that shows the ring when the keyboard brought the focus to it.
pub fn button(id: impl Into<ElementId>, cx: &App) -> Button {
    let (color, ring) = (cx.theme().ring, ring(cx));
    Button::new(id)
        .focus_ring(false)
        .focus_visible(move |style| with_ring(style, color, ring))
}

/// Draws the ring on a button the app focused itself, which says what `Enter` will do, also
/// when the last input was the mouse.
pub fn marked(button: Button, focus: &FocusHandle, window: &Window, cx: &App) -> Button {
    let unmarked = focus.is_focused(window) && !window.last_input_was_keyboard();
    button.when(unmarked, |button| {
        button.border_color(cx.theme().ring).shadow(ring(cx))
    })
}

// @NOTE: shadows inside the edge take no room, and no scrolling area or dialog cuts them. A
// border is painted over them, so it takes the color too. The later one is painted on top.
fn ring(cx: &App) -> Vec<BoxShadow> {
    let band = |color, spread| BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(spread),
        inset: true,
    };
    vec![
        band(cx.theme().background, WIDTH + GAP),
        band(cx.theme().ring, WIDTH),
    ]
}

fn with_ring(mut style: StyleRefinement, color: Hsla, ring: Vec<BoxShadow>) -> StyleRefinement {
    style.border_color = Some(color);
    style.box_shadow = Some(ring);
    style
}

/// A switch with the ring around it, label and all.
// @NOTE: the library marks a focused switch by tinting a hidden border, in the color of the
// track when it is on. Its focus handle is out of reach, so a wrapper looks for the focus.
#[derive(IntoElement)]
pub struct RingedSwitch {
    id: &'static str,
    switch: Switch,
}

pub fn switch(id: &'static str, switch: Switch) -> RingedSwitch {
    RingedSwitch { id, switch }
}

impl RenderOnce for RingedSwitch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id;
        let around = window
            .use_keyed_state((ElementId::from(id), "ring"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let shown = around.contains_focused(window, cx) && window.last_input_was_keyboard();
        let ring = shown.then(|| {
            div()
                .debug_selector(move || format!("focus-ring:{id}"))
                .absolute()
                .top(px(-AROUND_SWITCH))
                .bottom(px(-AROUND_SWITCH))
                .left(px(-AROUND_SWITCH))
                .right(px(-AROUND_SWITCH))
                .rounded(cx.theme().radius)
                .border_2()
                .border_color(cx.theme().ring)
        });
        div()
            .relative()
            .track_focus(&around)
            // @NOTE: a click on the wrapper must not take the keyboard from where it is.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .child(self.switch.focus_ring(false))
            .children(ring)
    }
}
