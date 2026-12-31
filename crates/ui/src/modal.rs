//! How every dialog of the app opens and closes: one short fade with a small settle, the dim
//! behind it fading along. Open dialogs through here, never with `open_dialog` directly (a
//! test checks it).

use std::{cell::Cell, time::Duration};

use gpui::{
    Action, App, Div, FocusHandle, Hsla, InteractiveElement, IntoElement, KeyBinding, KeyDownEvent,
    Keystroke, ParentElement as _, PlatformInput, SharedString, Styled as _, Window, actions,
    black, div, prelude::FluentBuilder as _,
};
use gpui_base::{
    Easing,
    actions::{Cancel, Confirm},
    motion::{Presence, Transition},
};
use gpui_component::{
    ActiveTheme as _, Theme, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    dialog::{AlertDialog, Dialog, DialogEntrance, DialogFooter},
    input::Enter,
};

const DURATION: Duration = Duration::from_millis(140);
const DARK_DIM: f32 = 0.5;
const LIGHT_DIM: f32 = 0.2;
/// The library's key context around everything a dialog holds.
const DIALOG: &str = "Dialog";
/// The one around its body, where the library leaves `Enter` unbound.
const DIALOG_CONTENT: &str = "DialogContent";
/// Around a button that not even its own `Enter` may press.
const NO_ENTER: &str = "DialogNoEnter";
/// Around what is not a button and still answers the dialog with `Enter`.
pub const ANSWERS_CONTEXT: &str = "DialogAnswers";

actions!(dbased_dialog, [IgnoreEnter, PressFocused]);

/// Leaves `Enter` to whatever has the focus: a button presses itself, and the dialog answers
/// nothing on its own. A dialog with text fields goes through `answer_from_fields`.
fn leave_enter_to_the_focused_control(cx: &mut App) {
    // @NOTE: the library confirms a dialog on any `Enter` that no binding took, even with a
    // button focused. Taking it here keeps it away from the library, and from the button
    // too, so the button gets the `Space` it also answers to; its click comes as the key is
    // released. Deeper contexts (a field, `no_enter`) still win over this binding. Must be
    // bound after `gpui_component::init`.
    cx.bind_keys([
        KeyBinding::new("enter", PressFocused, Some(DIALOG)),
        KeyBinding::new("enter", PressFocused, Some(DIALOG_CONTENT)),
        KeyBinding::new("enter", Confirm { secondary: false }, Some(ANSWERS_CONTEXT)),
        KeyBinding::new("enter", IgnoreEnter, Some(NO_ENTER)),
    ]);
    cx.on_action(|_: &PressFocused, cx| cx.defer(press_focused));
}

/// Starts the press of the focused button, as the key going down on it would.
fn press_focused(cx: &mut App) {
    // @NOTE: a global action comes without its window, and tests have no active one.
    let pressed_window = cx
        .active_window()
        .or_else(|| cx.windows().into_iter().next());
    let Some(window) = pressed_window else {
        return;
    };
    let Ok(keystroke) = Keystroke::parse("space") else {
        return;
    };
    let pressed = KeyDownEvent {
        keystroke,
        is_held: false,
        prefer_character_input: false,
    };
    // @NOTE: only fails for a window that just closed, which has nothing left to press.
    let _ = window.update(cx, |_, window, cx| {
        window.dispatch_event(PlatformInput::KeyDown(pressed), cx)
    });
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

/// Gives `handle` the focus as the dialog opens, which is what `Enter` then presses: Cancel
/// in a question, the one button of a message.
pub fn focus_on_open(
    first_build: &Cell<bool>,
    handle: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if first_build.replace(false) {
        // @NOTE: deferred, or the dialog takes the focus back after its first build.
        let handle = handle.clone();
        window.defer(cx, move |window, cx| handle.focus(window, cx));
    }
}

/// Draws the ring on a button the app focused itself, which says what Enter will do.
///
/// The library draws it only when the last input was the keyboard.
/// The ring is the button's own border: a filled one passes `color` that stands out of it.
pub fn show_focus(button: Button, focus: &FocusHandle, window: &Window, cx: &App) -> Button {
    show_focus_in(button, cx.theme().ring, focus, window)
}

fn show_focus_in(button: Button, color: Hsla, focus: &FocusHandle, window: &Window) -> Button {
    let unmarked = focus.is_focused(window) && !window.last_input_was_keyboard();
    button.when(unmarked, |button| button.border_2().border_color(color))
}

/// An alert that asks before a yes: Cancel, with the focus, and the button that agrees.
pub fn question(
    ok_label: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static,
) {
    let ok_label = ok_label.into();
    let cancel_focus = cx.focus_handle();
    let first_build = Cell::new(true);
    alert(window, cx, move |alert, window, cx| {
        focus_on_open(&first_build, &cancel_focus, window, cx);
        // @NOTE: the library's own buttons cannot be given the focus.
        let cancel = Button::new("cancel")
            .label(crate::i18n::text("common.cancel"))
            .track_focus(&cancel_focus)
            .on_click(|_, window, cx| answer(&Cancel, window, cx));
        let cancel = show_focus(cancel, &cancel_focus, window, cx);
        let ok = Button::new("ok")
            .label(ok_label.clone())
            .with_variant(ButtonVariant::Danger)
            .on_click(|_, window, cx| answer(&Confirm { secondary: false }, window, cx));
        build(alert, window, cx).footer(DialogFooter::new().child(cancel).child(ok))
    });
}

/// An alert with nothing to decide: its one button has the focus.
pub fn message(
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static,
) {
    let ok_focus = cx.focus_handle();
    let first_build = Cell::new(true);
    alert(window, cx, move |alert, window, cx| {
        focus_on_open(&first_build, &ok_focus, window, cx);
        let ok = Button::new("ok")
            .label(crate::i18n::text("common.ok"))
            .primary()
            .track_focus(&ok_focus)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let on_fill = cx.theme().foreground;
        let ok = show_focus_in(ok, on_fill, &ok_focus, window);
        build(alert, window, cx).footer(DialogFooter::new().child(ok))
    });
}

fn answer(action: &dyn Action, window: &mut Window, cx: &mut App) {
    window.dispatch_action(action.boxed_clone(), cx);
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

fn alert(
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
