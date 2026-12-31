use std::fs;
use std::path::{Path, PathBuf};

use dbased_commands::{
    ConnectionId, MetadataNode, RestoredSession, SavedConnection, SavedEditor, SavedNode,
    SavedPanel, SavedTab, SavedTabId, SavedText, SavedWindow, SessionLayout, SessionNotice,
    StorageProblem, TableName,
};

use super::directory::SessionDirectory;
use super::{SessionStore, open};
use crate::CoreError;

fn connection() -> SavedConnection {
    SavedConnection {
        id: ConnectionId(1),
        name: "Shop".into(),
    }
}

fn editor(id: u64) -> SavedEditor {
    SavedEditor {
        parameters: Vec::new(),
        asks_parameters: true,
        id: SavedTabId(id),
        connection: Some(connection()),
        number: id,
        name: None,
        file: None,
        file_stamp: None,
        anchor: 1,
        cursor: 2,
        scroll: (0.0, 12.5),
    }
}

fn layout(ids: &[u64]) -> SessionLayout {
    SessionLayout {
        tabs: ids.iter().map(|id| SavedTab::Editor(editor(*id))).collect(),
        ..SessionLayout::default()
    }
}

fn texts(wanted: &[(u64, &str)]) -> Vec<SavedText> {
    wanted
        .iter()
        .map(|(tab, text)| SavedText {
            tab: SavedTabId(*tab),
            text: (*text).into(),
        })
        .collect()
}

fn root() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn start(root: &Path) -> (SessionStore, RestoredSession) {
    open(root, true)
}

/// One run that saves and quits.
fn run_and_quit(root: &Path, ids: &[u64], saved: &[(u64, &str)]) {
    let (mut store, _) = start(root);
    store.save(&layout(ids), &texts(saved)).unwrap();
}

/// The `(tab, text)` pairs the open tabs would show.
fn shown(session: &RestoredSession) -> Vec<(u64, String)> {
    session
        .layout
        .tabs
        .iter()
        .filter_map(|tab| match tab {
            SavedTab::Editor(editor) => Some(editor.id),
            SavedTab::Browse { .. } => None,
        })
        .map(|id| {
            let text = session.texts.iter().find(|text| text.tab == id);
            (
                id.0,
                text.map_or_else(String::new, |text| text.text.to_string()),
            )
        })
        .collect()
}

fn pairs(wanted: &[(u64, &str)]) -> Vec<(u64, String)> {
    wanted
        .iter()
        .map(|(id, text)| (*id, (*text).to_owned()))
        .collect()
}

fn file(root: &Path, relative: &str) -> PathBuf {
    root.join("1").join(relative)
}

#[test]
fn a_first_start_is_empty_and_quiet() {
    let root = root();

    let (_store, session) = start(root.path());

    assert!(session.saving);
    assert_eq!(session.layout, SessionLayout::default());
    assert!(session.texts.is_empty() && session.notices.is_empty());
}

#[test]
fn everything_saved_returns() {
    let root = root();
    let mut wanted = layout(&[1, 2]);
    wanted.tabs.push(SavedTab::Browse {
        connection: connection(),
        table: TableName {
            schema: "public".into(),
            name: "users".into(),
        },
    });
    wanted.active = Some(1);
    wanted.closed = vec![editor(3)];
    wanted.window = SavedWindow {
        bounds: Some((10.0, 20.0, 800.0, 600.0)),
        maximized: true,
    };
    wanted.explorer = SavedPanel {
        size: 240.0,
        open: false,
    };
    wanted.closed_folders = vec![dbased_commands::FolderId(4)];
    wanted.expanded = [
        MetadataNode::Connection,
        MetadataNode::Functions {
            schema: "public".into(),
        },
    ]
    .map(|node| SavedNode {
        connection: connection(),
        node,
    })
    .to_vec();
    let saved = [(1, "select 1;\r\n"), (2, "é — ñ"), (3, "closed")];
    let (mut store, _) = start(root.path());
    store.save(&wanted, &texts(&saved)).unwrap();
    drop(store);

    let (_store, session) = start(root.path());

    assert_eq!(session.layout, wanted);
    assert_eq!(session.texts, texts(&saved));
    assert!(session.notices.is_empty(), "{:?}", session.notices);
}

