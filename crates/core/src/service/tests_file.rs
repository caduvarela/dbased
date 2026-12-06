//! File endpoints (docs/PROJECT.md 12.2).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use dbased_commands::{
    ConnectionId, ConnectionSettings, Endpoint, FileEndpoint, ServerEndpoint, ServerKind, TlsMode,
};

use super::tests::settings;
use super::{ConnectionStore, StoredConnection};
use crate::CoreError;

pub(super) fn file_settings(path: impl Into<PathBuf>) -> ConnectionSettings {
    ConnectionSettings {
        name: "local file".to_owned(),
        endpoint: Endpoint::File(FileEndpoint {
            path: path.into(),
            read_only: false,
        }),
    }
}

fn store_with(text: &str) -> (tempfile::TempDir, ConnectionStore) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    std::fs::write(&path, text).unwrap();
    (directory, ConnectionStore::new(path))
}

#[test]
fn both_endpoints_survive_a_round_trip_through_the_config_file() {
    let (_directory, store) = store_with("");
    let mut read_only = file_settings("/data/archive file.sqlite");
    read_only.endpoint = Endpoint::File(FileEndpoint {
        path: "/data/archive file.sqlite".into(),
        read_only: true,
    });
    let connections = vec![
        StoredConnection {
            id: ConnectionId(1),
            settings: settings("server"),
            password_saved: true,
        },
        StoredConnection {
            id: ConnectionId(2),
            settings: file_settings("/data/shop.sqlite"),
            password_saved: false,
        },
        StoredConnection {
            id: ConnectionId(3),
            settings: read_only,
            password_saved: false,
        },
    ];

    store.save(&connections).unwrap();

    assert_eq!(store.load().unwrap(), connections);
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

    let loaded = store.load().unwrap();

    let expected = StoredConnection {
        id: ConnectionId(4),
        settings: ConnectionSettings {
            name: "Staging".to_owned(),
            endpoint: Endpoint::Server(ServerEndpoint {
                kind: ServerKind::MySql,
                host: "db.example".to_owned(),
                port: 3307,
                user: "root".to_owned(),
                database: "shop".to_owned(),
                tls: TlsMode::Prefer,
            }),
        },
        password_saved: true,
    };
    assert_eq!(loaded, vec![expected]);
    store.save(&loaded).unwrap();
    let rewritten: toml::Table = std::fs::read_to_string(store.path())
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(rewritten, OLD_FORMAT.parse::<toml::Table>().unwrap());
}

#[test]
fn a_sqlite_record_defaults_to_writable_and_never_has_a_password() {
    let (_directory, store) = store_with(
        "[[connections]]\nid = 1\nname = \"db\"\nkind = \"sqlite\"\npath = \"/data/a.db\"\npassword_saved = true\n",
    );

    let loaded = store.load().unwrap();

    assert!(!loaded[0].password_saved);
    assert_eq!(
        loaded[0].settings.endpoint,
        Endpoint::File(FileEndpoint {
            path: "/data/a.db".into(),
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
