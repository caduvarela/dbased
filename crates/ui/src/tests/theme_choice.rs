//! Choosing the theme.

use dbased_commands::{Command, SettingValue, fake::FakeCore};
use gpui::{TestAppContext, VisualTestContext, WindowAppearance};
use gpui_component::ActiveTheme as _;

use super::{click, commands, launch, launch_on};
use crate::theme::ThemeChoice;

fn is_dark(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| cx.theme().is_dark())
}

#[gpui::test]
fn the_status_bar_menu_picks_a_theme_and_remembers_it(cx: &mut TestAppContext) {
    let (_workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    assert!(is_dark(cx));

    click("theme-choice", cx);
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();

    assert!(!is_dark(cx));
    let saved = commands(&sent).into_iter().any(|command| {
        matches!(command, Command::SaveSetting { key, value, .. }
            if key == "theme" && value == SettingValue::Text("light".to_string()))
    });
    assert!(saved);
}

#[gpui::test]
fn the_system_choice_follows_the_os_and_a_fixed_one_does_not(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);

    workspace.update_in(cx, |workspace, window, cx| {
        workspace.choose_theme(ThemeChoice::System, window, cx);
    });
    assert!(!is_dark(cx));
    workspace.update(cx, |workspace, cx| {
        workspace.apply_settings(WindowAppearance::Dark, cx);
    });
    assert!(is_dark(cx));

    cx.simulate_keystrokes("ctrl-shift-d");
    cx.run_until_parked();
    workspace.update(cx, |workspace, cx| {
        workspace.apply_settings(WindowAppearance::Dark, cx);
    });
    assert!(!is_dark(cx));
}