#[test]
fn an_unchanged_text_is_kept_and_a_dropped_tab_loses_its_file() {
    let root = root();
    let (mut store, _) = start(root.path());
    store
        .save(&layout(&[1, 2]), &texts(&[(1, "one"), (2, "two")]))
        .unwrap();

    store.save(&layout(&[2]), &[]).unwrap();
    drop(store);

    assert!(!file(root.path(), "tabs/1.sql").exists());
    assert_eq!(shown(&start(root.path()).1), pairs(&[(2, "two")]));
}

#[test]
fn a_layout_naming_a_text_never_sent_is_refused_and_the_sent_texts_are_kept() {
    let root = root();
    let (mut store, _) = start(root.path());

    let saved = store.save(&layout(&[1, 2]), &texts(&[(1, "one")]));

    assert!(matches!(saved, Err(CoreError::Internal(_))));
    drop(store);
    assert_eq!(shown(&start(root.path()).1), pairs(&[(1, "one")]));
}

#[test]
fn an_unreadable_list_is_set_aside_and_every_text_returns() {
    let root = root();
    run_and_quit(root.path(), &[1, 2], &[(1, "one"), (2, "two")]);
    fs::write(file(root.path(), "session.json"), "{ not json").unwrap();

    let (_store, session) = start(root.path());

    assert_eq!(shown(&session), pairs(&[(1, "one"), (2, "two")]));
    let Some(SessionNotice::ListUnreadable { kept_as }) = session.notices.first() else {
        panic!("{:?}", session.notices);
    };
    assert_eq!(fs::read_to_string(kept_as).unwrap(), "{ not json");
}

#[test]
fn a_newer_version_is_left_untouched_and_the_next_directory_is_used() {
    let root = root();
    run_and_quit(root.path(), &[1], &[(1, "from the future")]);
    let newer = "{\"version\": 99, \"other\": true}";
    fs::write(file(root.path(), "session.json"), newer).unwrap();

    let (mut store, session) = start(root.path());
    store.save(&layout(&[1]), &texts(&[(1, "mine")])).unwrap();

    assert!(matches!(
        session.notices.first(),
        Some(SessionNotice::LeftUntouched { .. })
    ));
    assert!(shown(&session).is_empty());
    assert_eq!(
        fs::read_to_string(file(root.path(), "session.json")).unwrap(),
        newer
    );
    let text = fs::read_to_string(file(root.path(), "tabs/1.sql")).unwrap();
    assert_eq!(text, "from the future");
    assert!(root.path().join("2").join("session.json").exists());
}

#[test]
fn a_text_that_is_not_utf8_is_kept_aside_and_opens_empty() {
    let root = root();
    run_and_quit(root.path(), &[1], &[(1, "fine")]);
    fs::write(file(root.path(), "tabs/1.sql"), [0xff, 0xfe, b'x']).unwrap();

    let (mut store, session) = start(root.path());

    assert_eq!(shown(&session), pairs(&[(1, "")]));
    let Some(SessionNotice::TextUnreadable { kept_as, .. }) = session.notices.first() else {
        panic!("{:?}", session.notices);
    };
    assert_eq!(fs::read(kept_as).unwrap(), [0xff, 0xfe, b'x']);
    // Saving afterwards neither fails nor removes the copy.
    store.save(&layout(&[1]), &[]).unwrap();
    store.save(&layout(&[]), &[]).unwrap();
    assert!(kept_as.exists());
}

#[test]
fn a_missing_text_opens_empty_and_saving_goes_on() {
    let root = root();
    run_and_quit(root.path(), &[1], &[(1, "gone")]);
    fs::remove_file(file(root.path(), "tabs/1.sql")).unwrap();

    let (mut store, session) = start(root.path());

    assert_eq!(shown(&session), pairs(&[(1, "")]));
    assert_eq!(
        session.notices,
        [SessionNotice::TextMissing { tab: SavedTabId(1) }]
    );
    store.save(&layout(&[1]), &[]).unwrap();
}

#[test]
fn a_text_no_list_names_is_recovered() {
    let root = root();
    run_and_quit(root.path(), &[1], &[(1, "one")]);
    fs::write(file(root.path(), "tabs/7.sql"), "orphan").unwrap();
    fs::write(file(root.path(), "tabs/8.sql"), "").unwrap();

    let (_store, session) = start(root.path());

    assert_eq!(shown(&session), pairs(&[(1, "one"), (7, "orphan")]));
    assert_eq!(
        session.notices,
        [SessionNotice::Recovered { tab: SavedTabId(7) }]
    );
}

