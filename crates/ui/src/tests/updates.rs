//! New versions of DBased (docs/PROJECT.md 33.5): the one question, the notice and what
//! closing for an install asks first.

use std::time::Duration;

use dbased_commands::{
    Command, InstallKind, SettingValue, UpdateProblem,
    fake::{FAKE_UPDATE_VERSION, FakeCore},
};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{
    Sent, click, commands, confirm_alert, dialog_open, launch_on, press_key, run_script, settle,
};
use crate::{
    settings::SettingsStore,
    state::updates::{Consent, Stage},
    workspace::Workspace,
};

const HOUR: Duration = Duration::from_secs(60 * 60);

/// Starts the app over `core` with this `config.toml`, as the binary does.
fn start<'a>(
    core: FakeCore,
    config: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, Sent, &'a mut VisualTestContext) {
    let (workspace, sent, cx) = launch_on(core, cx);
    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(directory.path().join("config.toml"), config)
        .unwrap_or_else(|error| panic!("{error}"));
    let store = SettingsStore::at(directory.path());
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.load_settings(&store, window, cx);
    });
    settle(cx);
    (workspace, sent, cx)
}

/// The same with the checks allowed, so a version has been found.
pub(super) fn found(
    core: FakeCore,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Sent, &mut VisualTestContext) {
    start(core, "[general]\ncheck_updates = true\n", cx)
}

pub(super) fn installed_as(install: InstallKind) -> FakeCore {
    let mut core = FakeCore::new();
    core.set_install_kind(install);
    core
}

fn after(time: Duration, cx: &mut VisualTestContext) {
    cx.executor().advance_clock(time);
    settle(cx);
}

fn checks(sent: &Sent) -> usize {
    let commands = commands(sent);
    let checks = commands
        .iter()
        .filter(|command| matches!(command, Command::CheckForUpdate { .. }));
    checks.count()
}

fn installs(sent: &Sent) -> usize {
    let commands = commands(sent);
    let installs = commands
        .iter()
        .filter(|command| matches!(command, Command::InstallUpdate { .. }));
    installs.count()
}

fn saved(sent: &Sent, wanted: &str) -> Option<SettingValue> {
    commands(sent)
        .into_iter()
        .rev()
        .find_map(|command| match command {
            Command::SaveSetting { key, value, .. } if key == wanted => Some(value),
            _ => None,
        })
}

fn shown(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn closed(cx: &mut VisualTestContext) -> bool {
    cx.cx.windows().is_empty()
}

/// Opens the notice and downloads what it offers.
fn download(cx: &mut VisualTestContext) {
    click("update-text", cx);
    click("update-download", cx);
}

#[gpui::test]
fn nothing_is_sent_before_the_question_is_answered(cx: &mut TestAppContext) {
    let (_workspace, sent, cx) = start(FakeCore::new(), "", cx);

    after(HOUR * 48, cx);

    assert!(shown("update-question", cx));
    assert_eq!(checks(&sent), 0);
}

#[gpui::test]
fn without_the_settings_there_is_no_question_and_no_check(cx: &mut TestAppContext) {
    let (_workspace, sent, cx) = launch_on(FakeCore::new(), cx);

    after(HOUR * 48, cx);

    assert!(!shown("update-question", cx));
    assert_eq!(checks(&sent), 0);
}

#[gpui::test]
fn answering_no_is_kept_and_sends_nothing(cx: &mut TestAppContext) {
    let (_workspace, sent, cx) = start(FakeCore::new(), "", cx);

    click("update-decline", cx);
    after(HOUR * 48, cx);

    assert!(!shown("update-question", cx));
    assert_eq!(
        saved(&sent, "check_updates"),
        Some(SettingValue::Boolean(false))
    );
    assert_eq!(checks(&sent), 0);
}

#[gpui::test]
fn answering_yes_checks_at_once(cx: &mut TestAppContext) {
    let (_workspace, sent, cx) = start(FakeCore::new(), "", cx);

    click("update-allow", cx);

    assert_eq!(
        saved(&sent, "check_updates"),
        Some(SettingValue::Boolean(true))
    );
    assert_eq!(checks(&sent), 1);
    assert!(shown("update-text", cx));
    assert!(!dialog_open(cx));
}

#[gpui::test]
fn a_setting_that_is_off_sends_nothing(cx: &mut TestAppContext) {
    let config = "[general]\ncheck_updates = false\n";
    let (_workspace, sent, cx) = start(FakeCore::new(), config, cx);

    after(HOUR * 48, cx);

    assert!(!shown("update-question", cx));
    assert_eq!(checks(&sent), 0);
}

#[gpui::test]
fn it_checks_again_after_the_hours_of_the_setting(cx: &mut TestAppContext) {
    let config = "[general]\ncheck_updates = true\n[limits]\nupdate_check_hours = 6\n";
    let (_workspace, sent, cx) = start(FakeCore::new(), config, cx);
    assert_eq!(checks(&sent), 1);

    after(HOUR * 5, cx);
    assert_eq!(checks(&sent), 1);
    after(HOUR, cx);

    assert_eq!(checks(&sent), 2);
}

#[gpui::test]
fn a_check_nobody_asked_for_fails_without_a_word(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.fail_update_check(UpdateProblem::Unreachable);
    let (workspace, _sent, cx) = found(core, cx);

    assert!(!shown("update-text", cx));
    assert!(!workspace.read_with(cx, |workspace, _| workspace.update_panel_open()));
    let notice = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    });
    assert_eq!(notice, None);
}

