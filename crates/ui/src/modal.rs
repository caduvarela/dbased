//! How every dialog of the app opens and closes: one short fade with a small settle, the dim
//! behind it fading along. Open dialogs through here, never with `open_dialog` directly (a
//! test checks it).

use std::time::Duration;

use gpui::{
    App, Div, InteractiveElement, IntoElement, KeyBinding, NoAction, ParentElement as _,
    Styled as _, Window, actions, black, div,
};
use gpui_base::{
    Easing,
    actions::Confirm,
    motion::{Presence, Transition},
};
use gpui_component::{
    ActiveTheme as _, Theme, WindowExt as _,
    dialog::{AlertDialog, Dialog, DialogEntrance},
    input::Enter,
};

const DURATION: Duration = Duration::from_millis(140);
const DARK_DIM: f32 = 0.5;
const LIGHT_DIM: f32 = 0.2;
/// The library's key context around everything a dialog holds.
const DIALOG: &str = "Dialog";
/// Around a button that not even its own `Enter` may press.
const NO_ENTER: &str = "DialogNoEnter";
/// Around what is not a button and still answers the dialog with `Enter`.
pub const ANSWERS_CONTEXT: &str = "DialogAnswers";

actions!(dbased_dialog, [IgnoreEnter]);

/// Leaves `Enter` to whatever has the focus: a button presses itself, and the dialog answers
/// nothing on its own. A dialog with text fields goes through `answer_from_fields`.
fn leave_enter_to_the_focused_control(cx: &mut App) {
    // @NOTE: the library answers Enter before any button of a dialog sees it, so Enter on
    // Cancel confirmed. Must be bound after `gpui_component::init` to win over it.
    cx.bind_keys([
        KeyBinding::new("enter", NoAction, Some(DIALOG)),
        KeyBinding::new("enter", Confirm { secondary: false }, Some(ANSWERS_CONTEXT)),
        KeyBinding::new("enter", IgnoreEnter, Some(NO_ENTER)),
    ]);
}

/// Around the text fields of a dialog: `Enter` in one answers the dialog.
pub fn answer_from_fields<E: InteractiveElement>(content: E) -> E {
    // @NOTE: a field passes its Enter on. Unclaimed, it would be typed into the field.
    content.on_action(|enter: &Enter, window, cx| {
        if enter.secondary {
            cx.propagate();
        } else {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
        }
    })
}

/// For what only a click or `Space` may do.
pub fn no_enter(button: impl IntoElement) -> Div {
    div()
        .key_context(NO_ENTER)
        .on_action(|_: &IgnoreEnter, _, _| {})
        .child(button)
}

/// Sets how dialogs take `Enter`, and the time and curve of their motion.
pub fn install(cx: &mut App) {
    leave_enter_to_the_focused_control(cx);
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