#[test]
fn a_directory_that_cannot_be_created_starts_empty_and_says_why() {
    let root = root();
    let blocked = root.path().join("file");
    fs::write(&blocked, "").unwrap();

    let (mut store, session) = start(&blocked);

    assert!(matches!(
        session.notices.first(),
        Some(SessionNotice::NotSaving { .. })
    ));
    let saved = store.save(&layout(&[]), &[]);
    assert!(matches!(saved, Err(CoreError::SessionStorage { .. })));
}

#[test]
fn two_instances_take_two_directories_and_a_quit_one_is_taken_over() {
    let root = root();
    let (mut first, _) = start(root.path());
    first.save(&layout(&[1]), &texts(&[(1, "first")])).unwrap();
    let (mut second, began) = start(root.path());
    assert!(shown(&began).is_empty());
    second
        .save(&layout(&[1]), &texts(&[(1, "second")]))
        .unwrap();
    drop(second);
    drop(first);

    let (mut store, session) = start(root.path());

    assert_eq!(shown(&session), pairs(&[(1, "first"), (2, "second")]));
    let other = root.path().join("2");
    assert!(!other.join("session.json").exists());
    assert!(!other.join("tabs").join("1.sql").exists());
    assert!(other.join("lock").exists());
    store.save(&session.layout, &[]).unwrap();
    drop(store);
    assert_eq!(shown(&start(root.path()).1), shown(&session));
}

/// A child process has a copy of every open file from its fork until its exec.
#[test]
fn a_copy_of_the_lock_in_a_child_process_does_not_keep_the_session() {
    let root = root();
    let held = SessionDirectory::claim(root.path()).unwrap().unwrap();
    let copy = held.lock_copy();

    drop(held);

    assert!(SessionDirectory::claim(root.path()).unwrap().is_some());
    drop(copy);
}

#[test]
fn a_directory_still_held_is_not_taken_over() {
    let root = root();
    let (mut first, _) = start(root.path());
    first.save(&layout(&[1]), &texts(&[(1, "first")])).unwrap();

    let (_second, session) = start(root.path());

    assert!(shown(&session).is_empty());
    assert!(file(root.path(), "tabs/1.sql").exists());
}

/// Stops a save after each of its writes, as a crash would, and reopens.
#[test]
fn a_crash_between_any_two_writes_loses_no_saved_text() {
    let before = [(1, "one"), (2, "two")];
    let changed = [(2, "two, edited"), (3, "three")];
    for writes in 0.. {
        let root = root();
        let (mut store, _) = start(root.path());
        store.save(&layout(&[1, 2]), &texts(&before)).unwrap();
        let directory = store.directory.as_mut().unwrap();
        // Tab 1 is closed for good, 2 is edited and 3 is new.
        let (steps, complete) = directory.steps(&layout(&[2, 3]), &texts(&changed)).unwrap();
        complete.unwrap();
        let total = steps.len();
        for step in steps.into_iter().take(writes) {
            directory.run(step).unwrap();
        }
        // A write cut short leaves only its temporary file.
        fs::write(file(root.path(), "tabs/2.sql.tmp"), "tw").unwrap();
        drop(store);

        let session = shown(&start(root.path()).1);

        let has = |id, wanted: &[&str]| {
            session
                .iter()
                .any(|(tab, text)| *tab == id && wanted.contains(&text.as_str()))
        };
        assert!(has(2, &["two", "two, edited"]), "{writes}: {session:?}");
        let list_written = writes > changed.len();
        assert!(list_written || has(1, &["one"]), "{writes}: {session:?}");
        assert!(writes < 2 || has(3, &["three"]), "{writes}: {session:?}");
        if writes >= total {
            break;
        }
    }
}

