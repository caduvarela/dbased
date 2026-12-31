//! File endpoints (docs/PROJECT.md 12.2).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, Endpoint, ErrorKind, Event, ExecuteTarget,
    ExecutionStatus, FileEndpoint, PasswordSource, PasswordUpdate, RequestId, ServerEndpoint,
    ServerKind, TabId, TlsMode,
};
use secrecy::SecretString;

use super::test_support::{Harness, ScriptedConnector, settings};
use super::{
    ConnectionChange, ConnectionStore, InMemorySecretStore, SecretStore, StoredConnection,
};
use crate::CoreError;

pub(super) fn file_settings(path: impl Into<PathBuf>) -> ConnectionSettings {
    ConnectionSettings {
        name: "local file".to_owned(),
        endpoint: Endpoint::File(FileEndpoint {
            path: path.into(),
            read_only: false,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
    }
}

fn store_with(text: &str) -> (tempfile::TempDir, ConnectionStore) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    // @NOTE: no text means no file; an empty one is damage.
    if !text.is_empty() {
        std::fs::write(&path, text).unwrap();
    }
    (directory, ConnectionStore::new(path))
}

fn save_to_file(
    store: &ConnectionStore,
    id: Option<ConnectionId>,
    settings: ConnectionSettings,
    password_saved: bool,
) {
    let change = ConnectionChange {
        id,
        settings,
        password_saved,
        folder: None,
        highest_known_id: 0,
    };
    store.save_connection(&change, |_| Ok(())).unwrap();
}

// @NOTE: a leading double slash is absolute on Windows too (a UNC path).
#[test]
fn both_endpoints_survive_a_round_trip_through_the_config_file() {
    let (_directory, store) = store_with("");
    let mut read_only = file_settings("//nas/data/archive file.sqlite");
    read_only.endpoint = Endpoint::File(FileEndpoint {
        path: "//nas/data/archive file.sqlite".into(),
        read_only: true,
    });
    let wanted = [
        (settings("server"), true),
        (file_settings("//nas/data/shop.sqlite"), false),
        (read_only, false),
    ];

    for (settings, password_saved) in &wanted {
        save_to_file(&store, None, settings.clone(), *password_saved);
    }

    let loaded: Vec<(ConnectionSettings, bool)> = store
        .load()
        .unwrap()
        .connections
        .into_iter()
        .map(|connection| (connection.settings, connection.password_saved))
        .collect();
    assert_eq!(loaded, wanted);
    let text = std::fs::read_to_string(store.path()).unwrap();
    let document: toml::Table = text.parse().unwrap();
    let file = document["connections"][1].as_table().unwrap();
    let mut keys: Vec<&str> = file.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["id", "kind", "name", "password_saved", "path", "read_only"]
    );
    assert_eq!(file["kind"].as_str(), Some("sqlite"));
}

const OLD_FORMAT: &str = r#"
[[connections]]
id = 4
name = "Staging"
kind = "mysql"
host = "db.example"
port = 3307
user = "root"
database = "shop"
tls = "prefer"
password_saved = true
"#;

#[test]
fn a_file_written_before_sqlite_loads_and_saves_unchanged() {
    let (_directory, store) = store_with(OLD_FORMAT);

    let loaded = store.load().unwrap().connections;

    let expected = StoredConnection {
        id: ConnectionId(4),
        settings: ConnectionSettings::new(
            "Staging",
            Endpoint::Server(ServerEndpoint {
                kind: ServerKind::MySql,
                host: "db.example".to_owned(),
                port: 3307,
                user: "root".to_owned(),
                database: "shop".to_owned(),
                tls: TlsMode::Prefer,
            }),
        ),
        password_saved: true,
        folder: None,
        has_tunnel: false,
    };
    assert_eq!(loaded, vec![expected.clone()]);
    save_to_file(&store, Some(expected.id), expected.settings, true);
    let rewritten = std::fs::read_to_string(store.path()).unwrap();
    assert_eq!(rewritten, OLD_FORMAT);
}

