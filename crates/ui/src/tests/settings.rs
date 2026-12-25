//! The settings dialog: every choice applies at once and is saved.

use gpui::{TestAppContext, VisualTestContext};
use gpui_component::ActiveTheme as _;

use super::{click, dialog_open, launch, settle};
use crate::settings::{InterfaceSize, SettingsStore};

fn mono_font_size(cx: &mut VisualTestContext) -> f32 {
    cx.update(|_, cx| f32::from(cx.theme().mono_font_size))
}

fn temporary_store() -> (tempfile::TempDir, SettingsStore) {
    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let store = SettingsStore::at(directory.path());
    (directory, store)
}

#[gpui::test]
fn the_editor_font_size_applies_and_is_saved(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (_directory, store) = temporary_store();
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.use_store(store.clone(), window, cx);
    });

    cx.simulate_keystrokes("ctrl-,");
    settle(cx);
    assert!(dialog_open(cx));
    click("font-larger", cx);

    assert_eq!(mono_font_size(cx), 14.0);
    assert_eq!(store.load().settings.editor_font_size, 14);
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

    assert_eq!(cx.update(|_, cx| f32::from(cx.theme().font_size)), 18.0);
}

#[gpui::test]
fn an_invalid_config_file_is_reported_and_left_alone(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (directory, store) = temporary_store();
    let config = directory.path().join("config.toml");
    std::fs::write(&config, "[").unwrap_or_else(|error| panic!("{error}"));

    workspace.update_in(cx, |workspace, window, cx| {
        workspace.use_store(store, window, cx);
        workspace.choose_theme(crate::theme::ThemeChoice::Light, window, cx);
    });

    let notice = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    });
    assert!(notice.is_some_and(|notice| notice.contains("config.toml")));
    assert_eq!(std::fs::read_to_string(config).unwrap_or_default(), "[");
}
