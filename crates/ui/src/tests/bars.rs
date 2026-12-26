//! The title and status bars are cached views (docs/PROJECT.md 21.4): everything they show
//! must still reach the screen at once, and a scrolling grid must not build them.

use dbased_commands::{ConnectionId, fake::FakeCore};
use gpui::{
    Entity, Modifiers, Pixels, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point,
    px, size,
};

use super::{
    active_editor, click, launch, launch_on, open_dialog, open_public, open_with_enter, run_script,
    set_text, settle,
};
use crate::{
    connection_dialog::{EnvironmentPick, Field},
    settings::{InterfaceSize, Language, Setting},
    state::EnvironmentChoice,
    theme::ThemeChoice,
    workspace::{Workspace, scenario_sessions},
};

const TITLE: [&str; 5] = [
    "title-context",
    "title-environment",
    "title-drag-area",
    "menu-button",
    "window-close",
];
const STATUS: [&str; 6] = [
    "status-text",
    "status-environment",
    "notice",
    "session-recovered",
    "session-status",
    "theme-choice",
];

fn with_title_bar(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (workspace, cx) = launch(cx);
    workspace.update(cx, |workspace, cx| workspace.force_title_bar(cx));
    settle(cx);
    (workspace, cx)
}

fn draws(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> (u64, u64) {
    workspace.read_with(cx, |workspace, cx| workspace.bar_draws(cx))
}

fn drawn(cx: &mut VisualTestContext) -> Vec<Option<gpui::Bounds<Pixels>>> {
    let selectors = TITLE.into_iter().chain(STATUS);
    selectors
        .map(|selector| cx.debug_bounds(selector))
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum Changes {
    Title,
    Status,
    Both,
}

/// Runs `change`, then checks that the bars it touches were built again and that what is on
/// screen is what building everything from scratch draws.
fn check(
    workspace: &Entity<Workspace>,
    changes: Changes,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut VisualTestContext),
) {
    let (title, status) = draws(workspace, cx);
    change(cx);
    settle(cx);
    let (title_after, status_after) = draws(workspace, cx);
    if matches!(changes, Changes::Title | Changes::Both) {
        assert!(title_after > title, "the title bar was not drawn");
    }
    if matches!(changes, Changes::Status | Changes::Both) {
        assert!(status_after > status, "the status bar was not drawn");
    }
    let shown = drawn(cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(shown, drawn(cx), "a bar showed something out of date");
}

fn setting(workspace: &Entity<Workspace>, setting: Setting, cx: &mut VisualTestContext) {
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.change_setting(setting, window, cx);
    });
}

#[gpui::test]
fn connecting_and_a_transaction_reach_the_bars(cx: &mut TestAppContext) {
    let (workspace, _sent, cx) = launch_on(FakeCore::with_production(), cx);
    workspace.update(cx, |workspace, cx| workspace.force_title_bar(cx));
    settle(cx);

    check(&workspace, Changes::Status, cx, |cx| {
        run_script(&workspace, "select 1", cx);
    });
    assert!(cx.debug_bounds("status-environment").is_some());
    assert!(cx.debug_bounds("title-environment").is_some());

    // @NOTE: production asks before a statement that may write, so the answer is "yes".
    check(&workspace, Changes::Status, cx, |cx| {
        run_script(&workspace, "begin", cx);
    });
    check(&workspace, Changes::Status, cx, |cx| {
        run_script(&workspace, "commit", cx);
    });
}

#[gpui::test]
fn a_running_statement_and_its_cancelling_reach_the_status_bar(cx: &mut TestAppContext) {
    let (workspace, cx) = with_title_bar(cx);
    run_script(&workspace, "select 1", cx);

    check(&workspace, Changes::Status, cx, |cx| {
        run_script(&workspace, "sleep", cx);
    });
    check(&workspace, Changes::Status, cx, |cx| {
        cx.simulate_keystrokes("escape");
    });
}

#[gpui::test]
fn a_notice_appears_and_is_dismissed(cx: &mut TestAppContext) {
    let (workspace, cx) = with_title_bar(cx);

    check(&workspace, Changes::Status, cx, |cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.state().update(cx, |state, cx| {
                state.notice = Some("something went wrong".to_string());
                cx.notify();
            });
        });
    });
    assert!(cx.debug_bounds("notice").is_some());

    check(&workspace, Changes::Status, cx, |cx| click("notice", cx));
    assert!(cx.debug_bounds("notice").is_none());
}

#[gpui::test]
fn an_offer_to_connect_unencrypted_reaches_the_status_bar(cx: &mut TestAppContext) {
    let (workspace, cx) = with_title_bar(cx);

    check(&workspace, Changes::Status, cx, |cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.state().update(cx, |state, cx| {
                state.notice_offer = Some(ConnectionId(1));
                cx.notify();
            });
        });
    });
}

