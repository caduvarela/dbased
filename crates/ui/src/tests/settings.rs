//! The settings dialog: every choice applies at once and is saved.

use dbased_commands::{Command, SettingValue, SettingsTable, fake::FakeCore};
use gpui::{TestAppContext, VisualTestContext};
use gpui_component::ActiveTheme as _;

use super::{Sent, click, commands, dialog_open, launch, launch_on, settle};
use crate::look::Density;
use crate::settings::{InterfaceSize, SettingsStore};

fn mono_font_size(cx: &mut VisualTestContext) -> f32 {
    cx.update(|_, cx| f32::from(cx.theme().mono_font_size))
}

fn saved(sent: &Sent) -> Vec<(SettingsTable, String, SettingValue)> {
    let saves = commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::SaveSetting {
                table, key, value, ..
            } => Some((table, key, value)),
            _ => None,
        });
    saves.collect()
}

#[gpui::test]
fn the_editor_font_size_applies_and_is_saved(cx: &mut TestAppContext) {
    let (_workspace, sent, cx) = launch_on(FakeCore::new(), cx);

    cx.simulate_keystrokes("ctrl-,");
    settle(cx);
    assert!(dialog_open(cx));
    click("font-larger", cx);

    assert_eq!(mono_font_size(cx), 14.0);
    assert_eq!(
        saved(&sent),
        [(
            SettingsTable::Appearance,
            "editor_font_size".to_string(),
            SettingValue::Integer(14)
        )]
    );
}

#[gpui::test]
fn the_sizes_survive_a_theme_change(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.change_setting(
            crate::settings::Setting::InterfaceSize(InterfaceSize::Large),
            window,
            cx,
        );
    });

    cx.simulate_keystrokes("ctrl-shift-d");
    settle(cx);

    let compact = 18.0 * Density::Compact.sizes().text_scale;
    assert_eq!(cx.update(|_, cx| f32::from(cx.theme().font_size)), compact);
}

#[gpui::test]
fn an_invalid_config_file_is_reported_and_left_alone(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let store = SettingsStore::at(directory.path());
    let config = directory.path().join("config.toml");
    std::fs::write(&config, "[").unwrap_or_else(|error| panic!("{error}"));

    workspace.update_in(cx, |workspace, window, cx| {
        workspace.load_settings(&store, window, cx);
    });

    let notice = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    });
    assert!(notice.is_some_and(|notice| notice.contains("config.toml")));
    assert_eq!(std::fs::read_to_string(config).unwrap_or_default(), "[");
}

#[gpui::test]
fn a_setting_the_core_cannot_write_stays_applied_and_is_told(cx: &mut TestAppContext) {
    let (workspace, _sent, cx) = launch_on(FakeCore::with_failing_settings(), cx);

    cx.simulate_keystrokes("ctrl-shift-d");
    settle(cx);

    assert!(!cx.update(|_, cx| cx.theme().is_dark()));
    let notice = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    });
    assert!(
        notice
            .as_deref()
            .is_some_and(|notice| notice.starts_with("The setting was not saved:")),
        "{notice:?}"
    );
}
