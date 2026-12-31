//! Fake export and import (docs/PROJECT.md 33.3). No file is read or written: every file
//! holds the same sample, chosen to show all that a plan can say. A file whose name contains
//! `newer`, `broken`, `large` or `many` is refused for that reason.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

use super::{FakeCore, error_info, failed};
use crate::{
    ConnectionId, ConnectionSettings, ConnectionState, ConnectionSummary, ConnectionsFileProblem,
    Endpoint, Environment, ErrorKind, Event, FileEndpoint, FolderId, FolderSummary, ImportAction,
    ImportCounts, ImportFound, ImportInvalid, ImportPlan, ImportPlanId, ImportWarning, PathProblem,
    PlannedConnection, PlannedFolder, RequestId, ServerEndpoint, ServerKind, TlsMode,
};

const SAMPLE_FOLDER: &str = "Analytics";

impl FakeCore {
    pub(super) fn export_connections(
        &self,
        request: RequestId,
        folders: &[FolderId],
        connections: &[ConnectionId],
    ) -> Vec<Event> {
        let knows_connection = |id: &ConnectionId| self.connections.iter().any(|one| one.id == *id);
        if !connections.iter().all(knows_connection) {
            return vec![super::unknown_connection(request)];
        }
        let knows_folder = |id: &FolderId| self.folders.iter().any(|folder| folder.id == *id);
        if !folders.iter().all(knows_folder) {
            return vec![failed(request, ErrorKind::Configuration, "unknown folder")];
        }
        vec![Event::RequestCompleted { request }]
    }

    pub(super) fn read_connections_file(&self, request: RequestId, path: &Path) -> Vec<Event> {
        if let Some(problem) = file_refusal(path) {
            return vec![refused(request, problem)];
        }
        let plan = Box::new(self.sample_plan(path));
        vec![Event::ConnectionsFileRead { request, plan }]
    }

    pub(super) fn import_connections(
        &mut self,
        request: RequestId,
        path: &Path,
        id: ImportPlanId,
        actions: &[ImportAction],
    ) -> Vec<Event> {
        if let Some(problem) = file_refusal(path) {
            return vec![refused(request, problem)];
        }
        let plan = self.sample_plan(path);
        if plan.id != id {
            let plan = Box::new(plan);
            return vec![Event::ConnectionsFileRead { request, plan }];
        }
        let fits = actions.len() == plan.connections.len()
            && plan.connections.iter().zip(actions).all(fits);
        if !fits {
            return vec![refused(request, ConnectionsFileProblem::AnswersMismatch)];
        }
        let mut counts = ImportCounts::default();
        let mut events = Vec::new();
        self.add_sample_folders(&plan, actions);
        for (connection, action) in plan.connections.into_iter().zip(actions) {
            match action {
                ImportAction::Skip => counts.skipped += 1,
                ImportAction::Add => {
                    self.add_imported(connection);
                    counts.added += 1;
                }
                ImportAction::Replace => {
                    events.extend(self.replace_imported(connection));
                    counts.replaced += 1;
                }
            }
        }
        events.push(self.connections_changed());
        events.push(Event::ConnectionsImported { request, counts });
        events
    }

    fn sample_plan(&self, path: &Path) -> ImportPlan {
        let folder_exists = self.folder_named(SAMPLE_FOLDER).is_some();
        let mut connections: Vec<PlannedConnection> = samples()
            .into_iter()
            .map(|(folder, settings)| self.planned(folder, settings))
            .collect();
        connections.extend(invalid_samples());
        ImportPlan {
            id: self.plan_id(path),
            folders: vec![PlannedFolder {
                name: SAMPLE_FOLDER.to_owned(),
                exists: folder_exists,
            }],
            connections,
            unknown_keys: 2,
        }
    }

    fn plan_id(&self, path: &Path) -> ImportPlanId {
        let mut hasher = DefaultHasher::new();
        path.hash(&mut hasher);
        for one in &self.connections {
            // @NOTE: not the state, which connecting changes.
            let saved = (one.id, &one.settings, one.folder, one.password_saved);
            format!("{saved:?}").hash(&mut hasher);
        }
        format!("{:?}", self.folders).hash(&mut hasher);
        ImportPlanId(hasher.finish())
    }

