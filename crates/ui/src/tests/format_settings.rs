//! The style of "Format SQL" as the settings choose it, from the dialog to the next format.

use dbased_commands::{Command, SettingValue, SettingsTable, fake::FakeCore};
use dbased_sql::{FormatLayout, KeywordCase};
use gpui::TestAppContext;

use super::{active_editor, commands, launch_on, settle};
use crate::settings::Setting;

const FORMAT: &str = "shift-alt-f";

#[gpui::test]
fn the_dialog_saves_the_choices_and_shows_an_example(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    cx.simulate_keystrokes("ctrl-,");
    settle(cx);

    assert!(cx.debug_bounds("settings-format-example").is_some());
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.change_setting(Setting::FormatStyle(FormatLayout::River), window, cx);
        workspace.change_setting(Setting::FormatKeywords(KeywordCase::Lower), window, cx);
    });
    settle(cx);

    let saved: Vec<(String, SettingValue)> = commands(&sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::SaveSetting {
                table: SettingsTable::Appearance,
                key,
                value,
                ..
            } => Some((key, value)),
            _ => None,
        })
        .collect();
    let text = |value: &str| SettingValue::Text(value.to_string());
    assert_eq!(
        saved,
        [
            ("format_style".to_string(), text("river")),
            ("format_keywords".to_string(), text("lower")),
        ]
    );
}

#[gpui::test]
fn the_next_format_uses_the_chosen_style(cx: &mut TestAppContext) {
    let (workspace, _sent, cx) = launch_on(FakeCore::new(), cx);
    let panel = active_editor(&workspace, cx);
    let editor = panel.read_with(cx, |panel, _| panel.editor().clone());
    let cases = [
        (None, "SELECT a\nFROM t\nWHERE b"),
        (
            Some(Setting::FormatStyle(FormatLayout::River)),
            "SELECT a\n  FROM t\n WHERE b",
        ),
        (
            Some(Setting::FormatKeywords(KeywordCase::Keep)),
            "select a\n  From t\n where b",
        ),
    ];
    for (setting, expected) in cases {
        if let Some(setting) = setting {
            workspace.update_in(cx, |workspace, window, cx| {
                workspace.change_setting(setting, window, cx);
            });
        }
        panel.update_in(cx, |panel, window, cx| {
            panel.set_text("select a From t where b", window, cx);
            panel.focus(window, cx);
        });
        cx.run_until_parked();

        cx.simulate_keystrokes(FORMAT);
        cx.run_until_parked();

        let text = editor.read_with(cx, |editor, _| editor.value().to_string());
        assert_eq!(text, expected);
    }

    // A selection is formatted in the same style.
    panel.update_in(cx, |panel, window, cx| {
        panel.set_text("select a From t where b;\nselect 2", window, cx);
        panel.focus(window, cx);
    });
    editor.update(cx, |editor, cx| editor.set_selected_range(0..24, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes(FORMAT);
    cx.run_until_parked();

    let text = editor.read_with(cx, |editor, _| editor.value().to_string());
    assert_eq!(text, "select a\n  From t\n where b;\nselect 2");
}
