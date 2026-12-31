//! The question before a connection is made weaker (docs/PROJECT.md 5.3, 28.1).

use std::rc::Rc;

use dbased_commands::{ConnectionState, Environment};
use gpui::{
    App, Div, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use gpui_component::{button::ButtonVariant, h_flex, v_flex};

use crate::{
    environment,
    question_dialog::{self, Answer, Question},
    state::{Retry, is_this_computer},
};

/// The connection a question is about, as it stood when asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub name: String,
    pub host: String,
    pub port: String,
    pub tunnelled: bool,
    pub environment: Option<Environment>,
}

impl Asked {
    fn target(&self) -> String {
        if self.name.trim().is_empty() {
            tr!("tls.this_connection")
        } else {
            format!("\"{}\"", self.name)
        }
    }

    fn address(&self) -> String {
        let (host, port) = (self.host.trim(), self.port.trim());
        if port.is_empty() {
            return host.to_owned();
        }
        format!("{host}:{port}")
    }
}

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
    asked: Asked,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, confirm) = match retry {
        Retry::Unencrypted => ("tls.title", "tls.confirm"),
        Retry::Unchecked => ("tls.unchecked_title", "tls.unchecked_confirm"),
    };
    let lines: Vec<SharedString> = description(retry, &asked)
        .into_iter()
        .map(SharedString::from)
        .collect();
    let question = Question {
        title: crate::i18n::text(title),
        body: Rc::new(move |cx| {
            let heading = (retry == Retry::Unencrypted).then(|| heading(&asked, cx));
            v_flex()
                .debug_selector(|| "retry-question".to_string())
                .gap_3()
                .text_sm()
                .children(heading)
                .children(lines.iter().map(|line| div().child(line.clone())))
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

/// The connection's mark, name and environment, as the question before a write shows them.
fn heading(asked: &Asked, cx: &App) -> Div {
    let environment = asked.environment.as_ref();
    let name = if asked.name.trim().is_empty() {
        tr!("tls.this_connection")
    } else {
        asked.name.clone()
    };
    h_flex()
        .debug_selector(|| "connection-heading".to_string())
        .gap_2()
        .items_center()
        .min_w_0()
        .child(environment::connection_icon(
            environment,
            ConnectionState::Connected,
            cx,
        ))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::BOLD)
                .child(SharedString::from(name)),
        )
        .children(environment.map(|environment| environment::environment_name(environment, cx)))
}

/// The paragraphs of the question.
fn description(retry: Retry, asked: &Asked) -> Vec<String> {
    if retry == Retry::Unchecked {
        return vec![tr!("tls.unchecked_description", target = asked.target())];
    }
    let address = asked.address();
    let exposed = if asked.tunnelled {
        tr!("tls.tunnel_description", address = address)
    } else if is_this_computer(&asked.host, false) {
        tr!("tls.here_description", address = address)
    } else {
        tr!("tls.description", address = address)
    };
    vec![exposed, tr!("tls.saved_as")]
}

#[cfg(test)]
mod tests {
    use super::{Asked, description};
    use crate::state::Retry;

    fn asked(host: &str, tunnelled: bool) -> Asked {
        Asked {
            name: "Reports".to_owned(),
            host: host.to_owned(),
            port: "5432".to_owned(),
            tunnelled,
            environment: None,
        }
    }

    fn unencrypted(host: &str, tunnelled: bool) -> String {
        description(Retry::Unencrypted, &asked(host, tunnelled)).join(" ")
    }

    #[test]
    fn the_warning_names_the_server_and_what_can_be_read() {
        let text = unencrypted("db.example.com", false);
        assert!(text.contains("db.example.com:5432"), "{text}");
        for said in [
            "queries",
            "data",
            "password",
            "VPN",
            "SSH tunnel",
            "If possible",
        ] {
            assert!(text.contains(said), "{said}: {text}");
        }
    }

    #[test]
    fn a_tunnel_is_told_which_stretch_stays_encrypted() {
        let text = unencrypted("db.internal", true);
        assert!(text.contains("to the SSH server stays encrypted"), "{text}");
        assert!(text.contains("password"), "{text}");
    }

    #[test]
    fn this_computer_is_not_told_of_the_network() {
        let text = unencrypted("localhost", false);
        assert!(text.contains("do not cross the network"), "{text}");
    }

    #[test]
    fn skipping_the_check_says_what_an_impostor_would_get() {
        let text = description(Retry::Unchecked, &asked("db.example.com", false)).join(" ");
        assert!(text.contains("\"Reports\""));
        assert!(text.contains("stays encrypted"));
        assert!(text.contains("impostor"));
    }
}
