use std::cell::Cell;

use dbased_commands::{Endpoint, SshLogin};
use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::ButtonVariants as _,
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputState},
    v_flex,
};
use secrecy::SecretString;

use crate::{
    client::{self, CommandSink},
    modal,
    state::{AskTarget, PasswordPrompt, Secret, UiState},
};

const DIALOG_WIDTH: f32 = 400.0;

/// Asks for a connection's password for this session (docs/PROJECT.md 5.1), or for the SSH
/// password or passphrase (28.3), with an optional "save it" choice.
pub struct PasswordDialog {
    state: Entity<UiState>,
    sink: CommandSink,
    prompt: PasswordPrompt,
    texts: Texts,
    password: Entity<InputState>,
    save: bool,
}

/// What the dialog says, which follows what is asked for and by whom.
#[derive(Clone)]
struct Texts {
    title: &'static str,
    explanation: String,
    detail: Option<String>,
    save: &'static str,
    accept: &'static str,
}

fn texts(state: &UiState, prompt: &PasswordPrompt) -> Texts {
    let (name, password_login, accept) = match &prompt.target {
        AskTarget::Connect { connection, .. } => {
            let settings = state.connections.get(*connection);
            let login = settings.and_then(|summary| match &summary.settings.endpoint {
                Endpoint::Server(server) => server.ssh.as_ref().map(|ssh| ssh.login.clone()),
                Endpoint::File(_) => None,
            });
            let name = state.connections.name(*connection);
            (name, login == Some(SshLogin::Password), "common.connect")
        }
        AskTarget::Test(tested) => {
            let name = tested.name.clone();
            (name, tested.password_login, "password.test")
        }
    };
    let accept = crate::i18n::text(accept);
    match prompt.secret {
        Secret::Database => Texts {
            title: crate::i18n::text("password.title"),
            explanation: if prompt.wrong {
                tr!("password.wrong", connection = name)
            } else {
                tr!("password.explanation", connection = name)
            },
            detail: prompt.detail.clone(),
            save: crate::i18n::text("common.save_password"),
            accept,
        },
        Secret::Ssh if password_login => Texts {
            title: crate::i18n::text("password.ssh_title"),
            explanation: if prompt.wrong {
                tr!("password.ssh_wrong", connection = name)
            } else {
                tr!("password.ssh_explanation", connection = name)
            },
            detail: None,
            save: crate::i18n::text("common.save_password"),
            accept,
        },
        Secret::Ssh => Texts {
            title: crate::i18n::text("password.passphrase_title"),
            explanation: if prompt.wrong {
                tr!("password.passphrase_wrong", connection = name)
            } else {
                tr!("password.passphrase_explanation", connection = name)
            },
            detail: prompt.detail.clone(),
            save: crate::i18n::text("password.save_passphrase"),
            accept,
        },
    }
}

/// Opens the prompt for the question waiting in `state`, taking it.
pub fn open(
    state: Entity<UiState>,
    sink: CommandSink,
    window: &mut Window,
    cx: &mut App,
) -> Option<Entity<PasswordDialog>> {
    let prompt = state.update(cx, |state, _| state.flow.questions.password_prompt.take())?;
    let texts = texts(state.read(cx), &prompt);
    let title = texts.title;
    let dialog = cx.new(|cx| PasswordDialog::new(state, sink, prompt, texts, window, cx));
    let content = dialog.clone();
    let on_ok = dialog.clone();
    let on_cancel = dialog.clone();
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            content.update(cx, |dialog, cx| dialog.focus(window, cx));
        }
        let on_ok = on_ok.clone();
        let on_cancel = on_cancel.clone();
        shell
            .title(title)
            .w(px(DIALOG_WIDTH))
            .overlay_closable(false)
            .on_ok(move |_, _, cx| {
                on_ok.update(cx, |dialog, cx| dialog.submit(cx));
                true
            })
            .on_cancel(move |_, _, cx| {
                on_cancel.update(cx, |dialog, cx| dialog.cancel(cx));
                true
            })
            .child(content.clone())
    });
    Some(dialog)
}

impl PasswordDialog {
    fn new(
        state: Entity<UiState>,
        sink: CommandSink,
        prompt: PasswordPrompt,
        texts: Texts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        Self {
            state,
            sink,
            prompt,
            texts,
            password,
            save: false,
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.password
            .update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn set_save(&mut self, save: bool, cx: &mut Context<Self>) {
        self.save = save;
        cx.notify();
    }

    pub fn submit(&mut self, cx: &mut Context<Self>) {
        // @NOTE: the input keeps its own copy of the text; this only limits ours.
        let password = SecretString::from(self.password.read(cx).value().to_string());
        let save = self.save;
        let prompt = self.prompt.clone();
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.submit_secret(prompt, password, save)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.cancel_question();
            cx.notify();
        });
    }

    #[cfg(test)]
    pub fn input(&self) -> &Entity<InputState> {
        &self.password
    }
}

impl Render for PasswordDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let save = Checkbox::new("remember-password")
            .label(self.texts.save)
            .checked(self.save)
            .on_click(cx.listener(|dialog, checked: &bool, _, cx| {
                dialog.set_save(*checked, cx);
            }));
        modal::answer_from_fields(v_flex())
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(SharedString::from(self.texts.explanation.clone()))
                    .children(self.texts.detail.clone().map(|detail| {
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_xs()
                            .child(detail)
                    })),
            )
            .child(Input::new(&self.password).mask_toggle())
            .child(save)
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        crate::focus::button("cancel-password", cx)
                            .label(crate::i18n::text("common.cancel"))
                            .outline()
                            .small()
                            .on_click(cx.listener(|dialog, _, window, cx| {
                                dialog.cancel(cx);
                                window.close_dialog(cx);
                            })),
                    )
                    .child(
                        crate::focus::button("connect-password", cx)
                            .label(self.texts.accept)
                            .primary()
                            .small()
                            .on_click(cx.listener(|dialog, _, window, cx| {
                                dialog.submit(cx);
                                window.close_dialog(cx);
                            })),
                    ),
            )
    }
}
