//! The question before a connection is made weaker (docs/PROJECT.md 5.3, 28.1).

use gpui::{App, Window};
use gpui_component::button::ButtonVariant;

use crate::{modal, state::Retry};

/// The label of every control that offers `retry`.
pub fn action_label(retry: Retry) -> &'static str {
    match retry {
        Retry::Unencrypted => crate::i18n::text("tls.action"),
        Retry::Unchecked => crate::i18n::text("tls.unchecked_action"),
    }
}

/// Asks the user to confirm `retry` for one connection. The text says what is given up;
/// `on_confirm` runs only on an explicit "yes".
pub fn open(
    retry: Retry,
    connection_name: &str,
    on_confirm: impl Fn(&mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, confirm) = match retry {
        Retry::Unencrypted => ("tls.title", "tls.confirm"),
        Retry::Unchecked => ("tls.unchecked_title", "tls.unchecked_confirm"),
    };
    let description = description(retry, connection_name);
    modal::alert(window, cx, move |alert, _, _| {
        let on_confirm = on_confirm.clone();
        alert
            .title(crate::i18n::text(title))
            .description(description.clone())
            .confirm()
            .ok_text(crate::i18n::text(confirm))
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, window, cx| {
                on_confirm(window, cx);
                true
            })
    });
}

fn description(retry: Retry, connection_name: &str) -> String {
    let target = if connection_name.trim().is_empty() {
        tr!("tls.this_connection")
    } else {
        format!("\"{connection_name}\"")
    };
    match retry {
        Retry::Unencrypted => tr!("tls.description", target = target),
        Retry::Unchecked => tr!("tls.unchecked_description", target = target),
    }
}

#[cfg(test)]
mod tests {
    use super::description;
    use crate::state::Retry;

    #[test]
    fn the_warning_names_the_connection_and_the_plaintext_risk() {
        let text = description(Retry::Unencrypted, "Reports");
        assert!(text.contains("\"Reports\""));
        assert!(text.contains("unencrypted"));
        assert!(text.contains("password"));
    }

    #[test]
    fn skipping_the_check_says_what_an_impostor_would_get() {
        let text = description(Retry::Unchecked, "Reports");
        assert!(text.contains("\"Reports\""));
        assert!(text.contains("stays encrypted"));
        assert!(text.contains("impostor"));
    }

    #[test]
    fn an_unnamed_form_still_reads_naturally() {
        let text = description(Retry::Unencrypted, "  ");
        assert!(text.contains("off for this connection only"));
    }
}
