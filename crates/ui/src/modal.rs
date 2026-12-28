//! How every dialog of the app opens and closes: one short fade with a small settle, the dim
//! behind it fading along. Open dialogs through here, never with `open_dialog` directly (a
//! test checks it).

use std::{cell::Cell, time::Duration};

use gpui::{
    App, Div, FocusHandle, InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _,
    SharedString, Styled as _, Window, black, div, prelude::FluentBuilder as _,
};
use gpui_base::{
    Easing,
    actions::{Cancel, Confirm},
    motion::{Presence, Transition},
};
use gpui_component::{
    ActiveTheme as _, Theme, ThemeStyled as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    dialog::{AlertDialog, Dialog, DialogEntrance, DialogFooter},
};

const DURATION: Duration = Duration::from_millis(140);
const DARK_DIM: f32 = 0.5;
const LIGHT_DIM: f32 = 0.2;
/// The library's key context around what a dialog holds.
const DIALOG_CONTENT: &str = "DialogContent";
/// Our key context around a button that backs out of a dialog.
const BACKS_OUT: &str = "DialogBacksOut";

/// Makes the dialog answer Enter before the focused button does, except on a button that
/// backs out.
///
/// Every `on_ok` here counts on it: a button that got Enter would be clicked, and Enter must
/// never run a write or give a protection up.
fn take_enter_before_buttons(cx: &mut App) {
    // @NOTE: the library leaves Enter to the focused control; a later binding of the same
    // depth wins over that, and the deeper context of a Cancel button wins over both. A text
    // field is deeper too and still gets the key first.
    cx.bind_keys([
        KeyBinding::new("enter", Confirm { secondary: false }, Some(DIALOG_CONTENT)),
        KeyBinding::new("enter", Cancel, Some(BACKS_OUT)),
    ]);
}

/// Every Cancel or Close of a dialog whose `on_ok` does not look at the focus goes through
/// here, so Enter on it backs out.
pub fn backing_out(button: Button) -> Div {
    div().key_context(BACKS_OUT).child(button)
}

/// Draws the ring on a button the app focused itself, which says what Enter will do.
///
/// The library draws it only when the last input was the keyboard.
pub fn show_focus(button: Button, focus: &FocusHandle, window: &Window, cx: &App) -> Button {
    let unmarked = focus.is_focused(window) && !window.last_input_was_keyboard();
    button.when(unmarked, |button| button.focus_ring_style(window, cx))
}

/// The two buttons of a question. The library's own cannot be given the key context.
pub fn answer_footer(
    cancel_label: impl Into<SharedString>,
    ok_label: impl Into<SharedString>,
    ok_variant: ButtonVariant,
) -> DialogFooter {
    let cancel = Button::new("cancel")
        .label(cancel_label.into())
        .on_click(|_, window, cx| window.dispatch_action(Box::new(Cancel), cx));
    let ok = Button::new("ok")
        .label(ok_label.into())
        .with_variant(ok_variant)
        .on_click(|_, window, cx| {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx)
        });
    DialogFooter::new().child(backing_out(cancel)).child(ok)
}

/// Gives the focus back to a dialog that just opened and asked for none.
///
/// The library moves it to the first control. Here a new dialog holds it itself, so Enter
/// answers the question and no button looks chosen.
fn hold_focus(window: &mut Window, cx: &mut App) {
    // @NOTE: called after the first build, so this runs after a focus that the build deferred
    // and before the library's own move, which skips a dialog that lost the focus.
    window.defer(cx, |window, cx| {
        let Some(dialog) = window.focused(cx) else {
            return;
        };
        if !window
            .context_stack()
            .last()
            .is_some_and(|context| context.contains("Dialog"))
        {
            return;
        }
        window.blur(cx);
        window.defer(cx, move |window, cx| dialog.focus(window, cx));
    });
}

/// Sets how dialogs take Enter, and the time and curve of their motion.
pub fn install(cx: &mut App) {
    take_enter_before_buttons(cx);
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
    let first_build = Cell::new(true);
    window.open_alert_dialog(cx, move |alert, window, cx| {
        let alert = build(alert.entrance(DialogEntrance::FadeSlide), window, cx);
        if first_build.replace(false) {
            hold_focus(window, cx);
        }
        alert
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
    let first_build = Cell::new(true);
    window.open_dialog(cx, move |shell, window, cx| {
        let shell = build(shell.entrance(entrance), window, cx);
        if first_build.replace(false) {
            hold_focus(window, cx);
        }
        shell
    });
}
