//! The file of connections. Its records list what is exported: nothing else of the store, a
//! secret or a mark of one least of all, can reach it.

use std::path::Path;

use dbased_commands::{
    ConnectionId, ConnectionSettings, CoreSentence, Endpoint, Environment, FolderId, FolderSummary,
    ServerKind, SshLogin, SshTunnel, TlsMode, TransactionMode,
};
use serde::Serialize;

use super::super::decode::COLORS;
use super::super::{ConnectionStore, Snapshot, StoredConnection};
use crate::CoreError;
use crate::files::{Access, replace_atomically, storage_problem};

pub(super) const FORMAT: i64 = 1;

const HAND_EDIT_NOTE: &str = "# DBased checks these numbers to notice a file that was cut short. \
     After adding or removing entries by hand, correct them or delete them.\n";
/// The last lines of the file, without which the numbers are not believed.
const END: &str = "\n[end]\n";

#[derive(Serialize)]
struct ExportFile<'a> {
    format: i64,
    app: &'a str,
    folder_count: usize,
    connection_count: usize,
    folders: Vec<ExportFolder<'a>>,
    connections: Vec<ExportConnection<'a>>,
}

#[derive(Serialize)]
struct ExportFolder<'a> {
    name: &'a str,
}

#[derive(Default, Serialize)]
struct ExportConnection<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<&'a str>,
    kind: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    database: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tls: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ca_file: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    confirm_writes: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transaction_mode: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    environment: Option<ExportEnvironment<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ssh: Option<ExportSsh<'a>>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum ExportEnvironment<'a> {
    Named(&'a str),
    Custom { name: &'a str, color: &'a str },
}

#[derive(Serialize)]
struct ExportSsh<'a> {
    host: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<&'a str>,
    login: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    key_file: Option<&'a str>,
}

pub(super) fn write(
    store: &ConnectionStore,
    path: &Path,
    folders: &[FolderId],
    connections: &[ConnectionId],
) -> Result<(), CoreError> {
    refuse_own_file(store, path)?;
    let text = render(&store.load()?, folders, connections)?;
    replace_atomically(path, text.as_bytes(), Access::OwnerOnly).map_err(|error| {
        CoreError::Storage(format!(
            "could not write the file of connections ({:?}): {error}",
            storage_problem(&error)
        ))
    })
}

// @NOTE: the file dialog can point anywhere, and this would replace every saved connection.
fn refuse_own_file(store: &ConnectionStore, path: &Path) -> Result<(), CoreError> {
    let resolved = std::fs::canonicalize(path);
    if resolved.is_ok_and(|resolved| resolved == store.target()) {
        return Err(CoreError::Configuration(
            "the settings file of DBased cannot be exported over".to_owned(),
        ));
    }
    Ok(())
}

fn render(
    snapshot: &Snapshot,
    folders: &[FolderId],
    connections: &[ConnectionId],
) -> Result<String, CoreError> {
    let chosen = chosen_connections(snapshot, connections)?;
    let chosen_folders = chosen_folders(snapshot, folders, &chosen)?;
    let records = chosen
        .iter()
        .map(|connection| {
            let folder = connection
                .folder
                .and_then(|id| name_of(&snapshot.folders, id));
            record(&connection.settings, folder)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let file = ExportFile {
        format: FORMAT,
        app: env!("CARGO_PKG_VERSION"),
        folder_count: chosen_folders.len(),
        connection_count: records.len(),
        folders: chosen_folders
            .iter()
            .map(|folder| ExportFolder { name: &folder.name })
            .collect(),
        connections: records,
    };
    let text = toml::to_string(&file).map_err(|error| {
        CoreError::Internal(format!("could not write the connections: {error}"))
    })?;
    let noted = text.replacen("folder_count", &format!("{HAND_EDIT_NOTE}folder_count"), 1);
    Ok(noted + END)
}

/// In display order, whatever the order they were asked in.
fn chosen_connections<'a>(
    snapshot: &'a Snapshot,
    wanted: &[ConnectionId],
) -> Result<Vec<&'a StoredConnection>, CoreError> {
    let is_saved = |id: &ConnectionId| snapshot.connections.iter().any(|known| known.id == *id);
    if !wanted.iter().all(is_saved) {
        return Err(CoreError::UnknownConnection);
    }
    let chosen = snapshot.connections.iter();
    Ok(chosen.filter(|known| wanted.contains(&known.id)).collect())
}