#[gpui::test]
fn a_check_asked_by_hand_says_why_it_failed(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.fail_update_check(UpdateProblem::Unreachable);
    let (workspace, sent, cx) = start(core, "[general]\ncheck_updates = false\n", cx);

    workspace.update_in(cx, |workspace, window, cx| {
        workspace.check_for_update_now(window, cx);
    });
    settle(cx);

    assert_eq!(checks(&sent), 1);
    assert!(shown("update-answer", cx));
    assert!(shown("update-check-again", cx));
}

#[gpui::test]
fn a_check_asked_by_hand_says_when_there_is_nothing_newer(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.set_no_newer_version();
    let (workspace, _sent, cx) = found(core, cx);

    workspace.update_in(cx, |workspace, window, cx| {
        workspace.check_for_update_now(window, cx);
    });
    settle(cx);

    assert!(shown("update-answer", cx));
    press_key("escape", cx);
    assert!(!shown("update-panel", cx));
}

#[gpui::test]
fn a_skipped_version_stays_quiet_until_asked_by_hand(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = found(FakeCore::new(), cx);

    click("update-text", cx);
    click("update-skip", cx);
    after(HOUR * 24, cx);

    let version = SettingValue::Text(FAKE_UPDATE_VERSION.to_owned());
    assert_eq!(saved(&sent, "skipped_update"), Some(version));
    assert_eq!(checks(&sent), 2);
    assert!(!shown("update-text", cx));
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.check_for_update_now(window, cx);
    });
    settle(cx);
    assert!(shown("update-text", cx));
    assert!(shown("update-download", cx));
}

#[gpui::test]
fn a_version_skipped_in_an_earlier_run_is_not_announced(cx: &mut TestAppContext) {
    let config =
        format!("[general]\ncheck_updates = true\nskipped_update = \"{FAKE_UPDATE_VERSION}\"\n");
    let (_workspace, _sent, cx) = start(FakeCore::new(), &config, cx);

    assert!(!shown("update-text", cx));
}

#[gpui::test]
fn later_is_quiet_until_the_next_start(cx: &mut TestAppContext) {
    let (_workspace, _sent, cx) = found(FakeCore::new(), cx);

    click("update-text", cx);
    click("update-later", cx);
    after(HOUR * 24, cx);

    assert!(!shown("update-panel", cx));
    assert!(!shown("update-text", cx));
}

#[gpui::test]
fn a_copy_that_cannot_download_only_opens_the_page(cx: &mut TestAppContext) {
    let (_workspace, _sent, cx) = found(installed_as(InstallKind::Other), cx);

    click("update-text", cx);

    assert!(shown("update-by-page", cx));
    assert!(!shown("update-download", cx));
    assert!(!shown("update-restart", cx));
    click("update-page", cx);
    let page = cx.opened_url().unwrap_or_default();
    assert!(
        page.ends_with(&format!("/releases/tag/v{FAKE_UPDATE_VERSION}")),
        "{page}"
    );
}

#[gpui::test]
fn an_installer_closes_the_window_and_opens_the_app_itself(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = found(FakeCore::new(), cx);
    download(cx);

    click("update-restart", cx);

    assert_eq!(installs(&sent), 1);
    assert!(closed(cx));
    assert!(!workspace.read_with(&cx.cx, |workspace, _| workspace.relaunch_asked()));
}

