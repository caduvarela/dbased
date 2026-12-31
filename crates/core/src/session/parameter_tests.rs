//! The parameter values of a tab in the session file (docs/PROJECT.md 29.4 and 29.6).

use std::fs;

use dbased_commands::{
    Parameter, ParameterKind, ParameterText, ParameterValue, SavedEditor, SavedTab, SavedTabId,
    SavedText, SessionLayout,
};
use secrecy::SecretString;

use super::format::{decode, encode};
use super::open;

fn parameter(name: &str, value: ParameterValue, secret: bool) -> Parameter {
    Parameter {
        name: name.to_owned(),
        value,
        secret,
    }
}

fn text(text: &str, kind: ParameterKind) -> ParameterText {
    ParameterText {
        text: SecretString::from(text),
        kind,
    }
}

fn editor(parameters: &[Parameter], asks_parameters: bool) -> SavedEditor {
    SavedEditor {
        id: SavedTabId(1),
        connection: None,
        number: 1,
        name: None,
        file: None,
        file_stamp: None,
        anchor: 0,
        cursor: 0,
        scroll: (0.0, 0.0),
        parameters: parameters.iter().map(Parameter::saved).collect(),
        asks_parameters,
    }
}

fn layout(editor: SavedEditor) -> SessionLayout {
    SessionLayout {
        tabs: vec![SavedTab::Editor(editor.clone())],
        closed: vec![SavedEditor {
            id: SavedTabId(2),
            ..editor
        }],
        ..SessionLayout::default()
    }
}

fn every_kind() -> Vec<Parameter> {
    let one = ParameterValue::One(text("forty-two", ParameterKind::Number));
    let many = ParameterValue::Many(vec![
        text("late", ParameterKind::Text),
        text("", ParameterKind::Automatic),
    ]);
    let secret = ParameterValue::One(text("hunter2-secret", ParameterKind::Automatic));
    vec![
        parameter(":id", one, false),
        parameter(":status", many, false),
        parameter(":since", ParameterValue::Null, false),
        parameter(":api_token", secret, true),
    ]
}

#[test]
fn values_survive_a_restart_and_secret_ones_are_in_no_file() {
    let root = tempfile::tempdir().unwrap();
    let wanted = layout(editor(&every_kind(), false));
    let texts = [1, 2].map(|tab| SavedText {
        tab: SavedTabId(tab),
        text: "select :api_token".into(),
    });
    let (mut store, _) = open(root.path(), true);
    store.save(&wanted, &texts).unwrap();
    drop(store);

    let saved = fs::read(root.path().join("1").join("session.json")).unwrap();
    let written = String::from_utf8(saved).unwrap();
    assert!(written.contains("forty-two"), "{written}");
    assert!(written.contains(":api_token"), "{written}");
    let mut pending = vec![root.path().to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            // @NOTE: Windows refuses to read the lock that is held; no store holds one here.
            let bytes = fs::read(&path).unwrap();
            let found = bytes.windows(14).any(|window| window == b"hunter2-secret");
            assert!(!found, "{}", path.display());
        }
    }

    let (_store, session) = open(root.path(), true);
    assert_eq!(session.layout, wanted);
}

#[test]
fn a_tab_without_values_that_asks_adds_nothing_to_the_file() {
    let bytes = encode(&layout(editor(&[], true))).unwrap();

    let written = String::from_utf8(bytes).unwrap();

    assert!(!written.contains("parameters"), "{written}");
}

/// As 0.2 writes it.
const WITHOUT_PARAMETERS: &str = r#"{
  "version": 1,
  "tabs": [
    {
      "kind": "editor",
      "id": 1,
      "connection": { "id": 3, "name": "shop" },
      "number": 1,
      "anchor": 2,
      "cursor": 4,
      "scroll": [0.0, 12.5]
    }
  ],
  "active": 0
}"#;

#[test]
fn a_session_of_an_older_version_loads_as_it_was() {
    let Ok(layout) = decode(WITHOUT_PARAMETERS.as_bytes()) else {
        panic!("the session was not read");
    };

    let Some(SavedTab::Editor(editor)) = layout.tabs.first() else {
        panic!("no editor in {layout:?}");
    };
    assert!(editor.parameters.is_empty());
    assert!(editor.asks_parameters);
    assert_eq!((editor.anchor, editor.cursor), (2, 4));
}
