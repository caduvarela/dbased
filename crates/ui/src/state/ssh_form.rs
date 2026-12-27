//! The SSH tab of the connection form (docs/PROJECT.md 28.3, 28.7), free of GPUI.

use std::path::PathBuf;

use dbased_commands::{PasswordSource, PasswordUpdate, SshLogin, SshTunnel};
use secrecy::{ExposeSecret as _, SecretString};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LoginChoice {
    #[default]
    MyKeys,
    KeyFile,
    Password,
}

#[derive(Debug, Clone)]
pub struct SshForm {
    pub enabled: bool,
    pub host: String,
    /// Raw text; empty for what the SSH configuration says, or 22.
    pub port: String,
    pub user: String,
    pub login: LoginChoice,
    pub key_file: String,
    // @NOTE: as loaded, so that a path written by hand does not block saving anything else.
    loaded_key_file: String,
    /// The password or the passphrase, as typed; which one follows `login`.
    pub secret: SecretString,
    pub save_secret: bool,
    /// The login the keychain holds a secret of.
    saved_login: Option<SshLogin>,
}

/// One message per invalid SSH field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshErrors {
    pub host: Option<&'static str>,
    pub port: Option<&'static str>,
    pub key_file: Option<&'static str>,
}

impl Default for SshForm {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: String::new(),
            user: String::new(),
            login: LoginChoice::MyKeys,
            key_file: String::new(),
            loaded_key_file: String::new(),
            secret: SecretString::from(String::new()),
            save_secret: true,
            saved_login: None,
        }
    }
}

impl SshForm {
    pub fn from_tunnel(tunnel: &SshTunnel, secret_saved: bool) -> Self {
        let (login, key_file) = match &tunnel.login {
            SshLogin::MyKeys => (LoginChoice::MyKeys, String::new()),
            SshLogin::Password => (LoginChoice::Password, String::new()),
            // @NOTE: a stored path is always valid UTF-8, as a database file's is.
            SshLogin::KeyFile(file) => (LoginChoice::KeyFile, file.to_string_lossy().into_owned()),
        };
        Self {
            enabled: true,
            host: tunnel.host.clone(),
            port: tunnel.port.map(|port| port.to_string()).unwrap_or_default(),
            user: tunnel.user.clone().unwrap_or_default(),
            login,
            loaded_key_file: key_file.clone(),
            key_file,
            save_secret: secret_saved,
            saved_login: secret_saved.then(|| tunnel.login.clone()),
            ..Self::default()
        }
    }

    /// Another login is another secret: what was typed does not carry over.
    pub fn set_login(&mut self, login: LoginChoice) {
        if self.login == login {
            return;
        }
        self.login = login;
        self.secret = SecretString::from(String::new());
        self.save_secret = true;
    }

    fn chosen_login(&self) -> SshLogin {
        match self.login {
            LoginChoice::MyKeys => SshLogin::MyKeys,
            LoginChoice::Password => SshLogin::Password,
            LoginChoice::KeyFile => SshLogin::KeyFile(PathBuf::from(self.key_file.trim())),
        }
    }

    /// Whether the keychain has the secret of the login as it stands.
    pub fn has_saved_secret(&self) -> bool {
        self.saved_login == Some(self.chosen_login())
    }

    pub fn has_typed_secret(&self) -> bool {
        !self.secret.expose_secret().is_empty()
    }

    /// The tunnel the form stands for; `None` connects directly.
    pub fn tunnel(&self) -> Option<SshTunnel> {
        if !self.enabled {
            return None;
        }
        let user = self.user.trim();
        Some(SshTunnel {
            host: self.host.trim().to_string(),
            port: self.port.trim().parse().ok(),
            user: (!user.is_empty()).then(|| user.to_string()),
            login: self.chosen_login(),
        })
    }

    pub fn errors(&self) -> SshErrors {
        if !self.enabled {
            return SshErrors::default();
        }
        let no_host = self.host.trim().is_empty();
        SshErrors {
            host: no_host.then(|| crate::i18n::text("ssh.server_required")),
            port: self.port_error(),
            key_file: self.key_file_error(),
        }
    }

    fn port_error(&self) -> Option<&'static str> {
        let text = self.port.trim();
        if text.is_empty() {
            return None;
        }
        match text.parse::<u16>() {
            Ok(port) if port > 0 => None,
            _ => Some(crate::i18n::text("form.port_range")),
        }
    }

    fn key_file_error(&self) -> Option<&'static str> {
        if self.login != LoginChoice::KeyFile {
            return None;
        }
        let text = self.key_file.trim();
        if text.is_empty() {
            return Some(crate::i18n::text("ssh.key_file_required"));
        }
        let path = PathBuf::from(text);
        // @NOTE: the Core reads a leading `~` as the home directory.
        let found = path.is_absolute() || path.starts_with("~") || text == self.loaded_key_file;
        (!found).then(|| crate::i18n::text("form.path_relative"))
    }

    /// What `SaveConnection` does with the secret: the rules of the database password.
    pub fn secret_update(&self) -> PasswordUpdate {
        if !self.enabled {
            return PasswordUpdate::Keep;
        }
        if !self.save_secret {
            return PasswordUpdate::Forget;
        }
        if self.has_typed_secret() {
            return PasswordUpdate::Save(self.secret.clone());
        }
        PasswordUpdate::Keep
    }

    /// What `TestConnection` logs in with. Unticking "save" also stops reading the saved one,
    /// so that a wrong one can be typed again.
    pub fn secret_source(&self) -> PasswordSource {
        if !self.enabled {
            return PasswordSource::None;
        }
        if self.has_typed_secret() {
            return PasswordSource::Typed(self.secret.clone());
        }
        if self.save_secret && self.has_saved_secret() {
            return PasswordSource::Saved;
        }
        PasswordSource::None
    }
}
