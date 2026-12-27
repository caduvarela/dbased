use std::path::PathBuf;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, Endpoint, PasswordSource, PasswordUpdate, RequestId,
};
use secrecy::SecretString;

use super::UiState;
use crate::state::{
    Retry, WorkAtRisk,
    connection_flow::{
        CreateFileStatus, DeleteConfirmation, Outcome, Pending, SaveStatus, TestStatus,
    },
    connection_form::{ConnectionForm, FormErrors},
};

/// User intents about connections (docs/PROJECT.md 11.1).
impl UiState {
    /// Starts a connection test. Nothing is sent while the form is invalid or a test is
    /// already running.
    pub fn test_connection(&mut self, form: &ConnectionForm) -> Result<Vec<Command>, FormErrors> {
        let settings = form.settings()?;
        if self.flow.test == TestStatus::Testing {
            return Ok(Vec::new());
        }
        let request = self.ids.request();
        self.flow.test = TestStatus::Testing;
        let tested = match &settings.endpoint {
            Endpoint::Server(server) => (server.host.clone(), server.tls),
            Endpoint::File(_) => (String::new(), form.tls),
        };
        let (host, tls) = tested;
        self.flow.track(request, Pending::Test { host, tls });
        Ok(vec![Command::TestConnection {
            request,
            id: form.editing(),
            settings,
            password: form.password_source(),
            ssh_secret: PasswordSource::Saved,
        }])
    }

    pub fn save_connection(&mut self, form: &ConnectionForm) -> Result<Vec<Command>, FormErrors> {
        let settings = form.settings()?;
        if self.flow.save == SaveStatus::Saving {
            return Ok(Vec::new());
        }
        if self.save_would_end_transactions(form.editing(), &settings) {
            self.save_to_confirm = Some(Box::new(form.clone()));
            return Ok(Vec::new());
        }
        Ok(self.send_save(form, settings))
    }

    /// A save whose transactions the user has already answered about.
    pub fn save_connection_anyway(&mut self, form: &ConnectionForm) -> Vec<Command> {
        let settings = form.settings();
        settings.map_or_else(|_| Vec::new(), |settings| self.send_save(form, settings))
    }

    fn send_save(&mut self, form: &ConnectionForm, settings: ConnectionSettings) -> Vec<Command> {
        if let Some(editing) = form.editing()
            && self.save_leads_elsewhere(editing, &settings)
        {
            self.released_connection(editing);
        }
        let request = self.ids.request();
        self.flow.save = SaveStatus::Saving;
        self.flow.track(request, Pending::Save);
        vec![Command::SaveConnection {
            request,
            id: form.editing(),
            settings,
            password: form.password_update(),
            ssh_secret: PasswordUpdate::Keep,
            folder: form.folder,
        }]
    }

    fn save_leads_elsewhere(&self, editing: ConnectionId, settings: &ConnectionSettings) -> bool {
        self.connections
            .get(editing)
            .is_some_and(|summary| !summary.settings.same_connection(settings))
    }

    fn save_would_end_transactions(
        &self,
        editing: Option<ConnectionId>,
        settings: &ConnectionSettings,
    ) -> bool {
        let Some(connection) = editing else {
            return false;
        };
        self.save_leads_elsewhere(connection, settings) && self.transaction_count_of(connection) > 0
    }

    /// Asks the Core for an empty database file. Nothing is sent while one is being made.
    pub fn create_database_file(&mut self, path: PathBuf) -> Vec<Command> {
        if matches!(self.flow.create_file, CreateFileStatus::Creating { .. }) {
            return Vec::new();
        }
        let request = self.ids.request();
        self.flow.create_file = CreateFileStatus::Creating {
            request,
            path: path.clone(),
        };
        self.flow.track(request, Pending::CreateFile);
        vec![Command::CreateDatabaseFile { request, path }]
    }

    /// Always asks for the saved password: the Core answers `PasswordRequired` when
    /// there is none, and the prompt takes over.
    pub fn connect(&mut self, connection: ConnectionId) -> Vec<Command> {
        if self.connections.get(connection).is_none() {
            return Vec::new();
        }
        let request = self.ids.request();
        self.flow.track(
            request,
            Pending::Connect {
                connection,
                resume: None,
            },
        );
        vec![Command::Connect {
            request,
            id: connection,
            password: PasswordSource::Saved,
            ssh_secret: PasswordSource::Saved,
        }]
    }

