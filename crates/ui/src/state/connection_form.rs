use std::path::PathBuf;

use dbased_commands::{
    ConnectionId, ConnectionSettings, ConnectionSummary, DatabaseKind, ENVIRONMENT_NAME_LIMIT,
    Endpoint, Environment, EnvironmentColor, FileEndpoint, FolderId, PasswordSource,
    PasswordUpdate, PathProblem, ServerEndpoint, ServerKind, TlsMode, TransactionMode,
};
use secrecy::{ExposeSecret as _, SecretString};

use super::ssh_form::{SshErrors, SshForm};

const POSTGRES_PORT: u16 = 5432;
const MYSQL_PORT: u16 = 3306;

/// `None` for a database that is not reached over the network.
pub fn default_port(kind: DatabaseKind) -> Option<u16> {
    match kind {
        DatabaseKind::Postgres => Some(POSTGRES_PORT),
        DatabaseKind::MySql => Some(MYSQL_PORT),
        DatabaseKind::Sqlite => None,
    }
}

pub fn tls_label(tls: TlsMode) -> &'static str {
    match tls {
        TlsMode::Disable => crate::i18n::text("form.tls_off"),
        TlsMode::Prefer => crate::i18n::text("form.tls_preferred"),
        TlsMode::Require => crate::i18n::text("form.tls_encrypted"),
        TlsMode::VerifyFull => crate::i18n::text("form.tls_verified"),
    }
}

/// What the chosen mode does, shown under the choice.
pub fn tls_explanation(tls: TlsMode) -> &'static str {
    match tls {
        TlsMode::Disable => crate::i18n::text("form.tls_off_explanation"),
        TlsMode::Prefer => crate::i18n::text("form.tls_preferred_explanation"),
        TlsMode::Require => crate::i18n::text("form.tls_encrypted_explanation"),
        TlsMode::VerifyFull => crate::i18n::text("form.tls_verified_explanation"),
    }
}

/// Whether the connection may travel unencrypted, which is then shown as a warning
/// (docs/PROJECT.md 5.3: an unencrypted connection is never an accident).
pub fn may_be_unencrypted(tls: TlsMode) -> bool {
    !matches!(tls, TlsMode::Require | TlsMode::VerifyFull)
}

/// Which environment the dialog has picked (docs/PROJECT.md 16.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EnvironmentChoice {
    #[default]
    None,
    Development,
    Staging,
    Production,
    Custom,
}

/// The connection dialog's fields as the user typed them. The password is a
/// `SecretString`, so `Debug` never prints it (docs/PROJECT.md 5.1).
#[derive(Debug, Clone)]
pub struct ConnectionForm {
    pub name: String,
    pub kind: DatabaseKind,
    pub host: String,
    /// Raw text: it may not be a number yet.
    pub port: String,
    pub database: String,
    pub user: String,
    pub password: SecretString,
    pub save_password: bool,
    pub tls: TlsMode,
    /// The authority file of `VerifyFull`, as typed; empty for the system's authorities.
    pub ca_file: String,
    // @NOTE: as loaded, so that a path written by hand does not block saving anything else.
    loaded_ca_file: String,
    pub ssh: SshForm,
    /// The SQLite database file, as typed.
    pub path: String,
    pub read_only: bool,
    /// The driver whose default the port may still be following.
    port_driver: DatabaseKind,
    editing: Option<ConnectionId>,
    /// Where a new connection goes; an existing one is moved in the explorer.
    pub folder: Option<FolderId>,
    password_was_saved: bool,
    pub environment: EnvironmentChoice,
    /// The name of a custom environment, as typed.
    pub custom_name: String,
    pub custom_color: EnvironmentColor,
    pub confirm_writes: bool,
    // @TODO: the dialog does not show it yet; kept so saving does not erase it.
    pub transaction_mode: TransactionMode,
    loaded_environment: Option<Environment>,
}