#[test]
fn a_sqlite_record_defaults_to_writable_and_never_has_a_password() {
    let (_directory, store) = store_with(
        "[[connections]]\nid = 1\nname = \"db\"\nkind = \"sqlite\"\npath = \"//nas/data/a.db\"\npassword_saved = true\n",
    );

    let loaded = store.load().unwrap().connections;

    assert!(!loaded[0].password_saved);
    assert_eq!(
        loaded[0].settings.endpoint,
        Endpoint::File(FileEndpoint {
            path: "//nas/data/a.db".into(),
            read_only: false,
        })
    );
}

#[test]
fn a_record_missing_a_field_of_its_kind_is_a_storage_error() {
    let cases = [
        ("kind = \"sqlite\"", "path"),
        (
            "kind = \"postgres\"\nport = 1\nuser = \"u\"\ndatabase = \"d\"\ntls = \"require\"",
            "host",
        ),
        (
            "kind = \"mysql\"\nhost = \"h\"\nport = 1\nuser = \"u\"\ndatabase = \"d\"",
            "tls",
        ),
    ];
    for (fields, missing) in cases {
        let (_directory, store) = store_with(&format!(
            "[[connections]]\nid = 1\nname = \"db\"\n{fields}\n"
        ));

        let Err(CoreError::Storage(message)) = store.load() else {
            panic!("a record without `{missing}` must not load");
        };

        assert!(message.contains(&format!("`{missing}`")), "{message}");
    }
}

/// Counts every call; a file endpoint must cause none.
#[derive(Default)]
struct CountingSecretStore {
    calls: AtomicUsize,
}

impl SecretStore for CountingSecretStore {
    fn get(&self, _id: ConnectionId) -> Result<Option<SecretString>, CoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(None)
    }

    fn set(&self, _id: ConnectionId, _password: &SecretString) -> Result<(), CoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn delete(&self, _id: ConnectionId) -> Result<(), CoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

async fn counting_harness(config: &str) -> (Harness, Arc<CountingSecretStore>, tempfile::TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    if !config.is_empty() {
        std::fs::write(&path, config).unwrap();
    }
    let counting = Arc::new(CountingSecretStore::default());
    let harness = Harness::start_over(
        path,
        Arc::new(InMemorySecretStore::default()),
        counting.clone(),
        Arc::new(ScriptedConnector::default()),
        1024,
    )
    .await;
    (harness, counting, directory)
}

async fn save(
    harness: &Harness,
    request: u64,
    id: Option<ConnectionId>,
    settings: ConnectionSettings,
    password: PasswordUpdate,
) -> Event {
    let command = Command::SaveConnection {
        request: RequestId(request),
        id,
        settings,
        password,
        folder: None,
    };
    let events = harness.request(command, RequestId(request)).await;
    events.into_iter().last().unwrap()
}

fn saved_id(event: &Event) -> ConnectionId {
    match event {
        Event::ConnectionSaved { id, .. } => *id,
        other => panic!("expected ConnectionSaved, got {other:?}"),
    }
}

async fn test_connection(
    harness: &Harness,
    request: u64,
    id: Option<ConnectionId>,
    settings: ConnectionSettings,
) -> Event {
    let command = Command::TestConnection {
        request: RequestId(request),
        id,
        settings,
        password: PasswordSource::Saved,
    };
    let events = harness.request(command, RequestId(request)).await;
    events.into_iter().last().unwrap()
}

fn assert_completed(event: &Event) {
    assert!(
        matches!(event, Event::RequestCompleted { .. }),
        "expected RequestCompleted, got {event:?}"
    );
}

fn assert_configuration_error(event: &Event) {
    let Event::RequestFailed { error, .. } = event else {
        panic!("expected RequestFailed, got {event:?}");
    };
    assert_eq!(error.kind, ErrorKind::Configuration, "{}", error.message);
}

