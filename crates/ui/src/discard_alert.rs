use gpui::{App, Window};
use gpui_component::button::ButtonVariant;

use crate::{i18n, modal, state::staged_consequence};

/// Asks before throwing staged edits away.
pub fn open(
    title: &'static str,
    pending: usize,
    ok_text: &'static str,
    on_confirm: impl Fn(&mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let description = staged_consequence(pending, &[]);
    confirm(title, description, ok_text, on_confirm, window, cx);
}

/// Asks before losing work; `on_confirm` runs only on an explicit "yes".
pub fn confirm(
    title: &'static str,
    description: String,
    ok_text: &'static str,
    on_confirm: impl Fn(&mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    confirm_then(title, description, ok_text, on_confirm, |_| {}, window, cx);
}

/// The same, and runs `on_close` once the dialog is gone, whatever the answer.
pub fn confirm_then(
    title: &'static str,
    description: String,
    ok_text: &'static str,
    on_confirm: impl Fn(&mut Window, &mut App) + Clone + 'static,
    on_close: impl Fn(&mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    modal::alert(window, cx, move |alert, _, _| {
        let on_confirm = on_confirm.clone();
        let on_close = on_close.clone();
        alert
            .title(title)
            .description(description.clone())
            .footer(modal::answer_footer(
                i18n::text("common.cancel"),
                ok_text,
                ButtonVariant::Danger,
            ))
            .on_ok(move |_, window, cx| {
                on_confirm(window, cx);
                true
            })
            .on_close(move |_, _, cx| on_close(cx))
    });
}
