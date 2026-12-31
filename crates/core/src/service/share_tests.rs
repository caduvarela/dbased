//! Export and import as the UI asks for them.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use dbased_commands::{
    Command, ConnectionId, ConnectionState, ConnectionSummary, ConnectionsFileProblem, Endpoint,
    ErrorKind, Event, ImportAction, ImportCounts, ImportPlan, PasswordSource, PasswordUpdate,
    RequestId, SshLogin, SshTunnel,
};
use secrecy::SecretString;

use super::test_support::{Harness, ScriptedConnector, failed_kind, settings};
use super::{InMemorySecretStore, SecretStore};

async fn save_with_secret(harness: &Harness, request: u64, name: &str) -> ConnectionId {
    let mut tunnelled = settings(name);
    if let Endpoint::Server(server) = &mut tunnelled.endpoint {
        server.ssh = Some(SshTunnel {
            host: "bastion".into(),
            port: None,
            user: None,
            login: SshLogin::Password,
        });
    }
    let events = harness
        .request(
            Command::SaveConnection {
                request: RequestId(request),
                id: None,
                settings: tunnelled,
                password: PasswordUpdate::Save(SecretString::from("MARK-database-password")),
                ssh_secret: PasswordUpdate::Save(SecretString::from("MARK-ssh-password")),
                folder: None,
            },
            RequestId(request),
        )
        .await;
    match events.last() {
        Some(Event::ConnectionSaved { id, .. }) => *id,
        other => panic!("expected ConnectionSaved, got {other:?}"),
    }
}

async fn export(harness: &Harness, request: u64, connections: Vec<ConnectionId>) -> PathBuf {
    let path = harness.config_path.with_file_name("exported.toml");
    let events = harness
        .request(
            Command::ExportConnections {
                request: RequestId(request),
                path: path.clone(),
                folders: Vec::new(),
                connections,
            },
            RequestId(request),
        )
        .await;
    assert_eq!(
        events,
        [Event::RequestCompleted {
            request: RequestId(request)
        }]
    );
    path
}

async fn read(harness: &Harness, request: u64, path: &std::path::Path) -> ImportPlan {
    let events = harness
        .request(
            Command::ReadConnectionsFile {
                request: RequestId(request),
                path: path.to_path_buf(),
            },
            RequestId(request),
        )
        .await;
    match events.into_iter().last() {
        Some(Event::ConnectionsFileRead { plan, .. }) => *plan,
        other => panic!("expected a plan, got {other:?}"),
    }
}

async fn import(
    harness: &Harness,
    request: u64,
    (path, plan): (&std::path::Path, &ImportPlan),
    actions: Vec<ImportAction>,
) -> Vec<Event> {
    let command = Command::ImportConnections {
        request: RequestId(request),
        path: path.to_path_buf(),
        plan: plan.id,
        actions,
    };
    harness.request(command, RequestId(request)).await
}

/// Changes the host in an exported file.
fn moved_elsewhere(path: &std::path::Path) {
    let text = std::fs::read_to_string(path).unwrap();
    let changed = text.replace("\"localhost\"", "\"db.test\"");
    assert_ne!(text, changed);
    std::fs::write(path, changed).unwrap();
}

fn listed(events: &[Event]) -> &[ConnectionSummary] {
    match events.iter().rev().nth(1) {
        Some(Event::ConnectionsChanged { connections, .. }) => connections,
        other => panic!("expected ConnectionsChanged before the end, got {other:?}"),
    }
}

#[tokio::test]
async fn an_export_holds_no_secret_of_the_keychain() {
    let harness = Harness::new().await;
    let id = save_with_secret(&harness, 1, "db").await;

    let path = export(&harness, 2, vec![id]).await;

    let written = std::fs::read(path).unwrap();
    assert!(!written.windows(4).any(|bytes| bytes == b"MARK"));
}

#[tokio::test]
async fn replacing_with_another_host_empties_the_keychain_and_closes_the_connection() {
    let harness = Harness::new().await;
    let id = save_with_secret(&harness, 1, "db").await;
    harness.connect(2, id, PasswordSource::Saved).await;
    let path = export(&harness, 3, vec![id]).await;
    moved_elsewhere(&path);
    let plan = read(&harness, 4, &path).await;

    let events = import(&harness, 5, (&path, &plan), vec![ImportAction::Replace]).await;

    assert_eq!(harness.secrets.get(id).unwrap().map(|_| ()), None);
    assert_eq!(harness.secrets.get_ssh(id).unwrap().map(|_| ()), None);
    assert!(events.contains(&Event::ConnectionStateChanged {
        id,
        state: ConnectionState::Disconnected,
    }));
    assert_eq!(harness.connector.closes.load(Ordering::SeqCst), 1);
    let connections = listed(&events);
    assert_eq!(connections.len(), 1);
    assert!(!connections[0].password_saved && !connections[0].ssh_secret_saved);
    let counts = ImportCounts {
        replaced: 1,
        ..ImportCounts::default()
    };
    assert_eq!(
        events.last(),
        Some(&Event::ConnectionsImported {
            request: RequestId(5),
            counts
        })
    );
}

