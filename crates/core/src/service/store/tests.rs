use dbased_commands::{
    ConnectionId, ConnectionSettings, Endpoint, Environment, EnvironmentColor, FileEndpoint,
    FolderId, SettingValue, SettingsTable,
};

use super::{ConnectionChange, ConnectionStore, Snapshot};
use crate::CoreError;

/// A hand-edited file with comments and keys this version does not know.
const COMMENTED: &str = r#"# my databases

[general]
language = "en" # keep

# the shop
[[connections]]
id = 1
name = "Shop"
kind = "sqlite"
path = "//nas/shop.sqlite"
future_key = "kept" # about the future

# the archive
[[connections]]
id = 2
name = "Archive"
kind = "sqlite"
path = "//nas/archive.sqlite"

[mine]
anything = 1
"#;

const COMMENTS: [&str; 6] = [
    "# my databases",
    "# keep",
    "# the shop",
    "future_key = \"kept\" # about the future",
    "[mine]",
    "anything = 1",
];

fn store_with(text: &str) -> (tempfile::TempDir, ConnectionStore) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    // @NOTE: no text means no file; an empty one is damage.
    if !text.is_empty() {
        std::fs::write(&path, text).unwrap();
    }
    (directory, ConnectionStore::new(path))
}

fn text(store: &ConnectionStore) -> String {
    std::fs::read_to_string(store.path()).unwrap()
}

fn assert_comments_kept(store: &ConnectionStore) {
    let text = text(store);
    for wanted in COMMENTS {
        assert!(text.contains(wanted), "lost `{wanted}`:\n{text}");
    }
}

fn file_settings(name: &str) -> ConnectionSettings {
    ConnectionSettings::new(
        name,
        Endpoint::File(FileEndpoint {
            path: "//nas/shop.sqlite".into(),
        }),
    )
}

fn change(id: Option<u64>, settings: ConnectionSettings) -> ConnectionChange {
    ConnectionChange {
        id: id.map(ConnectionId),
        settings,
        password_saved: false,
        ssh_secret_saved: false,
        folder: None,
        highest_known_id: 0,
    }
}

fn save(store: &ConnectionStore, change: &ConnectionChange) -> ConnectionId {
    store.save_connection(change, |_| Ok(())).unwrap().0
}

fn names(snapshot: &Snapshot) -> Vec<(&str, Option<u64>)> {
    snapshot
        .connections
        .iter()
        .map(|connection| {
            let folder = connection.folder.map(|id| id.0);
            (connection.settings.name.as_str(), folder)
        })
        .collect()
}

#[test]
fn every_change_keeps_comments_and_unknown_keys() {
    let (_directory, store) = store_with(COMMENTED);

    save(&store, &change(Some(1), file_settings("Shop 2")));
    let new = save(&store, &change(None, file_settings("New")));
    store.save_folder(None, "Client").unwrap();
    store
        .move_connection(ConnectionId(2), Some(FolderId(1)), None)
        .unwrap();
    store
        .move_connection(new, None, Some(ConnectionId(1)))
        .unwrap();
    store.save_folder(None, "Other").unwrap();
    store.move_folder(FolderId(2), Some(FolderId(1))).unwrap();
    store.delete_folder(FolderId(1)).unwrap();
    store
        .save_setting(
            SettingsTable::Appearance,
            "theme",
            SettingValue::Text("light".into()),
        )
        .unwrap();
    store.set_session_restore(false).unwrap();
    store.delete_connection(new).unwrap();

    assert_comments_kept(&store);
    assert!(text(&store).contains("# the archive"), "{}", text(&store));
    let snapshot = store.load().unwrap();
    assert_eq!(names(&snapshot), [("Shop 2", None), ("Archive", None)]);
}

