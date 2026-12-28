//! The history's settings (docs/PROJECT.md 20.5, 20.7) on `FakeCore`.

use dbased_commands::{Command, fake::FakeCore};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{Sent, click, commands, confirm_alert, dialog_open, launch_on, run_script, settle};
use crate::{settings::SettingsStore, state::HistoryContent, workspace::Workspace};

fn press(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

fn keeping_requests(sent: &Sent) -> Vec<bool> {
    let requests = commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::SetHistoryKeeping { enabled, .. } => Some(enabled),
            _ => None,
        });
    requests.collect()
}

/// What the history dialog shows once opened, which it then closes.
fn history_shows(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    press("ctrl-shift-h", cx);
    let shown = workspace.read_with(cx, |workspace, cx| {
        format!("{:?}", workspace.history(cx).content())
    });
    press("escape", cx);
    shown
}

#[gpui::test]
fn turning_the_history_off_asks_and_cancelling_keeps_it(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::with_history(), cx);
    press("ctrl-,", cx);

    click("settings-keep-history", cx);
    press("escape", cx);

    assert!(keeping_requests(&sent).is_empty());
    assert!(workspace.read_with(cx, |workspace, cx| workspace.history(cx).keeping()));
}

#[gpui::test]
fn turning_it_off_deletes_and_stops_recording_and_the_history_says_so(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::with_history(), cx);
    press("ctrl-,", cx);
    click("settings-keep-history", cx);
    confirm_alert(cx);
    assert_eq!(keeping_requests(&sent), [false]);
    press("escape", cx);
    run_script(&workspace, "select 1", cx);
    assert_eq!(history_shows(&workspace, cx), "Off");

    press("ctrl-shift-h", cx);
    click("history-open-settings", cx);
    assert!(dialog_open(cx), "the settings replace the history");
    click("settings-keep-history", cx);
    press("escape", cx);

    assert_eq!(keeping_requests(&sent), [false, true]);
    assert_eq!(history_shows(&workspace, cx), "Empty");
}

#[gpui::test]
fn clearing_from_the_settings_asks_and_empties(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::with_history(), cx);
    press("ctrl-,", cx);

    click("settings-clear-history", cx);
    confirm_alert(cx);
    press("escape", cx);

    let cleared = commands(&sent)
        .iter()
        .any(|command| matches!(command, Command::ClearHistory { .. }));
    assert!(cleared);
    assert_eq!(history_shows(&workspace, cx), "Empty");
}

#[gpui::test]
fn a_failed_turn_off_says_the_old_entries_are_still_there(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::with_failing_history(), cx);
    press("ctrl-,", cx);

    click("settings-keep-history", cx);
    confirm_alert(cx);

    assert!(cx.debug_bounds("settings-history-problem").is_some());
    workspace.read_with(cx, |workspace, cx| {
        let history = workspace.history(cx);
        assert!(history.leftover().is_some());
        assert_eq!(history.content(), HistoryContent::Off);
    });
}

#[gpui::test]
fn a_failed_clear_is_told_in_the_settings(cx: &mut TestAppContext) {
    let (_workspace, _, cx) = launch_on(FakeCore::with_failing_history(), cx);
    press("ctrl-,", cx);

    click("settings-clear-history", cx);
    confirm_alert(cx);

    assert!(cx.debug_bounds("settings-history-problem").is_some());
}

#[gpui::test]
fn a_history_turned_off_in_the_config_is_not_searched(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::with_history(), cx);
    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let config = directory.path().join("config.toml");
    std::fs::write(config, "[history]\nkeep = false\n").unwrap_or_else(|error| panic!("{error}"));
    let store = SettingsStore::at(directory.path());
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.load_settings(&store, window, cx);
    });

    assert_eq!(history_shows(&workspace, cx), "Off");

    let searched = commands(&sent)
        .iter()
        .any(|command| matches!(command, Command::SearchHistory { .. }));
    assert!(!searched);
}