    fn folder_named(&self, name: &str) -> Option<FolderId> {
        let wanted = name.to_lowercase();
        let found = self
            .folders
            .iter()
            .find(|folder| folder.name.to_lowercase() == wanted);
        found.map(|folder| folder.id)
    }

    fn holder_of(&self, folder: Option<&str>, name: &str) -> Option<&ConnectionSummary> {
        let folder = match folder {
            Some(wanted) => Some(self.folder_named(wanted)?),
            None => None,
        };
        self.connections
            .iter()
            .find(|one| one.folder == folder && one.settings.name == name)
    }

    fn free_name(&self, folder: Option<&str>, name: &str) -> String {
        let mut number = 2;
        loop {
            let candidate = format!("{name} ({number})");
            if self.holder_of(folder, &candidate).is_none() {
                return candidate;
            }
            number += 1;
        }
    }

    fn planned(&self, folder: Option<String>, settings: ConnectionSettings) -> PlannedConnection {
        let name = settings.name.clone();
        let holder = self.holder_of(folder.as_deref(), &name);
        let warnings = warnings_of(&settings);
        let settings = Box::new(settings);
        let found = match holder {
            None => ImportFound::New { settings, warnings },
            Some(holder) if holder.settings == *settings => ImportFound::Same { settings },
            Some(holder) => ImportFound::NameTaken {
                forgets_secrets: (holder.password_saved || holder.ssh_secret_saved)
                    && holder.settings.endpoint != settings.endpoint,
                warnings,
                renamed: self.free_name(folder.as_deref(), &name),
                settings,
            },
        };
        PlannedConnection {
            name,
            folder,
            found,
        }
    }

    /// The sample folder, when one of its connections is added.
    fn add_sample_folders(&mut self, plan: &ImportPlan, actions: &[ImportAction]) {
        let receives = plan.connections.iter().zip(actions).any(|(one, action)| {
            *action == ImportAction::Add && one.folder.as_deref() == Some(SAMPLE_FOLDER)
        });
        if !receives || self.folder_named(SAMPLE_FOLDER).is_some() {
            return;
        }
        let highest = self.folders.iter().map(|folder| folder.id.0).max();
        self.folders.push(FolderSummary {
            id: FolderId(highest.unwrap_or(0) + 1),
            name: SAMPLE_FOLDER.to_owned(),
        });
    }

    fn add_imported(&mut self, connection: PlannedConnection) {
        let folder = connection.folder.as_deref();
        let name = match &connection.found {
            ImportFound::NameTaken { renamed, .. } => renamed.clone(),
            ImportFound::Same { .. } => self.free_name(folder, &connection.name),
            _ => connection.name.clone(),
        };
        let folder = folder.and_then(|wanted| self.folder_named(wanted));
        let Some(mut settings) = settings_of(connection.found) else {
            return;
        };
        settings.name = name;
        let next = self.highest_connection_id() + 1;
        self.last_connection_id = next;
        self.connections.push(ConnectionSummary {
            id: ConnectionId(next),
            settings,
            password_saved: false,
            ssh_secret_saved: false,
            state: ConnectionState::Disconnected,
            folder,
        });
    }

    fn replace_imported(&mut self, connection: PlannedConnection) -> Vec<Event> {
        let holder = self.holder_of(connection.folder.as_deref(), &connection.name);
        let Some(id) = holder.map(|holder| holder.id) else {
            return Vec::new();
        };
        let Some(settings) = settings_of(connection.found) else {
            return Vec::new();
        };
        let Some(existing) = self.connection_mut(id) else {
            return Vec::new();
        };
        let repointed = !existing.settings.same_target(&settings)
            || existing.settings.read_only != settings.read_only;
        let reopen = !existing.settings.same_connection(&settings);
        let connected = existing.state == ConnectionState::Connected;
        if existing.settings.endpoint != settings.endpoint {
            existing.password_saved = false;
            existing.ssh_secret_saved = false;
        }
        existing.settings = settings;
        let mut events = Vec::new();
        if reopen && connected {
            events = self.close_connection(id);
        }
        if repointed {
            events.extend(self.invalidate_browses_of(id));
        }
        events
    }
}