#[test]
fn turning_saving_off_deletes_what_nobody_holds_and_on_starts_fresh() {
    let root = root();
    let (mut held, _) = start(root.path());
    held.save(&layout(&[1]), &texts(&[(1, "held")])).unwrap();
    let (mut store, _) = start(root.path());
    store.save(&layout(&[1]), &texts(&[(1, "mine")])).unwrap();
    let mine = root.path().join("2");
    fs::write(mine.join("tabs").join("1.sql.broken"), "old").unwrap();
    fs::write(mine.join("session.broken-1.json"), "old").unwrap();

    store.set_saving(false).unwrap();

    assert!(!mine.join("session.json").exists());
    assert!(!mine.join("session.broken-1.json").exists());
    assert_eq!(fs::read_dir(mine.join("tabs")).unwrap().count(), 0);
    assert!(file(root.path(), "tabs/1.sql").exists());
    let refused = store.save(&layout(&[]), &[]);
    assert!(matches!(refused, Err(CoreError::Configuration(_))));
    store.set_saving(true).unwrap();
    store.save(&layout(&[1]), &texts(&[(1, "again")])).unwrap();
}

#[test]
fn a_setting_turned_off_in_the_file_neither_reads_nor_deletes() {
    let root = root();
    run_and_quit(root.path(), &[1], &[(1, "kept")]);

    let (mut store, session) = open(root.path(), false);

    assert!(!session.saving && session.texts.is_empty());
    assert!(file(root.path(), "tabs/1.sql").exists());
    // Turning it on again must not overwrite what was there.
    store.set_saving(true).unwrap();
    store.save(&layout(&[1]), &texts(&[(1, "new")])).unwrap();
    let text = fs::read_to_string(file(root.path(), "tabs/1.sql")).unwrap();
    assert_eq!(text, "kept");
    drop(store);
    assert_eq!(shown(&start(root.path()).1).len(), 2);
}

#[cfg(unix)]
#[test]
fn saved_files_are_readable_only_by_the_user() {
    use std::os::unix::fs::PermissionsExt as _;

    let root = root();
    run_and_quit(root.path(), &[1], &[(1, "secret")]);

    let mode = |relative: &str| {
        let metadata = fs::metadata(root.path().join(relative)).unwrap();
        metadata.permissions().mode() & 0o777
    };
    for directory in ["1", "1/tabs"] {
        assert_eq!(mode(directory), 0o700, "{directory}");
    }
    for saved in ["1/lock", "1/session.json", "1/tabs/1.sql"] {
        assert_eq!(mode(saved), 0o600, "{saved}");
    }
}

/// Every file under `root` with its bytes, to tell that nothing was touched.
fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path.clone());
                found.push((path, Vec::new()));
            } else {
                let bytes = fs::read(&path).unwrap();
                found.push((path, bytes));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn a_session_that_cannot_be_written_is_shown_and_left_as_it_is() {
    let root = root();
    run_and_quit(root.path(), &[1, 2], &[(1, "select 1"), (2, "select 2")]);
    fs::write(file(root.path(), "tabs/2.sql"), [0xff, 0xfe]).unwrap();
    let lock = file(root.path(), "lock");
    let writable = fs::metadata(&lock).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&lock, read_only).unwrap();
    let before = snapshot(root.path());

    let (mut store, session) = start(root.path());

    assert_eq!(shown(&session), pairs(&[(1, "select 1"), (2, "")]));
    assert!(session.notices.contains(&SessionNotice::NotSaving {
        problem: StorageProblem::PermissionDenied
    }));
    let saved = store.save(&session.layout, &session.texts);
    assert!(matches!(
        saved,
        Err(CoreError::SessionStorage {
            problem: StorageProblem::PermissionDenied,
            ..
        })
    ));
    drop(store);
    assert_eq!(snapshot(root.path()), before);
    fs::set_permissions(&lock, writable).unwrap();
}

// @NOTE: run in release: `cargo test --release -p dbased-core restoring -- --ignored`.
#[test]
#[ignore = "a time budget, meaningful only in release"]
fn restoring_twenty_large_tabs_is_under_fifty_milliseconds() {
    let root = root();
    let ids: Vec<u64> = (1..=20).collect();
    let text = "select 1;\n".repeat(10_000);
    let saved: Vec<(u64, &str)> = ids.iter().map(|id| (*id, text.as_str())).collect();
    run_and_quit(root.path(), &ids, &saved);

    let started = std::time::Instant::now();
    let (_store, session) = start(root.path());
    let elapsed = started.elapsed();

    assert_eq!(session.texts.len(), 20);
    assert!(elapsed.as_millis() < 50, "{elapsed:?}");
}
