//! The two languages: the locale files agree, the sources use them, and switching works.

use dbased_commands::CoreSentence;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use dbased_commands::{
    Command, ErrorInfo, ErrorKind, ParameterRefusal, SettingValue, SettingsTable, fake::FakeCore,
};
use gpui::{TestAppContext, VisualTestContext};

use super::{commands, dialog_open, launch, launch_on, settle};
use crate::{
    i18n::{ENGLISH, PORTUGUESE, error_message},
    settings::{Language, Setting},
    startup::StartupNotice,
};

/// Key to text, as compiled into the crate.
fn catalog(locale: &str) -> BTreeMap<String, String> {
    crate::_rust_i18n_backend()
        .messages_for_locale(locale)
        .unwrap_or_default()
        .into_iter()
        .filter(|(key, _)| key != "_version")
        .map(|(key, text)| (key.into_owned(), text.into_owned()))
        .collect()
}

fn placeholders(text: &str) -> BTreeSet<&str> {
    text.split("%{")
        .skip(1)
        .filter_map(|rest| rest.split_once('}'))
        .map(|(name, _)| name)
        .collect()
}

/// The string literals of every source file that ships, without its tests and comments.
fn shipped_literals() -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    read_sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    found
}

fn read_sources(directory: &Path, found: &mut Vec<(String, String, String)>) {
    let entries = std::fs::read_dir(directory).unwrap_or_else(|error| panic!("{error}"));
    for entry in entries {
        let path = entry.unwrap_or_else(|error| panic!("{error}")).path();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let test_code = name == "tests"
            || name.ends_with("tests.rs")
            || name == "scenario_sessions.rs"
            || name == "scenario.rs"
            || name == "scenario_dialogs.rs";
        if test_code {
            continue;
        }
        if path.is_dir() {
            read_sources(&path, found);
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{error}"));
        for (before, literal) in literals(&source) {
            found.push((path.display().to_string(), before, literal));
        }
    }
}

fn without_test_module(source: &str) -> &str {
    let module = source.find("#[cfg(test)]\nmod tests {");
    &source[..module.unwrap_or(source.len())]
}

/// Each literal with the code just before it.
fn literals(source: &str) -> Vec<(String, String)> {
    let shipped = without_test_module(source);
    let code: String = shipped
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .map(|line| format!("{line}\n"))
        .collect();
    let mut found = Vec::new();
    let mut before = String::new();
    let mut characters = code.chars();
    while let Some(character) = characters.next() {
        if character == '\'' {
            // A quote mark as a character literal does not open a string.
            let ahead: String = characters.clone().take(2).collect();
            if ahead == "\"'" {
                characters.nth(1);
            }
        }
        if character != '"' {
            before.push(character);
            continue;
        }
        let mut literal = String::new();
        while let Some(inside) = characters.next() {
            match inside {
                '"' => break,
                '\\' => literal.extend(characters.next()),
                _ => literal.push(inside),
            }
        }
        found.push((before.trim_end().to_string(), literal));
        before.clear();
    }
    found
}

#[test]
fn both_languages_have_the_same_keys_and_placeholders() {
    let english = catalog(ENGLISH);
    let portuguese = catalog(PORTUGUESE);

    assert!(!english.is_empty());
    assert_eq!(
        english.keys().collect::<Vec<_>>(),
        portuguese.keys().collect::<Vec<_>>()
    );
    for (key, text) in &english {
        assert_eq!(placeholders(text), placeholders(&portuguese[key]), "{key}");
    }
}

#[test]
fn every_key_is_used_and_every_used_key_exists() {
    let english = catalog(ENGLISH);
    let mut used: BTreeSet<String> = shipped_literals()
        .into_iter()
        .map(|(_, _, literal)| literal)
        .collect();
    // @NOTE: these keys are named in `commands`, beside the sentences they translate.
    let sentences = CoreSentence::ALL.iter();
    used.extend(sentences.map(|sentence| sentence.text_key().to_string()));
    let groups: BTreeSet<&str> = english
        .keys()
        .filter_map(|key| key.split_once('.'))
        .map(|(group, _)| group)
        .collect();

    let unused: Vec<&String> = english
        .keys()
        .filter(|key| {
            let counted = key
                .strip_suffix(".one")
                .or_else(|| key.strip_suffix(".other"));
            !used.contains(counted.unwrap_or(key))
        })
        .collect();
    let missing: Vec<&String> = used
        .iter()
        .filter(|literal| {
            let Some((group, name)) = literal.split_once('.') else {
                return false;
            };
            let looks_like_a_key = groups.contains(group)
                && !name.is_empty()
                && name.chars().all(|c| c.is_ascii_lowercase() || c == '_');
            let known =
                english.contains_key(*literal) || english.contains_key(&format!("{literal}.other"));
            // A file name such as `export.csv` is not a key.
            let file_name = matches!(name, "csv" | "db" | "toml" | "json");
            looks_like_a_key && !known && !file_name
        })
        .collect();

    assert!(unused.is_empty(), "unused keys: {unused:?}");
    assert!(missing.is_empty(), "missing keys: {missing:?}");
}

// @NOTE: a pragmatic check, not a proof: it looks at what is handed to the usual text
// builders, and for anything that reads like an English sentence.
#[test]
fn no_text_is_written_into_the_code() {
    const BUILDERS: [&str; 9] = [
        ".label(",
        ".title(",
        ".tooltip(",
        ".child(",
        ".placeholder(",
        ".description(",
        ".ok_text(",
        ".cancel_text(",
        "PopupMenuItem::new(",
    ];
    // Names that are the same in every language, and messages for the log.
    const ALLOWED: [&str; 16] = [
        "DBased",
        "Ayu Light",
        "Ayu Dark",
        "Português (Brasil)",
        "JSON Lines",
        "SQL INSERT",
        "failed to open window: {error}",
        "failed to load the Ayu themes: {error}",
        "×",
        // SQL keywords of the structure views.
        "NO ACTION",
        "SET NULL",
        "SET DEFAULT",
        "INSTEAD OF",
        "UPDATE OF {}",
        // What MySQL puts in the detail of a lock timeout.
        "MySQL error 1205",
        // A key context, not a text.
        "DataTable && !Input",
    ];
    // The core's own prefixes, matched in order to translate them.
    let prefixes = |file: &str| file.ends_with("i18n.rs");

    let written: Vec<String> = shipped_literals()
        .into_iter()
        .filter(|(file, before, literal)| {
            if ALLOWED.contains(&literal.as_str()) || prefixes(file) {
                return false;
            }
            let built = BUILDERS.iter().any(|builder| before.ends_with(builder))
                && literal.chars().any(char::is_alphabetic);
            let sentence = literal.starts_with(|c: char| c.is_uppercase())
                && literal.split(' ').filter(|word| word.len() > 1).count() > 1
                && !literal.contains(" > ");
            built || sentence
        })
        .map(|(file, _, literal)| format!("{file}: {literal:?}"))
        .collect();

    assert!(written.is_empty(), "{written:#?}");
}

fn switch_to(
    workspace: &gpui::Entity<crate::workspace::Workspace>,
    language: Language,
    cx: &mut VisualTestContext,
) {
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.change_setting(Setting::Language(language), window, cx);
    });
    settle(cx);
}