fn chosen_folders<'a>(
    snapshot: &'a Snapshot,
    wanted: &[FolderId],
    connections: &[&StoredConnection],
) -> Result<Vec<&'a FolderSummary>, CoreError> {
    if !wanted
        .iter()
        .all(|id| name_of(&snapshot.folders, *id).is_some())
    {
        return Err(CoreError::Configuration(
            CoreSentence::UnknownFolder.english().to_owned(),
        ));
    }
    let holds_one = |folder: FolderId| {
        connections
            .iter()
            .any(|connection| connection.folder == Some(folder))
    };
    let chosen = snapshot.folders.iter();
    Ok(chosen
        .filter(|folder| wanted.contains(&folder.id) || holds_one(folder.id))
        .collect())
}

fn name_of(folders: &[FolderSummary], id: FolderId) -> Option<&str> {
    let folder = folders.iter().find(|folder| folder.id == id)?;
    Some(&folder.name)
}

fn record<'a>(
    settings: &'a ConnectionSettings,
    folder: Option<&'a str>,
) -> Result<ExportConnection<'a>, CoreError> {
    let environment = settings.environment.as_ref();
    let confirms = environment.is_some_and(Environment::confirms_writes_by_default);
    let transaction_mode = match settings.transaction_mode {
        TransactionMode::Off => None,
        TransactionMode::Smart => Some("smart"),
        TransactionMode::Manual => Some("manual"),
    };
    let shared = ExportConnection {
        name: &settings.name,
        folder,
        // @NOTE: only what differs from the default is written, so the file stays readable.
        confirm_writes: (settings.confirm_writes != confirms).then_some(settings.confirm_writes),
        read_only: settings.read_only.then_some(true),
        transaction_mode,
        environment: environment.map(environment_record),
        ..ExportConnection::default()
    };
    let server = match &settings.endpoint {
        Endpoint::Server(server) => server,
        Endpoint::File(file) => {
            return Ok(ExportConnection {
                kind: "sqlite",
                path: Some(text_of(&file.path)?),
                ..shared
            });
        }
    };
    Ok(ExportConnection {
        kind: match server.kind {
            ServerKind::Postgres => "postgres",
            ServerKind::MySql => "mysql",
        },
        host: Some(&server.host),
        port: Some(server.port),
        user: Some(&server.user),
        database: Some(&server.database),
        tls: Some(match server.tls {
            TlsMode::Disable => "disable",
            TlsMode::Prefer => "prefer",
            TlsMode::Require => "require",
            TlsMode::VerifyFull => "verify-full",
        }),
        ca_file: server.ca_file.as_deref().map(text_of).transpose()?,
        ssh: server.ssh.as_ref().map(ssh_record).transpose()?,
        ..shared
    })
}

fn environment_record(environment: &Environment) -> ExportEnvironment<'_> {
    match environment {
        Environment::Development => ExportEnvironment::Named("development"),
        Environment::Staging => ExportEnvironment::Named("staging"),
        Environment::Production => ExportEnvironment::Named("production"),
        Environment::Custom { name, color } => {
            let known = COLORS.iter().find(|(_, known)| known == color);
            ExportEnvironment::Custom {
                name,
                color: known.map_or("gray", |(color_name, _)| color_name),
            }
        }
    }
}

fn ssh_record(tunnel: &SshTunnel) -> Result<ExportSsh<'_>, CoreError> {
    let (login, key_file) = match &tunnel.login {
        SshLogin::MyKeys => ("keys", None),
        SshLogin::Password => ("password", None),
        SshLogin::KeyFile(file) => ("key-file", Some(text_of(file)?)),
    };
    Ok(ExportSsh {
        host: &tunnel.host,
        port: tunnel.port,
        user: tunnel.user.as_deref(),
        login,
        key_file,
    })
}

fn text_of(path: &Path) -> Result<&str, CoreError> {
    path.to_str()
        .ok_or_else(|| CoreError::Storage("a path is not valid UTF-8".to_owned()))
}