/// One message per invalid field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormErrors {
    pub name: Option<&'static str>,
    pub host: Option<&'static str>,
    pub port: Option<&'static str>,
    pub user: Option<&'static str>,
    pub path: Option<&'static str>,
    pub ca_file: Option<&'static str>,
    pub ssh: Box<SshErrors>,
    pub environment: Option<&'static str>,
}

impl FormErrors {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl Default for ConnectionForm {
    fn default() -> Self {
        Self::new()
    }
}

impl ConnectionForm {
    /// A new connection: Postgres on its default port, the server verified (docs/PROJECT.md
    /// 28.1), password saved unless the user unchecks it.
    pub fn new() -> Self {
        Self {
            name: String::new(),
            kind: DatabaseKind::Postgres,
            host: "localhost".to_string(),
            port: POSTGRES_PORT.to_string(),
            database: String::new(),
            user: String::new(),
            password: SecretString::from(String::new()),
            save_password: true,
            tls: TlsMode::VerifyFull,
            ca_file: String::new(),
            loaded_ca_file: String::new(),
            ssh: SshForm::default(),
            path: String::new(),
            read_only: false,
            port_driver: DatabaseKind::Postgres,
            editing: None,
            folder: None,
            password_was_saved: false,
            environment: EnvironmentChoice::None,
            custom_name: String::new(),
            custom_color: EnvironmentColor::Blue,
            confirm_writes: false,
            transaction_mode: TransactionMode::Off,
            loaded_environment: None,
        }
    }

    /// Edit an existing connection. The password is never sent back to the UI, so the
    /// field starts empty and an empty field means "keep what is saved".
    pub fn from_summary(summary: &ConnectionSummary) -> Self {
        let settings = &summary.settings;
        let mut form = Self {
            name: settings.name.clone(),
            kind: settings.kind(),
            save_password: summary.password_saved,
            editing: Some(summary.id),
            folder: summary.folder,
            password_was_saved: summary.password_saved,
            confirm_writes: settings.confirm_writes,
            transaction_mode: settings.transaction_mode,
            loaded_environment: settings.environment.clone(),
            ..Self::new()
        };
        form.fill_environment(settings.environment.as_ref());
        form.read_only = settings.read_only;
        match &settings.endpoint {
            Endpoint::Server(server) => {
                form.fill_server(server);
                if let Some(tunnel) = &server.ssh {
                    form.ssh = SshForm::from_tunnel(tunnel, summary.ssh_secret_saved);
                }
            }
            Endpoint::File(file) => form.fill_file(file),
        }
        form
    }

    fn fill_server(&mut self, server: &ServerEndpoint) {
        self.host = server.host.clone();
        self.port = server.port.to_string();
        self.database = server.database.clone();
        self.user = server.user.clone();
        self.tls = server.tls;
        // @NOTE: a stored path is always valid UTF-8, as a database file's is.
        self.ca_file = server
            .ca_file
            .as_ref()
            .map(|file| file.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.loaded_ca_file = self.ca_file.clone();
        self.port_driver = server.kind.into();
    }

    fn fill_file(&mut self, file: &FileEndpoint) {
        self.host.clear();
        self.port.clear();
        // @NOTE: a stored path is always valid UTF-8 (the Core refuses any other).
        self.path = file.path.to_string_lossy().into_owned();
    }

    fn fill_environment(&mut self, environment: Option<&Environment>) {
        self.environment = match environment {
            None => EnvironmentChoice::None,
            Some(Environment::Development) => EnvironmentChoice::Development,
            Some(Environment::Staging) => EnvironmentChoice::Staging,
            Some(Environment::Production) => EnvironmentChoice::Production,
            Some(Environment::Custom { name, color }) => {
                self.custom_name = name.clone();
                self.custom_color = *color;
                EnvironmentChoice::Custom
            }
        };
    }

    /// Picks an environment. Another one brings its own answer to whether writes are
    /// confirmed, which the user may then change.
    pub fn set_environment(&mut self, choice: EnvironmentChoice) {
        if self.environment == choice {
            return;
        }
        self.environment = choice;
        self.confirm_writes = choice == EnvironmentChoice::Production;
    }

    /// Picks a custom environment another connection already has.
    pub fn use_custom(&mut self, name: &str, color: EnvironmentColor) {
        self.set_environment(EnvironmentChoice::Custom);
        self.custom_name = name.to_string();
        self.custom_color = color;
    }

    /// The environment the form stands for.
    pub fn chosen_environment(&self) -> Option<Environment> {
        Some(match self.environment {
            EnvironmentChoice::None => return None,
            EnvironmentChoice::Development => Environment::Development,
            EnvironmentChoice::Staging => Environment::Staging,
            EnvironmentChoice::Production => Environment::Production,
            EnvironmentChoice::Custom => Environment::Custom {
                name: self.custom_name.trim().to_string(),
                color: self.custom_color,
            },
        })
    }

    fn environment_error(&self) -> Option<&'static str> {
        let chosen = self.chosen_environment();
        // @NOTE: a name typed into the file by hand must not block saving anything else.
        if chosen == self.loaded_environment {
            return None;
        }
        let Some(Environment::Custom { name, .. }) = chosen else {
            return None;
        };
        if name.is_empty() {
            return Some(crate::i18n::text("environment.name_required"));
        }
        (name.chars().count() > ENVIRONMENT_NAME_LIMIT)
            .then(|| crate::i18n::text("environment.name_too_long"))
    }