#[gpui::test]
fn a_replaced_binary_is_started_again(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = found(installed_as(InstallKind::TarGz), cx);
    download(cx);

    click("update-restart", cx);

    assert_eq!(installs(&sent), 1);
    assert!(closed(cx));
    assert!(workspace.read_with(&cx.cx, |workspace, _| workspace.relaunch_asked()));
}

#[gpui::test]
fn an_install_that_fails_leaves_the_app_open_and_says_why(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.fail_update_install(UpdateProblem::Storage);
    let (_workspace, _sent, cx) = found(core, cx);
    download(cx);

    click("update-restart", cx);

    assert!(!closed(cx));
    assert!(shown("update-failure", cx));
    assert!(shown("update-restart", cx));
}

#[gpui::test]
fn a_download_that_is_not_ours_is_said_and_not_installable(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.fail_update_download(UpdateProblem::NotVerified);
    let (_workspace, _sent, cx) = found(core, cx);

    download(cx);

    assert!(shown("update-failure", cx));
    assert!(!shown("update-restart", cx));
    assert!(shown("update-download", cx));
}

#[gpui::test]
fn a_download_is_a_background_task_that_can_be_cancelled(cx: &mut TestAppContext) {
    let mut core = FakeCore::new();
    core.stall_update_download();
    let (workspace, sent, cx) = found(core, cx);
    download(cx);
    after(Duration::from_secs(3), cx);

    let kinds = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let now = cx.background_executor().now();
        let tasks = state.background.listed(now, state.background_rules().delay);
        tasks.iter().map(|task| task.kind).collect::<Vec<_>>()
    });
    assert_eq!(kinds, [crate::state::background::TaskKind::Update]);
    click("update-cancel", cx);

    let cancels = commands(&sent)
        .iter()
        .filter(|command| matches!(command, Command::CancelUpdate { .. }))
        .count();
    assert_eq!(cancels, 1);
    let stage = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).updates.stage.clone()
    });
    assert_eq!(stage, Stage::Offered);
    assert!(!shown("update-failure", cx));
}

#[gpui::test]
fn a_package_shows_the_command_and_copies_it(cx: &mut TestAppContext) {
    let (_workspace, _sent, cx) = found(installed_as(InstallKind::Deb), cx);
    download(cx);

    assert!(shown("update-command", cx));
    assert!(!shown("update-restart", cx));
    click("update-copy", cx);

    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let copied = copied.unwrap_or_default();
    assert!(copied.starts_with("sudo apt install "), "{copied}");
}

#[gpui::test]
fn a_running_query_is_asked_about_before_installing(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = found(FakeCore::new(), cx);
    download(cx);
    press_key("escape", cx);
    run_script(&workspace, "sleep", cx);

    click("update-text", cx);
    click("update-restart", cx);

    assert!(dialog_open(cx));
    press_key("escape", cx);
    assert_eq!(installs(&sent), 0);
    assert!(!closed(cx));

    click("update-text", cx);
    click("update-restart", cx);
    confirm_alert(cx);

    assert_eq!(installs(&sent), 1);
    assert!(closed(cx));
}

#[gpui::test]
fn an_open_transaction_is_asked_about_before_installing(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = found(FakeCore::new(), cx);
    download(cx);
    press_key("escape", cx);
    run_script(&workspace, "begin", cx);

    click("update-text", cx);
    click("update-restart", cx);

    assert!(shown("leave-dialog", cx));
    click("leave-cancel", cx);
    assert_eq!(installs(&sent), 0);
    assert!(!closed(cx));

    click("update-text", cx);
    click("update-restart", cx);
    click("leave-rollback", cx);

    assert_eq!(installs(&sent), 1);
    assert!(closed(cx));
}

#[gpui::test]
fn the_settings_turn_the_checks_off_and_check_now(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = found(FakeCore::new(), cx);
    cx.simulate_keystrokes("ctrl-,");
    settle(cx);
    assert!(shown("settings-check-updates", cx));

    workspace.update(cx, |workspace, cx| workspace.allow_update_checks(false, cx));
    settle(cx);

    assert_eq!(
        saved(&sent, "check_updates"),
        Some(SettingValue::Boolean(false))
    );
    let consent = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).updates.consent
    });
    assert_eq!(consent, Consent::Declined);
}