#[tokio::test]
async fn a_file_connection_never_touches_the_secret_store() {
    let (harness, secrets, _directory) = counting_harness("").await;
    let settings = file_settings("//nas/data/shop.sqlite");
    let id = saved_id(&save(&harness, 1, None, settings.clone(), PasswordUpdate::Keep).await);
    save(
        &harness,
        2,
        Some(id),
        settings.clone(),
        PasswordUpdate::Forget,
    )
    .await;

    assert_completed(&test_connection(&harness, 3, Some(id), settings.clone()).await);
    assert_completed(&test_connection(&harness, 4, None, settings).await);
    assert_completed(&harness.connect(5, id, PasswordSource::Saved).await);
    let disconnect = Command::Disconnect {
        request: RequestId(6),
        id,
    };
    harness.request(disconnect, RequestId(6)).await;

    // @NOTE: running in a disconnected tab connects on its own (11.2).
    let tab = TabId(1);
    harness
        .send(Command::OpenTab {
            tab,
            connection: id,
        })
        .await;
    let execute = Command::Execute {
        request: RequestId(7),
        tab,
        script: "rows 1".into(),
        target: ExecuteTarget::All,
        confirmed: false,
    };
    let executed = harness.request(execute, RequestId(7)).await;
    assert!(matches!(
        executed.last(),
        Some(Event::ExecutionFinished {
            status: ExecutionStatus::Completed,
            ..
        })
    ));
    let delete = Command::DeleteConnection {
        request: RequestId(8),
        id,
    };
    assert_completed(harness.request(delete, RequestId(8)).await.last().unwrap());

    assert_eq!(secrets.calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        *harness.connector.passwords_given.lock().unwrap(),
        [false; 4]
    );
    harness.shut_down().await;
}

#[tokio::test]
async fn saving_a_password_for_a_file_is_a_configuration_error() {
    let (harness, secrets, _directory) = counting_harness("").await;
    let settings = file_settings("//nas/data/shop.sqlite");
    let password = || PasswordUpdate::Save(SecretString::from("hunter2"));

    assert_configuration_error(&save(&harness, 1, None, settings.clone(), password()).await);
    let id = saved_id(&save(&harness, 2, None, settings.clone(), PasswordUpdate::Keep).await);
    assert_configuration_error(&save(&harness, 3, Some(id), settings, password()).await);

    assert_eq!(secrets.calls.load(Ordering::SeqCst), 0);
    harness.shut_down().await;
}

#[tokio::test]
async fn turning_a_server_connection_into_a_file_drops_its_secret() {
    let harness = Harness::new().await;
    let password = PasswordUpdate::Save(SecretString::from("hunter2"));
    let id = saved_id(&save(&harness, 1, None, settings("db"), password).await);

    let file = file_settings("//nas/data/shop.sqlite");
    let request = Command::SaveConnection {
        request: RequestId(2),
        id: Some(id),
        settings: file,
        password: PasswordUpdate::Keep,
        folder: None,
    };
    let events = harness.request(request, RequestId(2)).await;

    assert!(matches!(
        &events[0],
        Event::ConnectionsChanged { connections, .. } if !connections[0].password_saved
    ));
    assert!(harness.secrets.get(id).unwrap().is_none());
    harness.shut_down().await;
}

const INVALID_PATHS: [&str; 5] = [
    "",
    ":memory:",
    "file:/data/shop.sqlite",
    "data/shop.sqlite",
    "~/shop.sqlite",
];

// @NOTE: building a path that is not UTF-8 is platform specific.
#[cfg(unix)]
fn non_utf8_path() -> PathBuf {
    use std::os::unix::ffi::OsStringExt as _;

    PathBuf::from(std::ffi::OsString::from_vec(
        b"//nas/data/\xff.sqlite".to_vec(),
    ))
}