#[test]
fn deleting_the_first_connection_keeps_the_heading_of_the_file() {
    let (_directory, store) = store_with(
        "# heading\n\n# about one\n[[connections]]\nid = 1\nname = \"One\"\nkind = \"sqlite\"\n\
         path = \"//nas/one\"\n",
    );

    store.delete_connection(ConnectionId(1)).unwrap();

    assert!(text(&store).contains("# heading"), "{}", text(&store));
    assert!(!text(&store).contains("about one"), "{}", text(&store));
}

#[test]
fn a_hand_edit_after_loading_survives_later_changes() {
    let (_directory, store) = store_with(COMMENTED);
    store.load().unwrap();
    let edited = text(&store).replace("name = \"Archive\"", "name = \"Old\" # by hand");
    std::fs::write(store.path(), edited).unwrap();

    save(&store, &change(Some(1), file_settings("Shop 2")));
    store
        .save_setting(
            SettingsTable::General,
            "language",
            SettingValue::Text("pt-BR".into()),
        )
        .unwrap();

    let text = text(&store);
    assert!(text.contains("name = \"Old\" # by hand"), "{text}");
    assert!(text.contains("language = \"pt-BR\" # keep"), "{text}");
}

#[test]
fn two_stores_saving_in_turn_keep_both_changes() {
    let (_directory, first) = store_with("");
    let second = ConnectionStore::new(first.path());

    let one = save(&first, &change(None, file_settings("one")));
    let two = save(&second, &change(None, file_settings("two")));
    second.save_folder(None, "A").unwrap();
    first.save_folder(None, "B").unwrap();

    assert_ne!(one, two);
    let snapshot = first.load().unwrap();
    assert_eq!(names(&snapshot), [("one", None), ("two", None)]);
    assert_eq!(snapshot.folders.len(), 2);
}