    pub fn editing(&self) -> Option<ConnectionId> {
        self.editing
    }

    pub fn password_was_saved(&self) -> bool {
        self.password_was_saved
    }

    /// Switches the driver. The port follows only while it is empty or still the old
    /// driver's default, so a port the user chose is never overwritten.
    pub fn set_kind(&mut self, kind: DatabaseKind) {
        if self.kind == kind {
            return;
        }
        self.kind = kind;
        // @NOTE: a file has no port, so the field and what it follows are left alone.
        let Some(new_default) = default_port(kind) else {
            return;
        };
        let old_default = default_port(self.port_driver).map(|port| port.to_string());
        let untouched =
            self.port.trim().is_empty() || old_default.as_deref() == Some(self.port.trim());
        if untouched {
            self.port = new_default.to_string();
        }
        self.port_driver = kind;
    }

    pub fn errors(&self) -> FormErrors {
        let name = required(&self.name, crate::i18n::text("form.name_required"));
        if self.server_kind().is_none() {
            return FormErrors {
                name,
                path: self.path_error(),
                environment: self.environment_error(),
                ..FormErrors::default()
            };
        }
        FormErrors {
            name,
            host: required(&self.host, crate::i18n::text("form.host_required")),
            port: self.port_error(),
            user: required(&self.user, crate::i18n::text("form.user_required")),
            path: None,
            ca_file: self.ca_file_error(),
            ssh: Box::new(self.ssh.errors()),
            environment: self.environment_error(),
        }
    }

    /// A relative path would be read from wherever DBased happens to run.
    pub fn ca_file_error(&self) -> Option<&'static str> {
        let unused = self.tls != TlsMode::VerifyFull || self.ca_file == self.loaded_ca_file;
        if unused {
            return None;
        }
        let path = self.chosen_ca_file()?;
        (!path.is_absolute()).then(|| crate::i18n::text("form.path_relative"))
    }

    fn chosen_ca_file(&self) -> Option<PathBuf> {
        let text = self.ca_file.trim();
        (!text.is_empty()).then(|| PathBuf::from(text))
    }