#[gpui::test]
fn the_session_notes_reach_the_status_bar(cx: &mut TestAppContext) {
    let (workspace, cx) = with_title_bar(cx);

    check(&workspace, Changes::Status, cx, |cx| {
        workspace.update_in(cx, |workspace, window, cx| {
            workspace.restore_session(scenario_sessions::tabs(), window, cx);
        });
    });
    assert!(cx.debug_bounds("session-recovered").is_some());

    check(&workspace, Changes::Status, cx, |cx| {
        click("session-recovered", cx);
    });
    assert!(cx.debug_bounds("session-recovered").is_none());

    // @NOTE: only the editor panel learns that its text got too long to save. No time passes
    // here, so that the answer to the next save cannot be what draws the warning.
    let editor = active_editor(&workspace, cx);
    editor.update_in(cx, |editor, window, cx| {
        editor.set_text(&"select 1;\n".repeat(600_000), window, cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("session-status").is_some());

    editor.update_in(cx, |editor, window, cx| {
        editor.set_text("select 1", window, cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("session-status").is_none());
}

#[gpui::test]
fn the_bars_follow_the_tab_on_screen(cx: &mut TestAppContext) {
    let (workspace, cx) = with_title_bar(cx);

    check(&workspace, Changes::Both, cx, |cx| {
        open_public(&workspace, cx);
        open_with_enter(&workspace, "users", cx);
    });
    check(&workspace, Changes::Both, cx, |cx| {
        cx.simulate_keystrokes("ctrl-w");
    });
}

#[gpui::test]
fn renaming_and_marking_the_connection_reach_both_bars(cx: &mut TestAppContext) {
    let (workspace, cx) = with_title_bar(cx);
    let dialog = open_dialog(&workspace, Some(ConnectionId(1)), cx);
    set_text(&dialog, Field::Name, "A much longer connection name", cx);
    dialog.update_in(cx, |dialog, window, cx| {
        let pick = EnvironmentPick::Choice(EnvironmentChoice::Production);
        dialog.pick_environment(pick, window, cx);
    });

    check(&workspace, Changes::Both, cx, |cx| {
        cx.simulate_keystrokes("enter");
    });
    assert!(cx.debug_bounds("title-environment").is_some());
    assert!(cx.debug_bounds("status-environment").is_some());
}

#[gpui::test]
fn theme_language_and_font_size_reach_both_bars(cx: &mut TestAppContext) {
    let (workspace, cx) = with_title_bar(cx);

    check(&workspace, Changes::Both, cx, |cx| {
        setting(&workspace, Setting::Theme(ThemeChoice::Dark), cx);
    });
    check(&workspace, Changes::Both, cx, |cx| {
        setting(&workspace, Setting::InterfaceSize(InterfaceSize::Large), cx);
    });
    check(&workspace, Changes::Both, cx, |cx| {
        setting(&workspace, Setting::Language(Language::Portuguese), cx);
    });
    check(&workspace, Changes::Both, cx, |cx| {
        setting(&workspace, Setting::Language(Language::English), cx);
    });
}

#[gpui::test]
fn the_menu_opens_moves_and_closes_in_the_title_bar(cx: &mut TestAppContext) {
    let (workspace, cx) = with_title_bar(cx);

    check(&workspace, Changes::Title, cx, |cx| {
        click("menu-button", cx)
    });
    check(&workspace, Changes::Title, cx, |cx| {
        let view = cx.debug_bounds("menu-view").expect("the menu words");
        cx.simulate_mouse_move(view.center(), None, Modifiers::none());
    });
    let open = workspace.read_with(cx, |workspace, _| workspace.open_menu_title());
    assert_eq!(open, Some("View"));
    check(&workspace, Changes::Title, cx, |cx| {
        cx.simulate_keystrokes("escape");
    });
    assert!(cx.debug_bounds("menu-view").is_none());
    check(&workspace, Changes::Title, cx, |cx| {
        cx.simulate_keystrokes("f10");
    });
    assert!(cx.debug_bounds("menu-file").is_some());
}

#[gpui::test]
fn hovering_a_bar_draws_it_and_its_menu_opens(cx: &mut TestAppContext) {
    let (workspace, cx) = with_title_bar(cx);

    check(&workspace, Changes::Title, cx, |cx| {
        let close = cx.debug_bounds("window-close").expect("a close button");
        cx.simulate_mouse_move(close.center(), None, Modifiers::none());
    });
    check(&workspace, Changes::Status, cx, |cx| {
        click("theme-choice", cx)
    });
}

#[gpui::test]
fn focus_and_window_size_draw_both_bars(cx: &mut TestAppContext) {
    let (workspace, cx) = with_title_bar(cx);
    let editor = active_editor(&workspace, cx);

    check(&workspace, Changes::Both, cx, |cx| {
        editor.update_in(cx, |_, window, cx| window.blur(cx));
    });
    check(&workspace, Changes::Both, cx, |cx| {
        cx.simulate_resize(size(px(900.), px(700.)));
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    check(&workspace, Changes::Both, cx, |cx| cx.deactivate_window());
}

#[gpui::test]
fn scrolling_the_grid_builds_neither_bar(cx: &mut TestAppContext) {
    let (workspace, cx) = with_title_bar(cx);
    run_script(&workspace, "select 100000 40", cx);
    let table = workspace.read_with(cx, |workspace, cx| workspace.result_tables(cx))[0].clone();
    let offset = |cx: &mut VisualTestContext| {
        table.read_with(cx, |table, _| {
            table.vertical_scroll_handle.0.borrow().base_handle.offset()
        })
    };
    let position = table.read_with(cx, |table, _| {
        let handle = table.vertical_scroll_handle.0.borrow();
        handle.base_handle.bounds().center()
    });
    cx.simulate_mouse_move(position, None, Modifiers::none());
    settle(cx);
    let before = draws(&workspace, cx);
    let shown = drawn(cx);
    let start = offset(cx);

    for _ in 0..5 {
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
            ..Default::default()
        });
        cx.run_until_parked();
    }

    assert!(offset(cx).y < start.y, "the grid did not scroll");
    assert_eq!(draws(&workspace, cx), before);
    // @NOTE: the replayed bars are still where they were.
    assert_eq!(drawn(cx), shown);
}
