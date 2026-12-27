//! The SSH tab: whether the database is reached through an SSH server, and how the user logs
//! in there (docs/PROJECT.md 28.3, 28.7).

use std::path::PathBuf;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _,
    button::Button,
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputState},
    v_flex,
};
use secrecy::{ExposeSecret as _, SecretString};

use super::{ConnectionDialog, LABEL_WIDTH, PromptRow};
use crate::state::{ConnectionForm, FormErrors, LoginChoice, Retest, SshForm};

const PORT_WIDTH: f32 = 72.0;

pub(super) struct SshInputs {
    pub host: Entity<InputState>,
    pub port: Entity<InputState>,
    pub user: Entity<InputState>,
    pub key_file: Entity<InputState>,
    pub password: Entity<InputState>,
    /// Typed in the prompt a test opened; the dialog has no field for it.
    passphrase: SecretString,
}

fn empty_secret() -> SecretString {
    SecretString::from(String::new())
}

impl SshInputs {
    pub fn new(
        form: &ConnectionForm,
        window: &mut Window,
        cx: &mut Context<ConnectionDialog>,
    ) -> Self {
        let mut text_input = |value: &str, placeholder: &'static str, masked: bool| {
            let value = value.to_string();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(masked)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let ssh = &form.ssh;
        let text = crate::i18n::text;
        let saved = if ssh.has_saved_secret() {
            text("form.keep_password")
        } else {
            ""
        };
        Self {
            host: text_input(&ssh.host, text("ssh.server_placeholder"), false),
            port: text_input(&ssh.port, "22", false),
            user: text_input(&ssh.user, text("ssh.user_placeholder"), false),
            key_file: text_input(&ssh.key_file, "~/.ssh/id_ed25519", false),
            password: text_input("", saved, true),
            passphrase: empty_secret(),
        }
    }

    pub fn all(&self) -> [&Entity<InputState>; 5] {
        [
            &self.host,
            &self.port,
            &self.user,
            &self.key_file,
            &self.password,
        ]
    }

    /// Puts what the inputs hold into the form; the secret is the one of the chosen login.
    pub fn collect(&self, form: &mut SshForm, cx: &App) {
        let value = |input: &Entity<InputState>| input.read(cx).value().to_string();
        form.host = value(&self.host);
        form.port = value(&self.port);
        form.user = value(&self.user);
        form.key_file = value(&self.key_file);
        form.secret = match form.login {
            LoginChoice::Password => SecretString::from(value(&self.password)),
            LoginChoice::MyKeys | LoginChoice::KeyFile => self.passphrase.clone(),
        };
    }
}

