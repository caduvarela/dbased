//! The question before a connection is made weaker (docs/PROJECT.md 5.3, 28.1).

use std::rc::Rc;

use gpui::{
    App, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div,
};
use gpui_component::button::ButtonVariant;

use crate::{
    question_dialog::{self, Answer, Question},
    state::Retry,
};

/// The label of every control that offers `retry`.
pub fn action_label(retry: Retry) -> &'static str {
    match retry {
        Retry::Unencrypted | Retry::UnencryptedHere => crate::i18n::text("tls.action"),
        Retry::Unchecked => crate::i18n::text("tls.unchecked_action"),
    }
}

/// Asks the user to confirm `retry` for one connection. The text says what is given up;
/// `on_confirm` runs only on an explicit "yes".
pub fn open(
    retry: Retry,
    connection_name: &str,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, confirm) = match retry {
        Retry::Unencrypted | Retry::UnencryptedHere => ("tls.title", "tls.confirm"),
        Retry::Unchecked => ("tls.unchecked_title", "tls.unchecked_confirm"),
    };
    let description = SharedString::from(description(retry, connection_name));
    let question = Question {
        title: crate::i18n::text(title),
        body: Rc::new(move |_| {
            div()
                .debug_selector(|| "retry-question".to_string())
                .text_sm()
                .child(description.clone())
                .into_any_element()
        }),
        other: None,
        answer: Some(Answer {
            label: crate::i18n::text(confirm),
            variant: ButtonVariant::Danger,
            accept: Rc::new(on_confirm),
        }),
        dismiss: crate::i18n::text("common.cancel"),
        dismissed: Rc::new(|_| {}),
    };
    question_dialog::open(question, window, cx);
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
        Retry::UnencryptedHere => tr!("tls.here_description", target = target),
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
    fn this_computer_is_not_told_of_an_impostor() {
        let text = description(Retry::UnencryptedHere, "Reports");
        assert!(text.contains("\"Reports\""));
        assert!(text.contains("has no TLS"), "{text}");
        assert!(!text.contains("impostor"), "{text}");
    }

    #[test]
    fn an_unnamed_form_still_reads_naturally() {
        let text = description(Retry::Unencrypted, "  ");
        assert!(text.contains("off for this connection only"));
    }
}