fn settings_of(found: ImportFound) -> Option<ConnectionSettings> {
    match found {
        ImportFound::New { settings, .. }
        | ImportFound::Same { settings }
        | ImportFound::NameTaken { settings, .. } => Some(*settings),
        ImportFound::Invalid(_) => None,
    }
}

fn fits((connection, action): (&PlannedConnection, &ImportAction)) -> bool {
    match action {
        ImportAction::Skip => true,
        ImportAction::Add => !matches!(connection.found, ImportFound::Invalid(_)),
        ImportAction::Replace => matches!(connection.found, ImportFound::NameTaken { .. }),
    }
}

fn file_refusal(path: &Path) -> Option<ConnectionsFileProblem> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    let cues = [
        ("newer", ConnectionsFileProblem::Newer { format: 2 }),
        ("broken", ConnectionsFileProblem::Unreadable),
        ("large", ConnectionsFileProblem::TooLarge),
        ("many", ConnectionsFileProblem::TooMany),
    ];
    let cue = cues.into_iter().find(|(word, _)| name.contains(word));
    cue.map(|(_, problem)| problem)
}

fn refused(request: RequestId, problem: ConnectionsFileProblem) -> Event {
    let kind = ErrorKind::ConnectionsFile(problem);
    Event::RequestFailed {
        request,
        error: error_info(kind, "the file of connections cannot be imported"),
    }
}

fn warnings_of(settings: &ConnectionSettings) -> Vec<ImportWarning> {
    let mut warnings = Vec::new();
    if let Endpoint::Server(server) = &settings.endpoint
        && server.tls != TlsMode::VerifyFull
    {
        warnings.push(ImportWarning::WeakTls);
    }
    if settings.environment == Some(Environment::Production) && !settings.confirm_writes {
        warnings.push(ImportWarning::WritesNotConfirmed);
    }
    warnings
}

fn server(name: &str, kind: ServerKind, host: &str, port: u16) -> ConnectionSettings {
    ConnectionSettings::new(
        name,
        Endpoint::Server(ServerEndpoint {
            kind,
            host: host.to_owned(),
            port,
            user: "dbased".to_owned(),
            database: "dbased".to_owned(),
            tls: TlsMode::Prefer,
            ca_file: None,
            ssh: None,
        }),
    )
}

/// Beside the fake's first connections: one saved, one with a taken name and two new.
fn samples() -> Vec<(Option<String>, ConnectionSettings)> {
    let saved = server("Local Postgres", ServerKind::Postgres, "127.0.0.1", 5432);
    let taken = server("Local MySQL", ServerKind::MySql, "db.example.test", 3306);
    let mut loose = server(
        "Reporting",
        ServerKind::Postgres,
        "reports.example.test",
        5432,
    );
    loose.environment = Some(Environment::Production);
    let notes = ConnectionSettings::new(
        "Notes",
        Endpoint::File(FileEndpoint {
            path: "//dbased-fake/data/notes.sqlite".into(),
        }),
    );
    let folder = Some(SAMPLE_FOLDER.to_owned());
    vec![
        (None, saved),
        (None, taken),
        (folder.clone(), loose),
        (folder, notes),
    ]
}

fn invalid_samples() -> Vec<PlannedConnection> {
    let field = |name: &str| name.to_owned();
    let problems = [
        (
            "No host",
            ImportInvalid::Missing {
                field: field("host"),
            },
        ),
        (
            "Bad port",
            ImportInvalid::BadValue {
                field: field("port"),
            },
        ),
        ("Elsewhere", ImportInvalid::Path(PathProblem::Relative)),
        (
            "Lost folder",
            ImportInvalid::UnknownFolder {
                name: field("Archive"),
            },
        ),
    ];
    problems
        .into_iter()
        .map(|(name, problem)| PlannedConnection {
            name: name.to_owned(),
            folder: None,
            found: ImportFound::Invalid(problem),
        })
        .collect()
}
