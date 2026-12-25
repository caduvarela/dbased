//! The theme button of the status bar.

use gpui::{TestAppContext, VisualTestContext, WindowAppearance};
use gpui_component::ActiveTheme as _;

use super::{click, launch};
use crate::theme::{ThemeChoice, ThemeChoiceFile};

fn is_dark(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| cx.theme().is_dark())
}

#[gpui::test]
fn the_status_bar_menu_picks_a_theme_and_remembers_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let directory = std::env::temp_dir().join(format!("dbased-menu-{}", std::process::id()));
    let file = ThemeChoiceFile::at(&directory.join("theme"));
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.remember_theme(file.clone(), window, cx);
    });
    assert!(is_dark(cx));

    click("theme-choice", cx);
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();

    assert!(!is_dark(cx));
    assert_eq!(file.load(), Some(ThemeChoice::Light));
    std::fs::remove_dir_all(directory).unwrap_or_default();
}

#[gpui::test]
fn the_system_choice_follows_the_os_and_a_fixed_one_does_not(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);

    workspace.update_in(cx, |workspace, window, cx| {
        workspace.choose_theme(ThemeChoice::System, window, cx);
    });
    assert!(!is_dark(cx));
    workspace.update(cx, |workspace, cx| {
        workspace.apply_theme(WindowAppearance::Dark, cx);
    });
    assert!(is_dark(cx));

    cx.simulate_keystrokes("ctrl-shift-d");
    cx.run_until_parked();
    workspace.update(cx, |workspace, cx| {
        workspace.apply_theme(WindowAppearance::Dark, cx);
    });
    assert!(!is_dark(cx));
}