#[test]
fn two_threads_saving_at_once_lose_nothing() {
    let (_directory, store) = store_with("");
    let threads: Vec<_> = (0..8)
        .map(|number| {
            let store = store.clone();
            std::thread::spawn(move || {
                save(&store, &change(None, file_settings(&number.to_string())));
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }

    assert_eq!(store.load().unwrap().connections.len(), 8);
}

#[test]
fn an_invalid_file_is_never_overwritten() {
    for invalid in [
        "[[connections]\nid = ",
        "[[connections]]\nid = 1\nname = \"no kind\"\n",
    ] {
        let (_directory, store) = store_with(invalid);

        let failed: [Result<(), CoreError>; 3] = [
            store
                .save_connection(&change(None, file_settings("x")), |_| Ok(()))
                .map(|_| ()),
            store.delete_connection(ConnectionId(1)).map(|_| ()),
            store.save_folder(None, "A").map(|_| ()),
        ];

        assert!(failed.iter().all(Result::is_err));
        assert_eq!(text(&store), invalid);
    }
}

#[test]
fn a_secret_that_cannot_be_written_leaves_the_file_alone() {
    let (_directory, store) = store_with(COMMENTED);

    let saved = store.save_connection(&change(None, file_settings("x")), |_| {
        Err(CoreError::SecretStore("locked".into()))
    });

    assert!(saved.is_err());
    assert_eq!(text(&store), COMMENTED);
}

#[test]
fn an_old_file_loads_unchanged_and_in_the_order_of_the_ids() {
    let old = "connections = [ { id = 2, name = \"b\", kind = \"sqlite\", path = \"//nas/b\" }, \
               { id = 1, name = \"a\", kind = \"sqlite\", path = \"//nas/a\" } ]\n";
    let (_directory, store) = store_with(old);

    let snapshot = store.load().unwrap();

    assert_eq!(names(&snapshot), [("a", None), ("b", None)]);
    let first = &snapshot.connections[0].settings;
    assert_eq!(
        (first.environment.clone(), first.confirm_writes),
        (None, false)
    );
    assert_eq!(text(&store), old);
    store
        .move_connection(ConnectionId(2), None, Some(ConnectionId(1)))
        .unwrap();
    assert_eq!(names(&store.load().unwrap()), [("b", None), ("a", None)]);
}

#[test]
fn an_empty_list_written_by_an_earlier_version_takes_new_entries() {
    let (_directory, store) = store_with("# kept\nconnections = []\n");

    save(&store, &change(None, file_settings("x")));

    assert_eq!(store.load().unwrap().connections.len(), 1);
}

#[test]
fn a_new_connection_goes_last_among_numbered_siblings() {
    let (_directory, store) = store_with("");
    let a = save(&store, &change(None, file_settings("a")));
    save(&store, &change(None, file_settings("b")));
    store.move_connection(a, None, None).unwrap();

    save(&store, &change(None, file_settings("c")));

    let snapshot = store.load().unwrap();
    assert_eq!(names(&snapshot), [("b", None), ("a", None), ("c", None)]);
}

#[test]
fn a_new_connection_can_be_created_inside_a_folder() {
    let (_directory, store) = store_with("");
    store.save_folder(None, "F").unwrap();
    let mut wanted = change(None, file_settings("inside"));
    wanted.folder = Some(FolderId(1));
    save(&store, &change(None, file_settings("root")));

    save(&store, &wanted);

    let snapshot = store.load().unwrap();
    assert_eq!(names(&snapshot), [("inside", Some(1)), ("root", None)]);
    wanted.folder = Some(FolderId(9));
    assert!(store.save_connection(&wanted, |_| Ok(())).is_err());
    assert_eq!(store.load().unwrap(), snapshot);
}

#[test]
fn a_reference_to_a_missing_folder_is_the_root_and_is_not_adopted() {
    let (_directory, store) = store_with(
        "[[connections]]\nid = 1\nname = \"a\"\nkind = \"sqlite\"\npath = \"//nas/a\"\n\
         folder = 4\n",
    );

    assert_eq!(names(&store.load().unwrap()), [("a", None)]);
    let snapshot = store.save_folder(None, "New").unwrap();

    assert_eq!(snapshot.folders[0].id, FolderId(5));
    assert_eq!(names(&snapshot), [("a", None)]);
}

#[test]
fn folder_names_and_ids_are_checked() {
    let (_directory, store) = store_with("");
    store.save_folder(None, "Client").unwrap();
    let before = text(&store);

    let refused = [
        store.save_folder(None, "client"),
        store.save_folder(None, "  "),
        store.save_folder(Some(FolderId(9)), "x"),
        store.delete_folder(FolderId(9)),
        store.move_folder(FolderId(1), Some(FolderId(9))),
        store.move_connection(ConnectionId(9), None, None),
    ];

    for result in refused {
        assert!(
            matches!(result, Err(CoreError::Configuration(_))),
            "{result:?}"
        );
    }
    assert_eq!(text(&store), before);
}

fn environment_of(store: &ConnectionStore) -> (Option<Environment>, bool) {
    let settings = store.load().unwrap().connections[0].settings.clone();
    (settings.environment, settings.confirm_writes)
}

fn record(extra: &str) -> String {
    format!("[[connections]]\nid = 1\nname = \"a\"\nkind = \"sqlite\"\npath = \"//nas/a\"\n{extra}")
}

fn gray(name: &str) -> Option<Environment> {
    Some(Environment::Custom {
        name: name.to_owned(),
        color: EnvironmentColor::Gray,
    })
}

#[test]
fn environments_are_read_towards_safety() {
    let cases = [
        ("", None, false),
        (
            "environment = \"development\"",
            Some(Environment::Development),
            false,
        ),
        (
            "environment = \"staging\"",
            Some(Environment::Staging),
            false,
        ),
        (
            "environment = \"production\"",
            Some(Environment::Production),
            true,
        ),
        (
            "environment = \"production\"\nconfirm_writes = false",
            Some(Environment::Production),
            false,
        ),
        ("environment = \"prod\"", gray("prod"), true),
        ("environment = 3", gray("3"), true),
        (
            "environment = { name = \"QA\", color = \"pink\" }",
            gray("QA"),
            false,
        ),
        (
            "environment = { name = \"QA\", color = \"purple\" }",
            Some(Environment::Custom {
                name: "QA".into(),
                color: EnvironmentColor::Purple,
            }),
            false,
        ),
        ("confirm_writes = \"no\"", None, true),
    ];

    for (extra, environment, confirms) in cases {
        let (_directory, store) = store_with(&record(extra));
        assert_eq!(environment_of(&store), (environment, confirms), "{extra}");
    }
}

#[test]
fn an_environment_survives_a_save_and_only_an_unusual_choice_is_written() {
    let qa = Environment::Custom {
        name: "QA".into(),
        color: EnvironmentColor::Teal,
    };
    let cases = [
        (Some(Environment::Production), true, None),
        (
            Some(Environment::Production),
            false,
            Some("confirm_writes = false"),
        ),
        (Some(Environment::Staging), false, None),
        (Some(qa), true, Some("confirm_writes = true")),
        (None, false, None),
    ];
    let (_directory, store) = store_with(&record(""));

    for (environment, confirms, written) in cases {
        let mut settings = file_settings("a");
        settings.environment = environment.clone();
        settings.confirm_writes = confirms;
        save(&store, &change(Some(1), settings));

        assert_eq!(environment_of(&store), (environment, confirms));
        let text = text(&store);
        match written {
            Some(line) => assert!(text.contains(line), "{text}"),
            None => assert!(!text.contains("confirm_writes"), "{text}"),
        }
    }
}

/// An older version reads `read_only` in every record, so the file stays readable to it.
#[test]
fn read_only_is_saved_in_the_record_of_any_connection() {
    let server = "[[connections]]\nid = 1\nname = \"a\"\nkind = \"postgres\"\nhost = \"h\"\n\
                  port = 5432\nuser = \"u\"\ndatabase = \"d\"\ntls = \"require\"\n";
    let (_directory, store) = store_with(server);
    let mut settings = store.load().unwrap().connections[0].settings.clone();
    assert!(!settings.read_only);

    for wanted in [true, false] {
        settings.read_only = wanted;
        save(&store, &change(Some(1), settings.clone()));

        let loaded = store.load().unwrap().connections[0].settings.clone();
        assert_eq!(loaded.read_only, wanted);
        assert_eq!(text(&store).contains("read_only = true"), wanted);
        assert!(!text(&store).contains("read_only = false"));
    }
}

#[test]
fn a_read_only_value_that_is_not_understood_protects() {
    let (_directory, store) = store_with(&record("read_only = \"yes\"\n"));

    assert!(store.load().unwrap().connections[0].settings.read_only);
}

#[test]
fn saving_keeps_a_hand_typed_environment_and_can_stop_it_from_asking() {
    let (_directory, store) = store_with(&record("environment = \"prod\" # typo\n"));
    let mut settings = store.load().unwrap().connections[0].settings.clone();

    save(&store, &change(Some(1), settings.clone()));
    assert!(text(&store).contains("environment = \"prod\" # typo"));
    assert_eq!(environment_of(&store), (gray("prod"), true));

    settings.confirm_writes = false;
    save(&store, &change(Some(1), settings));
    assert_eq!(environment_of(&store), (gray("prod"), false));
}

#[test]
fn a_setting_cannot_replace_something_that_is_not_a_table() {
    let (_directory, store) = store_with("appearance = 3\n");

    let saved = store.save_setting(
        SettingsTable::Appearance,
        "theme",
        SettingValue::Boolean(true),
    );

    assert!(saved.is_err());
    assert_eq!(text(&store), "appearance = 3\n");
}

#[test]
fn the_session_is_restored_unless_the_file_says_not() {
    let (_directory, store) = store_with("");
    assert!(store.restores_session());

    store.set_session_restore(false).unwrap();

    assert!(!store.restores_session());
    assert!(text(&store).contains("[session]\nrestore = false"));
}

#[test]
fn history_is_kept_unless_the_file_says_not() {
    let (_directory, store) = store_with("");
    assert_eq!(store.keeps_history(), Some(true));

    store.set_history_keep(false).unwrap();

    assert_eq!(store.keeps_history(), Some(false));
    assert!(text(&store).contains("[history]\nkeep = false"));
    std::fs::write(store.path(), "not = = toml").unwrap();
    assert_eq!(store.keeps_history(), None);
}

#[test]
fn the_old_theme_file_moves_into_the_config() {
    let (directory, store) = store_with("# kept\n");
    let legacy = directory.path().join("theme");
    std::fs::write(&legacy, "light\n").unwrap();

    store.migrate_theme().unwrap();

    assert!(!legacy.exists());
    assert!(text(&store).contains("theme = \"light\""));
}

#[test]
fn the_old_theme_file_stays_when_the_config_cannot_take_it() {
    for config in ["[", "[appearance]\ntheme = \"dark\"\n"] {
        let (directory, store) = store_with(config);
        let legacy = directory.path().join("theme");
        std::fs::write(&legacy, "light").unwrap();

        store.migrate_theme().ok();

        assert!(legacy.exists());
        assert_eq!(text(&store), config);
    }
}

#[test]
fn an_unchanged_file_is_not_rewritten() {
    let (_directory, store) = store_with(&record("password_saved = false\nread_only = false\n"));
    let written = std::fs::metadata(store.path()).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));

    save(
        &store,
        &change(Some(1), {
            let mut settings = store.load().unwrap().connections[0].settings.clone();
            settings.name = "a".into();
            settings
        }),
    );

    let now = std::fs::metadata(store.path()).unwrap().modified().unwrap();
    assert_eq!(now, written);
}

#[cfg(unix)]
#[test]
fn saving_keeps_the_permissions_and_follows_a_link() {
    use std::os::unix::fs::PermissionsExt as _;

    let (directory, real) = store_with("# mine\n");
    std::fs::set_permissions(real.path(), std::fs::Permissions::from_mode(0o600)).unwrap();
    let link = directory.path().join("link.toml");
    std::os::unix::fs::symlink(real.path(), &link).unwrap();
    let store = ConnectionStore::new(link.clone());

    store.set_session_restore(false).unwrap();

    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    let mode = std::fs::metadata(real.path()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn an_empty_file_is_damage_and_is_left_alone() {
    let (_directory, store) = store_with("");
    std::fs::write(store.path(), "").unwrap();

    assert!(matches!(store.load(), Err(CoreError::Storage(_))));
    let saved = store.save_connection(&change(None, file_settings("x")), |_| Ok(()));
    assert!(saved.is_err());
    assert!(store.save_folder(None, "A").is_err());
    assert_eq!(text(&store), "");
}

#[test]
fn removing_everything_never_leaves_an_empty_file() {
    let (_directory, store) = store_with("[[folders]]\nid = 1\nname = \"only\"\n");

    store.delete_folder(FolderId(1)).unwrap();

    assert!(!text(&store).is_empty());
    assert!(store.load().unwrap().folders.is_empty());
}

#[test]
fn a_connection_id_is_never_used_again() {
    // An earlier file has no record of the ids it gave.
    let (_directory, store) = store_with(
        "[[connections]]\nid = 4\nname = \"a\"\nkind = \"sqlite\"\npath = \"//nas/a\"\n",
    );

    store.delete_connection(ConnectionId(4)).unwrap();
    let next = save(&store, &change(None, file_settings("b")));
    store.delete_connection(next).unwrap();
    let after = save(&store, &change(None, file_settings("c")));

    assert_eq!((next, after), (ConnectionId(5), ConnectionId(6)));
}