    /// The same checks the Core runs on a database file path (docs/PROJECT.md 12.2).
    pub fn path_error(&self) -> Option<&'static str> {
        self.file_endpoint().check_path().err().map(path_message)
    }

    fn file_endpoint(&self) -> FileEndpoint {
        FileEndpoint {
            path: PathBuf::from(&self.path),
        }
    }

    fn server_kind(&self) -> Option<ServerKind> {
        match self.kind {
            DatabaseKind::Postgres => Some(ServerKind::Postgres),
            DatabaseKind::MySql => Some(ServerKind::MySql),
            DatabaseKind::Sqlite => None,
        }
    }

    fn port_error(&self) -> Option<&'static str> {
        let text = self.port.trim();
        if text.is_empty() {
            return Some(crate::i18n::text("form.port_required"));
        }
        match text.parse::<u16>() {
            Ok(port) if port > 0 => None,
            _ => Some(crate::i18n::text("form.port_range")),
        }
    }

    /// The settings to send, or what is wrong. The database is optional: both server
    /// drivers have a default.
    pub fn settings(&self) -> Result<ConnectionSettings, FormErrors> {
        let errors = self.errors();
        if !errors.is_empty() {
            return Err(errors);
        }
        let endpoint = match self.server_kind() {
            Some(kind) => Endpoint::Server(self.server_endpoint(kind)?),
            None => Endpoint::File(self.file_endpoint()),
        };
        Ok(ConnectionSettings {
            name: self.name.trim().to_string(),
            endpoint,
            environment: self.chosen_environment(),
            confirm_writes: self.confirm_writes,
            transaction_mode: self.transaction_mode,
            read_only: self.read_only,
        })
    }

    fn server_endpoint(&self, kind: ServerKind) -> Result<ServerEndpoint, FormErrors> {
        let port = self.port.trim().parse::<u16>().map_err(|_| self.errors())?;
        Ok(ServerEndpoint {
            kind,
            host: self.host.trim().to_string(),
            port,
            user: self.user.trim().to_string(),
            database: self.database.trim().to_string(),
            tls: self.tls,
            ca_file: self.chosen_ca_file(),
            ssh: self.ssh.tunnel(),
        })
    }

    fn has_typed_password(&self) -> bool {
        !self.password.expose_secret().is_empty()
    }

    /// What `SaveConnection` does with the password: a typed one is stored when the box
    /// is checked, an empty one leaves what is stored alone, and unchecking forgets it.
    pub fn password_update(&self) -> PasswordUpdate {
        if self.server_kind().is_none() {
            return PasswordUpdate::Keep;
        }
        if !self.save_password {
            return PasswordUpdate::Forget;
        }
        if self.has_typed_password() {
            return PasswordUpdate::Save(self.password.clone());
        }
        PasswordUpdate::Keep
    }

    /// What `SaveConnection` does with the SSH password or passphrase.
    pub fn ssh_secret_update(&self) -> PasswordUpdate {
        if self.server_kind().is_none() {
            return PasswordUpdate::Keep;
        }
        self.ssh.secret_update()
    }

    /// What `TestConnection` logs in to the SSH server with.
    pub fn ssh_secret_source(&self) -> PasswordSource {
        if self.server_kind().is_none() {
            return PasswordSource::None;
        }
        self.ssh.secret_source()
    }

    /// What `TestConnection` authenticates with.
    pub fn password_source(&self) -> PasswordSource {
        if self.server_kind().is_none() {
            return PasswordSource::None;
        }
        if self.has_typed_password() {
            return PasswordSource::Typed(self.password.clone());
        }
        if self.editing.is_some() && self.password_was_saved {
            return PasswordSource::Saved;
        }
        PasswordSource::None
    }
}

fn path_message(problem: PathProblem) -> &'static str {
    match problem {
        PathProblem::Empty => crate::i18n::text("form.path_required"),
        PathProblem::NotUtf8 => crate::i18n::text("form.path_not_utf8"),
        PathProblem::InMemory => crate::i18n::text("form.path_in_memory"),
        PathProblem::Uri => crate::i18n::text("form.path_uri"),
        PathProblem::Relative => crate::i18n::text("form.path_relative"),
    }
}

fn required(text: &str, message: &'static str) -> Option<&'static str> {
    text.trim().is_empty().then_some(message)
}

#[cfg(test)]
mod tests;
