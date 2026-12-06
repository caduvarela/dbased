use gpui::{App, Window};
use gpui_component::{WindowExt as _, button::ButtonVariant};

/// The label of every control that offers the unencrypted retry (docs/PROJECT.md 5.3).
pub const ACTION_LABEL: &str = "Connect without encryption (this connection only)";

/// Asks the user to confirm switching one connection to unencrypted. The text says what
/// travels in plaintext; `on_confirm` runs only on an explicit "yes".
pub fn open(
    connection_name: &str,
    on_confirm: impl Fn(&mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let description = description(connection_name);
    window.open_alert_dialog(cx, move |alert, _, _| {
        let on_confirm = on_confirm.clone();
        alert
            .title("Connect without encryption?")
            .description(description.clone())
            .confirm()
            .ok_text("Connect unencrypted")
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, window, cx| {
                on_confirm(window, cx);
                true
            })
    });
}

fn description(connection_name: &str) -> String {
    let target = if connection_name.trim().is_empty() {
        "this connection".to_owned()
    } else {
        format!("\"{connection_name}\"")
    };
    format!(
        "The server does not support TLS. Without encryption the password and all data \
         travel unencrypted, readable by anyone on the network path. Only {target} is \
         switched to TLS mode Disable; the default for new connections stays Require."
    )
}

#[cfg(test)]
mod tests {
    use super::description;

    #[test]
    fn the_warning_names_the_connection_and_the_plaintext_risk() {
        let text = description("Reports");
        assert!(text.contains("\"Reports\""));
        assert!(text.contains("unencrypted"));
        assert!(text.contains("password"));
    }

    #[test]
    fn an_unnamed_form_still_reads_naturally() {
        assert!(description("  ").contains("Only this connection"));
    }
}