impl ConnectionDialog {
    pub fn set_ssh_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.form.ssh.enabled = enabled;
        self.edited(cx);
        cx.notify();
    }

    pub fn set_ssh_login(&mut self, login: LoginChoice, cx: &mut Context<Self>) {
        if self.form.ssh.login != login {
            self.ssh.passphrase = empty_secret();
        }
        self.form.ssh.set_login(login);
        self.edited(cx);
        cx.notify();
    }

    pub fn set_save_ssh_secret(&mut self, save: bool, cx: &mut Context<Self>) {
        self.form.ssh.save_secret = save;
        self.edited(cx);
        cx.notify();
    }

    /// What the questions about a test answered: the test runs again with it.
    pub(super) fn take_answers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (retest, refused) = self.state.update(cx, |state, _| {
            let retest = state.flow.questions.retest.take();
            (retest, std::mem::take(&mut state.flow.login_refused))
        });
        // @NOTE: a passphrase has no field to correct it in, so a refused one is dropped.
        if refused {
            self.ssh.passphrase = empty_secret();
        }
        let Some(retest) = retest else {
            return;
        };
        if let Retest::WithSecret { typed, save } = retest
            && let Some(secret) = typed.ssh
        {
            self.form.ssh.save_secret = save;
            if self.form.ssh.login == LoginChoice::Password {
                let text = secret.expose_secret().to_string();
                self.ssh
                    .password
                    .update(cx, |input, cx| input.set_value(text, window, cx));
            } else {
                self.ssh.passphrase = secret;
            }
        }
        self.test(window, cx);
    }

    fn choose_key_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = crate::i18n::text("form.open_prompt");
        self.pick_file(PromptRow::KeyFile, prompt, Self::use_key_file, window, cx);
    }

    fn use_key_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.ssh.key_file.clone();
        self.fill_path(PromptRow::KeyFile, &input, path, window, cx);
    }

    /// Everything below the checkbox keeps its place while SSH is off.
    pub(super) fn render_ssh_panel(
        &self,
        errors: &FormErrors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let enabled = self.form.ssh.enabled;
        let through = Checkbox::new("ssh-enabled")
            .label(crate::i18n::text("ssh.enable"))
            .checked(enabled)
            .on_click(cx.listener(|dialog, checked: &bool, _, cx| {
                dialog.set_ssh_enabled(*checked, cx);
            }));
        let fields = v_flex()
            .gap_2()
            .child(self.render_ssh_server(errors, cx))
            .child(self.field(
                crate::i18n::text("form.user"),
                Input::new(&self.ssh.user).into_any_element(),
                None,
                cx,
            ))
            .child(self.render_ssh_login(errors, cx))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(crate::i18n::text("ssh.as_seen_from_there")),
            )
            .when(!enabled, |fields| fields.invisible());
        v_flex()
            .gap_2()
            .child(
                div()
                    .debug_selector(|| "ssh-enabled".to_string())
                    .child(through),
            )
            .child(fields)
            .into_any_element()
    }

    fn render_ssh_server(&self, errors: &FormErrors, cx: &mut Context<Self>) -> AnyElement {
        let row = h_flex()
            .gap_2()
            .items_center()
            .child(div().flex_1().min_w_0().child(Input::new(&self.ssh.host)))
            .child(div().text_sm().child(crate::i18n::text("form.port")))
            .child(
                div()
                    .w(px(PORT_WIDTH))
                    .flex_shrink_0()
                    .child(Input::new(&self.ssh.port)),
            )
            .into_any_element();
        let error = errors.ssh.host.or(errors.ssh.port);
        self.field(crate::i18n::text("ssh.server"), row, error, cx)
    }

    fn render_ssh_login(&self, errors: &FormErrors, cx: &mut Context<Self>) -> AnyElement {
        let logins = [
            (LoginChoice::MyKeys, crate::i18n::text("ssh.my_keys")),
            (LoginChoice::KeyFile, crate::i18n::text("ssh.key_file")),
            (LoginChoice::Password, crate::i18n::text("form.password")),
        ];
        let chosen = self.form.ssh.login;
        let choice = self.choice(
            "ssh-login",
            &logins,
            chosen,
            |dialog, login, _, cx| dialog.set_ssh_login(login, cx),
            cx,
        );
        // @NOTE: the three take the same place, so picking another does not move the buttons.
        let mut below = div().grid().grid_cols(1);
        for (login, _) in logins {
            let part = match login {
                LoginChoice::MyKeys => self.render_my_keys(cx),
                LoginChoice::KeyFile => self.render_key_file(errors, cx),
                LoginChoice::Password => self.render_ssh_password(cx),
            };
            let cell = v_flex().col_start(1).row_start(1).min_w_0().child(part);
            below = below.child(cell.when(login != chosen, |cell| cell.invisible()));
        }
        v_flex()
            .gap_2()
            .child(self.field(crate::i18n::text("ssh.login"), choice, None, cx))
            .child(below)
            .into_any_element()
    }

    fn render_my_keys(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_2()
            .child(
                div()
                    .pl(px(LABEL_WIDTH + 8.0))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(crate::i18n::text("ssh.my_keys_explanation")),
            )
            .child(self.render_save_passphrase(LoginChoice::MyKeys, cx))
            .into_any_element()
    }

    fn render_key_file(&self, errors: &FormErrors, cx: &mut Context<Self>) -> AnyElement {
        let browse = div()
            .debug_selector(|| "browse-key-file".to_string())
            .child(
                Button::new("browse-key-file")
                    .label(crate::i18n::text("form.browse"))
                    .outline()
                    .on_click(
                        cx.listener(|dialog, _, window, cx| dialog.choose_key_file(window, cx)),
                    ),
            );
        let input = h_flex()
            .gap_1()
            .child(div().flex_1().child(Input::new(&self.ssh.key_file)))
            .child(browse)
            .into_any_element();
        let prompt_error = self.prompt_error_of(PromptRow::KeyFile).map(|message| {
            div()
                .pl(px(LABEL_WIDTH + 8.0))
                .text_xs()
                .text_color(cx.theme().danger)
                .child(message)
        });
        v_flex()
            .gap_2()
            .child(self.field(
                crate::i18n::text("ssh.file"),
                input,
                errors.ssh.key_file,
                cx,
            ))
            .children(prompt_error)
            .child(self.render_save_passphrase(LoginChoice::KeyFile, cx))
            .into_any_element()
    }

    /// Shown only once there is a passphrase to save or to forget.
    fn render_save_passphrase(&self, login: LoginChoice, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.form.ssh;
        let known = form.login == login
            && (!self.ssh.passphrase.expose_secret().is_empty() || self.has_saved_passphrase(cx));
        let id = match login {
            LoginChoice::KeyFile => "save-key-passphrase",
            LoginChoice::MyKeys | LoginChoice::Password => "save-passphrase",
        };
        let save = Checkbox::new(id)
            .label(crate::i18n::text("password.save_passphrase"))
            .checked(form.save_secret)
            .on_click(cx.listener(|dialog, checked: &bool, _, cx| {
                dialog.set_save_ssh_secret(*checked, cx);
            }));
        h_flex()
            .pl(px(LABEL_WIDTH + 8.0))
            .child(div().debug_selector(move || id.to_string()).child(save))
            .when(!known, |row| row.invisible())
            .into_any_element()
    }

    fn has_saved_passphrase(&self, cx: &App) -> bool {
        self.collect(cx).ssh.has_saved_secret()
    }

    fn render_ssh_password(&self, cx: &mut Context<Self>) -> AnyElement {
        let save = Checkbox::new("save-ssh-password")
            .label(crate::i18n::text("common.save_password"))
            .checked(self.form.ssh.save_secret)
            .on_click(cx.listener(|dialog, checked: &bool, _, cx| {
                dialog.set_save_ssh_secret(*checked, cx);
            }));
        v_flex()
            .gap_2()
            .child(
                self.field(
                    crate::i18n::text("form.password"),
                    Input::new(&self.ssh.password)
                        .mask_toggle()
                        .into_any_element(),
                    None,
                    cx,
                ),
            )
            .child(h_flex().pl(px(LABEL_WIDTH + 8.0)).child(save))
            .into_any_element()
    }
}