#[gpui::test]
fn switching_the_language_applies_at_once(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    cx.simulate_keystrokes("ctrl-t");
    settle(cx);

    switch_to(&workspace, Language::Portuguese, cx);
    cx.simulate_keystrokes("f10");
    settle(cx);

    workspace.read_with(cx, |workspace, cx| {
        assert_eq!(workspace.open_menu_title(), Some("Arquivo"));
        let state = workspace.state().read(cx);
        assert!(
            state
                .tabs
                .iter()
                .all(|tab| tab.title.starts_with("Consulta"))
        );
    });

    switch_to(&workspace, Language::English, cx);
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        assert!(state.tabs.iter().all(|tab| tab.title.starts_with("Query")));
    });
}

#[gpui::test]
fn the_language_is_sent_to_be_saved(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);

    switch_to(&workspace, Language::Portuguese, cx);

    let saved = commands(&sent).into_iter().any(|command| {
        matches!(command, Command::SaveSetting { table: SettingsTable::General, key, value, .. }
            if key == "language" && value == SettingValue::Text("pt-BR".to_string()))
    });
    assert!(saved);
}

#[gpui::test]
fn the_longer_portuguese_labels_fit_the_settings_dialog(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    switch_to(&workspace, Language::Portuguese, cx);

    cx.simulate_keystrokes("ctrl-,");
    settle(cx);

    assert!(dialog_open(cx));
    let right_edges: Vec<f32> = [
        "settings-theme",
        "settings-interface-size",
        "settings-format-style",
        "settings-format-keywords",
        "font-larger",
        "settings-language",
    ]
    .into_iter()
    .map(|selector| {
        let bounds = cx.debug_bounds(selector);
        let bounds = bounds.unwrap_or_else(|| panic!("{selector} is not on screen"));
        f32::from(bounds.right())
    })
    .collect();
    // @NOTE: a row too narrow for its label pushes its control past the others.
    for right in &right_edges {
        assert!((right - right_edges[0]).abs() < 1.0, "{right_edges:?}");
    }
}

