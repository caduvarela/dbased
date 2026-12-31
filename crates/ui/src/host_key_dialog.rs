//! An SSH server's key that was not accepted (docs/PROJECT.md 28.4). A key never seen can be
//! trusted, where the Core says so. A changed or revoked one is refused and explained; the old
//! one can only be forgotten from DBased's own file, after asking twice.

use std::{path::Path, rc::Rc};

use dbased_commands::{ErrorKind, HostKey, KnownKey};
use gpui::{
    AnyElement, App, ClipboardItem, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariant},
    h_flex, v_flex,
};

use crate::{
    client::{self, CommandSink},
    question_dialog::{self, Answer, Question},
    state::{AskTarget, HostKeyQuestion, UiState},
};

const LABEL_WIDTH: f32 = 96.0;
const SSH_PORT: u16 = 22;

/// Opens the dialog the question calls for.
pub fn open(
    state: Entity<UiState>,
    sink: CommandSink,
    question: HostKeyQuestion,
    window: &mut Window,
    cx: &mut App,
) {
    let facts = Facts::of(&question);
    let dismissed: Rc<dyn Fn(&mut App)> = {
        let state = state.clone();
        Rc::new(move |cx| {
            state.update(cx, |state, cx| {
                state.cancel_question();
                cx.notify();
            });
        })
    };
    let answer = answer(state, sink, question, dismissed.clone());
    let dismiss = if answer.is_some() {
        "common.cancel"
    } else {
        "common.close"
    };
    let shown = Question {
        title: facts.title(),
        body: Rc::new(move |cx| facts.body(cx)),
        other: None,
        answer,
        dismiss: crate::i18n::text(dismiss),
        dismissed,
    };
    question_dialog::open(shown, window, cx);
}

/// What the dialog lets the user do, which the Core decides.
fn answer(
    state: Entity<UiState>,
    sink: CommandSink,
    question: HostKeyQuestion,
    dismissed: Rc<dyn Fn(&mut App)>,
) -> Option<Answer> {
    if question.kind == ErrorKind::SshHostKeyUnknown && question.may_trust {
        let label = match question.target {
            AskTarget::Test(_) => "host_key.trust_and_test",
            AskTarget::Connect { .. } => "host_key.trust",
        };
        return Some(Answer {
            label: crate::i18n::text(label),
            variant: ButtonVariant::Primary,
            accept: Rc::new(move |_, cx| {
                let question = question.clone();
                let commands = state.update(cx, |state, cx| {
                    cx.notify();
                    state.trust_host_key(question)
                });
                client::dispatch(&sink, &state, commands, cx);
            }),
        });
    }
    let changed = question.kind == ErrorKind::SshHostKeyChanged;
    let forgettable = question.known.as_ref().is_some_and(|key| key.forgettable);
    (changed && forgettable).then(|| Answer {
        label: crate::i18n::text("host_key.forget"),
        variant: ButtonVariant::Danger,
        accept: Rc::new(move |window, cx| {
            let second = ask_to_forget(
                state.clone(),
                sink.clone(),
                question.clone(),
                dismissed.clone(),
            );
            question_dialog::open(second, window, cx);
        }),
    })
}

/// The second question before an old key is removed.
fn ask_to_forget(
    state: Entity<UiState>,
    sink: CommandSink,
    question: HostKeyQuestion,
    dismissed: Rc<dyn Fn(&mut App)>,
) -> Question {
    let server = SharedString::from(server_name(&question.presented));
    Question {
        title: crate::i18n::text("host_key.forget_title"),
        body: Rc::new(move |_| {
            let text = tr!("host_key.forget_question", server = server);
            div().text_sm().child(text).into_any_element()
        }),
        other: None,
        answer: Some(Answer {
            label: crate::i18n::text("host_key.forget_confirm"),
            variant: ButtonVariant::Danger,
            accept: Rc::new(move |_, cx| {
                let question = question.clone();
                let commands = state.update(cx, |state, cx| {
                    cx.notify();
                    state.forget_host_key(question)
                });
                client::dispatch(&sink, &state, commands, cx);
            }),
        }),
        dismiss: crate::i18n::text("common.cancel"),
        dismissed,
    }
}

/// `host`, with the port when it is not SSH's own.
fn server_name(key: &HostKey) -> String {
    if key.port == SSH_PORT {
        return key.host.clone();
    }
    format!("{}:{}", key.host, key.port)
}

/// The command that removes a saved key, or `None` when its parts cannot be quoted so that
/// every shell reads them as written.
fn remove_command(key: &HostKey, file: &Path) -> Option<String> {
    let file = file.to_str()?;
    let name = if key.port == SSH_PORT {
        key.host.clone()
    } else {
        format!("[{}]:{}", key.host, key.port)
    };
    let unsafe_in_quotes = |character: char| {
        character.is_control() || matches!(character, '"' | '$' | '`' | '!' | '%')
    };
    if name.contains(unsafe_in_quotes) || file.contains(unsafe_in_quotes) {
        return None;
    }
    Some(format!("ssh-keygen -R \"{name}\" -f \"{file}\""))
}

