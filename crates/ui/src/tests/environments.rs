//! The environment of a connection (docs/PROJECT.md 16.1, 16.2): the form and the marks.

use dbased_commands::{Command, ConnectionSettings, Environment, EnvironmentColor, fake::FakeCore};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{Sent, click, commands, launch_on, open_dialog, run_script, set_text, settle};
use crate::{
    connection_dialog::{ConnectionDialog, EnvironmentPick, Field},
    state::EnvironmentChoice,
    workspace::Workspace,
};

fn pick(dialog: &Entity<ConnectionDialog>, pick: EnvironmentPick, cx: &mut VisualTestContext) {
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.pick_environment(pick, window, cx);
    });
    settle(cx);
}

fn choose(
    dialog: &Entity<ConnectionDialog>,
    choice: EnvironmentChoice,
    cx: &mut VisualTestContext,
) {
    pick(dialog, EnvironmentPick::Choice(choice), cx);
}

fn confirms(dialog: &Entity<ConnectionDialog>, cx: &mut VisualTestContext) -> bool {
    dialog.read_with(cx, |dialog, cx| dialog.collect(cx).confirm_writes)
}

fn saved(sent: &Sent) -> Option<ConnectionSettings> {
    commands(sent)
        .into_iter()
        .rev()
        .find_map(|command| match command {
            Command::SaveConnection { settings, .. } => Some(settings),
            _ => None,
        })
}

fn edit_first(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<ConnectionDialog> {
    open_dialog(workspace, Some(dbased_commands::ConnectionId(1)), cx)
}

#[gpui::test]
fn production_turns_the_confirmation_on_and_it_can_be_turned_off(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = edit_first(&workspace, cx);
    assert!(!confirms(&dialog, cx));

    choose(&dialog, EnvironmentChoice::Production, cx);
    assert!(confirms(&dialog, cx));
    choose(&dialog, EnvironmentChoice::Staging, cx);
    assert!(!confirms(&dialog, cx));
    choose(&dialog, EnvironmentChoice::Production, cx);
    click("tab-environment-settings", cx);
    click("confirm-writes", cx);
    click("save-connection", cx);

    let settings = saved(&sent).expect("a save");
    assert_eq!(settings.environment, Some(Environment::Production));
    assert!(!settings.confirm_writes);
}

#[gpui::test]
fn a_custom_environment_needs_a_name_and_keeps_its_color(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = edit_first(&workspace, cx);
    choose(&dialog, EnvironmentChoice::Custom, cx);

    click("save-connection", cx);
    assert!(saved(&sent).is_none());
    set_text(&dialog, Field::CustomName, "  QA  ", cx);
    click("environment-color-6", cx);
    click("save-connection", cx);

    let settings = saved(&sent).expect("a save");
    assert_eq!(
        settings.environment,
        Some(Environment::Custom {
            name: "QA".to_string(),
            color: EnvironmentColor::Purple,
        })
    );
    assert!(!settings.confirm_writes);
}

#[gpui::test]
fn every_place_that_names_the_connection_shows_its_environment(cx: &mut TestAppContext) {
    let (workspace, _sent, cx) = launch_on(FakeCore::with_production(), cx);
    run_script(&workspace, "select 1", cx);

    for selector in [
        "explorer-environment-0",
        "tab-environment",
        "production-rule",
        "status-environment",
    ] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
    workspace.update(cx, |workspace, cx| workspace.force_title_bar(cx));
    settle(cx);
    assert!(cx.debug_bounds("title-environment").is_some());

    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("postgres");
    settle(cx);
    assert!(cx.debug_bounds("search-environment").is_some());
}

#[gpui::test]
fn a_connection_without_an_environment_has_no_marks(cx: &mut TestAppContext) {
    let (_workspace, _sent, cx) = launch_on(FakeCore::new(), cx);

    for selector in [
        "explorer-environment-0",
        "tab-environment",
        "production-rule",
        "status-environment",
    ] {
        assert!(cx.debug_bounds(selector).is_none(), "{selector}");
    }
}

#[gpui::test]
fn a_narrow_row_cuts_the_detail_before_the_name(cx: &mut TestAppContext) {
    let (workspace, _sent, cx) = launch_on(FakeCore::new(), cx);
    let width = |selector: &'static str, cx: &mut VisualTestContext| {
        let bounds = cx.debug_bounds(selector).expect("the row is on screen");
        bounds.size.width
    };
    let name = width("explorer-name-2", cx);
    let detail = width("explorer-detail-2", cx);

    let sqlite = Some(dbased_commands::ConnectionId(3));
    let dialog = open_dialog(&workspace, sqlite, cx);
    choose(&dialog, EnvironmentChoice::Production, cx);
    click("save-connection", cx);

    assert!(width("explorer-detail-2", cx) < detail);
    let lost = name - width("explorer-name-2", cx);
    assert!(lost < gpui::px(1.0), "the name lost {lost:?}");
}

#[gpui::test]
fn read_only_is_chosen_beside_the_environment_and_saved(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    edit_first(&workspace, cx);
    click("tab-environment-settings", cx);
    click("read-only", cx);
    click("save-connection", cx);

    let settings = saved(&sent).expect("a save");
    assert!(settings.read_only);
    settle(cx);
    assert!(cx.debug_bounds("explorer-read-only-0").is_some());
}

/// What the server refused because of the setting says where to turn it off.
#[test]
fn a_refused_write_names_the_setting_in_the_user_language() {
    let sentence = dbased_commands::CoreSentence::ReadOnlySetting.english();
    let error = dbased_commands::ErrorInfo {
        identity: None,
        kind: dbased_commands::ErrorKind::Database,
        message: "cannot execute INSERT in a read-only transaction".into(),
        database: Some(dbased_commands::DatabaseError {
            sqlstate: "25006".into(),
            message: "cannot execute INSERT in a read-only transaction".into(),
            detail: None,
            hint: Some(sentence.into()),
            position: None,
        }),
    };

    let message = crate::i18n::error_message(&error);

    assert!(message.ends_with(sentence), "{message}");
}

#[gpui::test]
fn a_tab_shows_its_icon_then_what_is_open_then_the_connection(cx: &mut TestAppContext) {
    for (core, icon) in [
        (FakeCore::with_production(), "tab-environment"),
        (FakeCore::new(), "tab-connection"),
    ] {
        let (workspace, _sent, cx) = launch_on(core, cx);
        run_script(&workspace, "select 1", cx);

        let mut part = |selector| cx.debug_bounds(selector).expect("a part of the tab");
        let (icon, title) = (part(icon), part("tab-title"));
        let connection = part("tab-connection-name");
        assert!(icon.right() <= title.origin.x);
        assert!(title.right() <= connection.origin.x);
        assert!(connection.size.width <= gpui::px(90.0));
    }
}
