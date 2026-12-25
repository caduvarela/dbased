use gpui::{App, Window};
use gpui_component::{WindowExt as _, button::ButtonVariant};

/// Asks before throwing staged edits away.
pub fn open(
    title: &'static str,
    pending: usize,
    ok_text: &'static str,
    on_confirm: impl Fn(&mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    confirm(title, description(pending), ok_text, on_confirm, window, cx);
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
    window.open_alert_dialog(cx, move |alert, _, _| {
        let on_confirm = on_confirm.clone();
        alert
            .title(title)
            .description(description.clone())
            .confirm()
            .ok_text(ok_text)
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, window, cx| {
                on_confirm(window, cx);
                true
            })
    });
}

fn description(pending: usize) -> String {
    if pending == 1 {
        return "1 staged change has not been applied and will be lost.".to_string();
    }
    format!("{pending} staged changes have not been applied and will be lost.")
}

#[cfg(test)]
mod tests {
    use super::description;

    #[test]
    fn the_text_counts_the_staged_changes() {
        assert_eq!(
            description(3),
            "3 staged changes have not been applied and will be lost."
        );
        assert_eq!(
            description(1),
            "1 staged change has not been applied and will be lost."
        );
    }
}