/// What the dialog says.
#[derive(Clone)]
struct Facts {
    kind: ErrorKind,
    may_trust: bool,
    key: HostKey,
    known: Option<KnownKey>,
}

impl Facts {
    fn of(question: &HostKeyQuestion) -> Self {
        Self {
            kind: question.kind.clone(),
            may_trust: question.may_trust,
            key: question.presented.clone(),
            known: question.known.clone(),
        }
    }

    fn title(&self) -> &'static str {
        crate::i18n::text(match self.kind {
            ErrorKind::SshHostKeyChanged => "host_key.changed_title",
            ErrorKind::SshHostKeyRevoked => "host_key.revoked_title",
            _ if self.may_trust => "host_key.unknown_title",
            _ => "host_key.strict_title",
        })
    }

    fn explanation(&self) -> &'static str {
        crate::i18n::text(match self.kind {
            ErrorKind::SshHostKeyChanged => "host_key.changed",
            ErrorKind::SshHostKeyRevoked => "host_key.revoked",
            _ if self.may_trust => "host_key.unknown",
            _ => "host_key.strict",
        })
    }

    fn body(&self, cx: &mut App) -> AnyElement {
        let kind = self
            .key
            .openssh
            .split_whitespace()
            .next()
            .unwrap_or_default();
        let mut facts = v_flex()
            .gap_1()
            .child(fact("host_key.server", server_name(&self.key), cx))
            .child(fact("host_key.kind", kind.to_string(), cx));
        facts = match &self.known {
            None => facts.child(fact(
                "host_key.fingerprint",
                self.key.fingerprint.clone(),
                cx,
            )),
            Some(known) => {
                let place = format!("{}:{}", known.file.display(), known.line);
                facts
                    .child(fact("host_key.saved_key", known.fingerprint.clone(), cx))
                    .child(fact("host_key.shown_key", self.key.fingerprint.clone(), cx))
                    .child(fact("host_key.saved_in", place, cx))
            }
        };
        v_flex()
            .debug_selector(|| "host-key".to_string())
            .gap_3()
            .child(div().text_sm().child(self.explanation()))
            .child(facts)
            .children(self.command(cx))
            .into_any_element()
    }

    /// For a changed key in a file DBased does not write: how to remove it by hand.
    fn command(&self, cx: &mut App) -> Option<AnyElement> {
        let known = self.known.as_ref()?;
        if self.kind != ErrorKind::SshHostKeyChanged || known.forgettable {
            return None;
        }
        let command = remove_command(&self.key, &known.file)?;
        let copied = command.clone();
        let copy = Button::new("copy-command")
            .label(crate::i18n::text("host_key.copy_command"))
            .outline()
            .small()
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            });
        let shown = div()
            .debug_selector(|| "remove-command".to_string())
            .w_full()
            .p_2()
            .rounded(cx.theme().radius)
            .bg(cx.theme().muted)
            .font_family(cx.theme().mono_font_family.clone())
            .text_xs()
            .child(command);
        Some(
            v_flex()
                .gap_2()
                .child(div().text_sm().child(crate::i18n::text("host_key.remove")))
                .child(shown)
                .child(h_flex().child(copy))
                .into_any_element(),
        )
    }
}

fn fact(label: &'static str, value: String, cx: &mut App) -> AnyElement {
    h_flex()
        .gap_2()
        .items_start()
        .child(
            div()
                .w(px(LABEL_WIDTH))
                .flex_shrink_0()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(crate::i18n::text(label)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(cx.theme().mono_font_family.clone())
                .text_xs()
                .pt_0p5()
                .child(value),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn key(host: &str, port: u16) -> HostKey {
        HostKey {
            host: host.to_string(),
            port,
            openssh: "ssh-ed25519 AAAA".to_string(),
            fingerprint: "SHA256:x".to_string(),
        }
    }

    #[test]
    fn the_command_names_the_port_only_when_it_is_not_22() {
        let file = PathBuf::from("/home/ana/.ssh/known_hosts");

        let usual = remove_command(&key("bastion", 22), &file);
        let other = remove_command(&key("bastion", 2222), &file);

        let expected = "ssh-keygen -R \"bastion\" -f \"/home/ana/.ssh/known_hosts\"";
        assert_eq!(usual.as_deref(), Some(expected));
        assert!(other.is_some_and(|command| command.contains("\"[bastion]:2222\"")));
    }

    #[test]
    fn no_command_is_offered_that_a_shell_would_read_otherwise() {
        let file = PathBuf::from("/home/ana/.ssh/known_hosts");
        for host in ["a\"b", "a$(x)", "a`x`", "a\nb", "%PATH%"] {
            assert_eq!(remove_command(&key(host, 22), &file), None, "{host:?}");
        }
        let odd = PathBuf::from("/tmp/$HOME/known_hosts");
        assert_eq!(remove_command(&key("bastion", 22), &odd), None);
    }
}