#[gpui::test]
fn the_palette_finds_a_command_by_either_name(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    switch_to(&workspace, Language::Portuguese, cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    settle(cx);
    let palette = workspace
        .read_with(cx, |workspace, _| workspace.search_box())
        .expect("a palette");

    for query in ["new tab", "nova aba"] {
        cx.simulate_keystrokes("ctrl-a backspace");
        cx.simulate_input(query);
        settle(cx);

        let first = palette.read_with(cx, |palette, _| palette.visible_titles().first().cloned());
        assert_eq!(first.as_deref(), Some("Nova aba"), "{query}");
    }
}

#[test]
fn counts_choose_their_form_and_separators() {
    crate::i18n::set_locale(PORTUGUESE);

    assert_eq!(tr_count!("result.rows", 1_u64), "1 linha");
    assert_eq!(tr_count!("result.rows", 12_000_u64), "12.000 linhas");

    crate::i18n::set_locale(ENGLISH);
    assert_eq!(tr_count!("result.rows", 12_000_u64), "12,000 rows");
}

#[test]
fn an_error_of_the_core_is_translated_and_a_server_message_is_not() {
    let error = |kind, message: &str| ErrorInfo {
        kind,
        message: message.to_string(),
        database: None,
        identity: None,
    };
    crate::i18n::set_locale(PORTUGUESE);

    let refused = error(ErrorKind::Connection, "could not connect: refused");
    let server = error(ErrorKind::Database, "syntax error (SQLSTATE 42601)");

    assert_eq!(
        error_message(&refused),
        "não foi possível conectar: refused"
    );
    assert_eq!(error_message(&server), "syntax error (SQLSTATE 42601)");
    crate::i18n::set_locale(ENGLISH);
    assert_eq!(error_message(&refused), "could not connect: refused");
}

#[test]
fn a_refusal_of_parameters_is_told_in_both_languages() {
    let message = |kind| {
        error_message(&ErrorInfo {
            kind,
            message: "from the Core".to_string(),
            database: None,
            identity: None,
        })
    };
    let unseen = ErrorKind::ParametersNotAllowed {
        statement: 0,
        reason: ParameterRefusal::ReadsStatementBefore,
    };

    let fixed = ErrorKind::ParametersNotAllowed {
        statement: 0,
        reason: ParameterRefusal::Statement,
    };

    crate::i18n::set_locale(PORTUGUESE);
    assert!(message(fixed.clone()).contains("não aceita valores"));
    assert!(message(unseen.clone()).contains("o comando anterior"));
    crate::i18n::set_locale(ENGLISH);
    // @NOTE: in English the Core's own text is shown.
    assert_eq!(message(fixed), "from the Core");
    assert_eq!(message(unseen), "from the Core");
}

#[gpui::test]
fn startup_notices_are_told_in_the_chosen_language(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    switch_to(&workspace, Language::Portuguese, cx);
    let notices = [
        StartupNotice::KeychainUnavailable {
            reason: "locked".to_string(),
        },
        StartupNotice::NoConfigDirectory {
            reason: "no home".to_string(),
        },
    ];

    workspace.update_in(cx, |workspace, window, cx| {
        workspace.show_startup_notices(&notices, window, cx);
    });

    let notice = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    });
    let notice = notice.expect("a notice");
    assert!(notice.contains("chaveiro do sistema não está disponível (locked)"));
    assert!(notice.contains("Não há pasta de configuração (no home)"));
}