#[tokio::test]
async fn adding_leaves_the_open_connection_and_its_secrets_alone() {
    let harness = Harness::new().await;
    let id = save_with_secret(&harness, 1, "db").await;
    harness.connect(2, id, PasswordSource::Saved).await;
    let path = export(&harness, 3, vec![id]).await;
    moved_elsewhere(&path);
    let plan = read(&harness, 4, &path).await;

    let events = import(&harness, 5, (&path, &plan), vec![ImportAction::Add]).await;

    assert_eq!(harness.connector.closes.load(Ordering::SeqCst), 0);
    assert!(harness.secrets.get(id).unwrap().is_some());
    let connections = listed(&events);
    let added: Vec<_> = connections
        .iter()
        .map(|one| (one.id, one.settings.name.as_str(), one.password_saved))
        .collect();
    assert_eq!(
        added,
        [(id, "db", true), (ConnectionId(2), "db (2)", false)]
    );
}

#[tokio::test]
async fn a_newer_file_and_a_stale_plan_are_answered_as_such() {
    let harness = Harness::new().await;
    let id = save_with_secret(&harness, 1, "db").await;
    let path = export(&harness, 2, vec![id]).await;
    let plan = read(&harness, 3, &path).await;
    harness.save(4, None, "meanwhile").await;

    let stale = import(&harness, 5, (&path, &plan), vec![ImportAction::Skip]).await;
    std::fs::write(&path, "format = 2\n").unwrap();
    let newer = import(&harness, 6, (&path, &plan), vec![ImportAction::Skip]).await;

    assert!(matches!(
        stale.as_slice(),
        [Event::ConnectionsFileRead { plan: again, .. }] if again.id != plan.id
    ));
    let problem = ConnectionsFileProblem::Newer { format: 2 };
    assert_eq!(
        newer.last().map(failed_kind),
        Some(ErrorKind::ConnectionsFile(problem))
    );
}

/// Keeps secrets, and cannot delete one.
#[derive(Default)]
struct StuckSecretStore(InMemorySecretStore);

impl SecretStore for StuckSecretStore {
    fn get(&self, id: ConnectionId) -> Result<Option<SecretString>, crate::CoreError> {
        self.0.get(id)
    }

    fn set(&self, id: ConnectionId, password: &SecretString) -> Result<(), crate::CoreError> {
        self.0.set(id, password)
    }

    fn delete(&self, _id: ConnectionId) -> Result<(), crate::CoreError> {
        Err(crate::CoreError::SecretStore("locked".into()))
    }

    fn get_ssh(&self, id: ConnectionId) -> Result<Option<SecretString>, crate::CoreError> {
        self.0.get_ssh(id)
    }

    fn set_ssh(&self, id: ConnectionId, secret: &SecretString) -> Result<(), crate::CoreError> {
        self.0.set_ssh(id, secret)
    }

    fn delete_ssh(&self, id: ConnectionId) -> Result<(), crate::CoreError> {
        self.0.delete_ssh(id)
    }
}

#[tokio::test]
async fn a_keychain_that_cannot_delete_stops_the_replacement() {
    let directory = tempfile::tempdir().unwrap();
    let secrets = Arc::new(StuckSecretStore::default());
    let harness = Harness::start_over(
        directory.path().join("config.toml"),
        Arc::new(InMemorySecretStore::default()),
        secrets.clone(),
        Arc::new(ScriptedConnector::default()),
        1024,
    )
    .await;
    let id = save_with_secret(&harness, 1, "db").await;
    let path = export(&harness, 2, vec![id]).await;
    moved_elsewhere(&path);
    let plan = read(&harness, 3, &path).await;
    let config = std::fs::read_to_string(&harness.config_path).unwrap();

    let events = import(&harness, 4, (&path, &plan), vec![ImportAction::Replace]).await;

    assert_eq!(events.last().map(failed_kind), Some(ErrorKind::SecretStore));
    assert_eq!(
        std::fs::read_to_string(&harness.config_path).unwrap(),
        config
    );
    // @NOTE: the one that could be deleted is gone, so that as little as possible is left.
    assert!(secrets.get_ssh(id).unwrap().is_none());
}
