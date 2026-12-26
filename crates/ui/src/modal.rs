//! How every dialog of the app opens and closes: one short fade with a small settle, the dim
//! behind it fading along. Open dialogs through here, never with `open_dialog` directly (a
//! test checks it).

use std::time::Duration;

use gpui::{App, IntoElement, Styled as _, Window, black, div};
use gpui_base::{
    Easing,
    motion::{Presence, Transition},
};
use gpui_component::{
    ActiveTheme as _, Theme, WindowExt as _,
    dialog::{AlertDialog, Dialog, DialogEntrance},
};

const DURATION: Duration = Duration::from_millis(140);
const DARK_DIM: f32 = 0.5;
const LIGHT_DIM: f32 = 0.2;

/// Sets the time and curve of the dialog motion.
pub fn install(cx: &mut App) {
    // @NOTE: dialogs read these tokens for both directions; nothing else the app shows does.
    // Upstream's curve is over half way after one frame, which reads as a jump.
    Theme::update(cx, |theme| {
        theme.motion.duration_normal = DURATION;
        if let Ok(ease_out) = Easing::cubic_bezier(0.33, 1.0, 0.68, 1.0) {
            theme.motion.easing_enter = ease_out;
        }
    });
}

pub fn open(
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
) {
    open_with(DialogEntrance::FadeSlide, window, cx, build);
}

/// Without any animation of its own, for what must feel instant.
pub fn open_instant(
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
) {
    open_with(DialogEntrance::None, window, cx, build);
}

pub fn alert(
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static,
) {
    window.open_alert_dialog(cx, move |alert, window, cx| {
        build(alert.entrance(DialogEntrance::FadeSlide), window, cx)
    });
}

/// The dim behind the dialogs, drawn by the workspace. Upstream's own appears at once and
/// only its removal fades, so the theme makes it see-through and it still takes the clicks.
pub fn backdrop(window: &mut Window, cx: &mut App) -> Option<impl IntoElement + use<>> {
    let open = window.has_active_dialog(cx);
    let easing = cx.theme().motion_tokens().easing_enter.clone();
    let duration = cx.theme().motion_tokens().duration_normal;
    let sample = Presence::new("modal-backdrop", open)
        .transition(Transition::new(duration).easing(easing))
        .sample(window, cx);
    // @NOTE: an absent one still reports while it first settles, so nothing is drawn then.
    let visible = sample.should_render() && sample.progress > 0.0;
    let dim = if cx.theme().is_dark() {
        DARK_DIM
    } else {
        LIGHT_DIM
    };
    visible.then(|| {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(black().opacity(dim * sample.progress))
    })
}

fn open_with(
    entrance: DialogEntrance,
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
) {
    window.open_dialog(cx, move |shell, window, cx| {
        build(shell.entrance(entrance), window, cx)
    });
}