    /// The user accepted a weaker mode for this connection alone: saves it, and connects
    /// once the save is confirmed. Nothing else changes, least of all the default for new
    /// connections.
    // @NOTE: the mode is checked again because the connection may have been edited since
    // the offer, which must never lower it from anywhere else.
    pub fn connect_with(&mut self, connection: ConnectionId, retry: Retry) -> Vec<Command> {
        self.notice_offer = None;
        let Some(summary) = self.connections.get(connection) else {
            return Vec::new();
        };
        let mut settings = summary.settings.clone();
        let Endpoint::Server(server) = &mut settings.endpoint else {
            return Vec::new();
        };
        if server.tls != retry.offered_in() {
            return Vec::new();
        }
        server.tls = retry.accepted_as();
        self.notice = None;
        let request = self.ids.request();
        self.flow.track(request, Pending::AllowRetry(connection));
        vec![Command::SaveConnection {
            request,
            id: Some(connection),
            settings,
            password: PasswordUpdate::Keep,
            ssh_secret: PasswordUpdate::Keep,
            folder: None,
        }]
    }

    pub fn disconnect(&mut self, connection: ConnectionId) -> Vec<Command> {
        if self.connections.get(connection).is_none() {
            return Vec::new();
        }
        self.explorer.end_reveal();
        self.released_connection(connection);
        let request = self.ids.request();
        self.flow.track(request, Pending::Disconnect);
        vec![Command::Disconnect {
            request,
            id: connection,
        }]
    }

    /// What would be lost with `connection`, or with all of them. A cell still being typed
    /// counts once it is committed.
    pub fn work_at_risk(&self, connection: Option<ConnectionId>) -> WorkAtRisk {
        let covered = |other: ConnectionId| connection.is_none_or(|connection| connection == other);
        let open_transactions = self
            .tabs
            .iter()
            .filter(|tab| covered(tab.connection) && tab.in_transaction())
            .count();
        let mut at_risk = WorkAtRisk {
            open_transactions,
            ..WorkAtRisk::default()
        };
        for browse in self
            .browses
            .iter()
            .filter(|browse| covered(browse.connection))
        {
            let changes = browse.staging.counts().total();
            if changes == 0 {
                continue;
            }
            at_risk.staged_changes += changes;
            at_risk.staged_tables.push(browse.title());
        }
        at_risk
    }

    pub fn delete_confirmation(&self, connection: ConnectionId) -> Option<DeleteConfirmation> {
        self.connections.get(connection)?;
        let open_tabs = self
            .tabs
            .iter()
            .filter(|tab| tab.connection == connection)
            .count();
        Some(DeleteConfirmation {
            connection,
            name: self.connections.name(connection),
            open_tabs,
            at_risk: self.work_at_risk(Some(connection)),
        })
    }

    /// Closes the connection's tabs first, then deletes it (docs/PROJECT.md 9.1).
    pub fn delete_connection(&mut self, connection: ConnectionId) -> Vec<Command> {
        if self.connections.get(connection).is_none() {
            return Vec::new();
        }
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .filter(|tab| tab.connection == connection)
            .map(|tab| tab.id)
            .collect();
        let mut commands: Vec<Command> = tabs
            .into_iter()
            .flat_map(|tab| self.close_tab(tab))
            .collect();
        commands.extend(self.close_browses_of(connection));
        let request = self.ids.request();
        self.flow.track(request, Pending::Delete);
        commands.push(Command::DeleteConnection {
            request,
            id: connection,
        });
        commands
    }

    /// Connects with the typed password for this session; `save` also stores it.
    pub fn submit_password(&mut self, password: SecretString, save: bool) -> Vec<Command> {
        let Some(prompt) = self.flow.password_prompt.take() else {
            return Vec::new();
        };
        let connection = prompt.connection;
        let Some(settings) = self
            .connections
            .get(connection)
            .map(|summary| summary.settings.clone())
        else {
            return Vec::new();
        };
        let request = self.ids.request();
        self.flow.track(
            request,
            Pending::Connect {
                connection,
                resume: prompt.resume,
            },
        );
        let mut commands = vec![Command::Connect {
            request,
            id: connection,
            password: PasswordSource::Typed(password.clone()),
            ssh_secret: PasswordSource::Saved,
        }];
        if save {
            let request = self.ids.request();
            self.flow.track(request, Pending::SilentSave);
            commands.push(Command::SaveConnection {
                request,
                id: Some(connection),
                settings,
                password: PasswordUpdate::Save(password),
                ssh_secret: PasswordUpdate::Keep,
                folder: None,
            });
        }
        commands
    }

    pub fn cancel_password(&mut self) {
        self.flow.password_prompt = None;
        self.explorer.end_reveal();
    }

    pub(super) fn connection_request_completed(&mut self, request: RequestId) -> Vec<Command> {
        match self.flow.completed(request) {
            Outcome::Replay(execute) => self.start_run(execute),
            Outcome::Expand(connection) => {
                let mut commands = self.explorer.connected(connection, &mut self.ids);
                commands.extend(self.explorer.continue_reveal(&mut self.ids));
                commands
            }
            Outcome::LoadBrowse(browse) => self.load_restored_browse(browse),
            Outcome::Notice(message) => {
                self.show_notice(message);
                Vec::new()
            }
            Outcome::Refused { connection, error } => {
                self.report_refusal(connection, &error);
                Vec::new()
            }
            Outcome::None => Vec::new(),
        }
    }
}