// @NOTE: Windows paths are UTF-16, so an unpaired surrogate is what has no UTF-8 form.
#[cfg(windows)]
fn non_utf8_path() -> PathBuf {
    use std::os::windows::ffi::OsStringExt as _;

    let mut units: Vec<u16> = "//nas/data/".encode_utf16().collect();
    units.push(0xD800);
    PathBuf::from(std::ffi::OsString::from_wide(&units))
}

#[tokio::test]
async fn an_invalid_path_cannot_be_saved_or_tested() {
    let (harness, secrets, _directory) = counting_harness("").await;
    let paths = INVALID_PATHS
        .into_iter()
        .map(PathBuf::from)
        .chain([non_utf8_path()]);
    let mut request = 0;
    for path in paths {
        let settings = file_settings(path);
        request += 2;
        let saved = save(
            &harness,
            request,
            None,
            settings.clone(),
            PasswordUpdate::Keep,
        )
        .await;
        assert_configuration_error(&saved);
        assert_configuration_error(&test_connection(&harness, request + 1, None, settings).await);
    }

    assert_eq!(harness.connector.connects.load(Ordering::SeqCst), 0);
    assert_eq!(secrets.calls.load(Ordering::SeqCst), 0);
    harness.shut_down().await;
}

#[tokio::test]
async fn an_invalid_path_in_the_config_file_fails_at_connect() {
    let config: String = INVALID_PATHS
        .iter()
        .zip(1..)
        .map(|(path, id)| {
            format!(
                "[[connections]]\nid = {id}\nname = \"db\"\nkind = \"sqlite\"\npath = \"{path}\"\n"
            )
        })
        .collect();
    let (harness, secrets, _directory) = counting_harness(&config).await;

    for (_, id) in INVALID_PATHS.iter().zip(1..) {
        let connected = harness
            .connect(id, ConnectionId(id), PasswordSource::Saved)
            .await;
        assert_configuration_error(&connected);
    }

    assert_eq!(harness.connector.connects.load(Ordering::SeqCst), 0);
    assert_eq!(secrets.calls.load(Ordering::SeqCst), 0);
    harness.shut_down().await;
}

/// As 0.3 writes it (docs/PROJECT.md 12.2).
const TUNNELLED: &str = r#"[[connections]]
id = 7
name = "Behind a bastion"
kind = "postgres"
host = "10.0.0.5"
port = 5432
user = "app"
database = "shop"
tls = "prefer"
password_saved = true

[connections.ssh]
host = "bastion"
login = "keys"
"#;

#[tokio::test]
async fn a_connection_with_a_tunnel_of_a_newer_version_never_connects_directly() {
    let (harness, secrets, directory) = counting_harness(TUNNELLED).await;
    let id = ConnectionId(7);
    let refused = |event: &Event| {
        let Event::RequestFailed { error, .. } = event else {
            panic!("expected RequestFailed, got {event:?}");
        };
        assert_eq!(error.kind, ErrorKind::NeedsNewerVersion);
    };

    refused(&harness.connect(1, id, PasswordSource::Saved).await);
    let edited = harness.initial[0].settings.clone();
    refused(&test_connection(&harness, 2, Some(id), edited.clone()).await);

    let mut renamed = edited;
    renamed.name = "Renamed".to_owned();
    save(&harness, 3, Some(id), renamed, PasswordUpdate::Keep).await;
    refused(&harness.connect(4, id, PasswordSource::Saved).await);

    assert_eq!(harness.connector.connects.load(Ordering::SeqCst), 0);
    assert_eq!(secrets.calls.load(Ordering::SeqCst), 0);
    let text = std::fs::read_to_string(directory.path().join("config.toml")).unwrap();
    assert!(
        text.contains("[connections.ssh]\nhost = \"bastion\""),
        "{text}"
    );
    harness.shut_down().await;
}
