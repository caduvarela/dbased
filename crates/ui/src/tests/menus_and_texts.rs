//! Menus, notices, the connection picker and saving over changes (docs/PROJECT.md 32.6 and
//! 32.7).

use dbased_commands::{Command, FileStamp, QueryTarget, fake::FakeCore};
use gpui::{Entity, Size, TestAppContext, VisualTestContext, px, size};

use super::{
    Sent, active_editor, click, commands, dialog_open,
    keys_and_saving::{
        active_tab, folder, keys, launch_saving, notice, results, saves, title, write,
    },
    launch, launch_on, press_key, run_script, settle,
};
use gpui_component::ActiveTheme as _;

use crate::{settings::Setting, theme::ThemeChoice, workspace::Workspace};

const SMALL_WINDOWS: [(f32, f32); 2] = [(1280., 720.), (1024., 640.)];
const MENU_WORDS: [&str; 8] = [
    "menu-file",
    "menu-edit",
    "menu-view",
    "menu-go",
    "menu-connection",
    "menu-query",
    "menu-data",
    "menu-help",
];

#[gpui::test]
fn every_menu_stays_inside_a_small_window_and_below_its_word(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    // @NOTE: our own bar on every system; it folds the words away when a menu closes.
    workspace.update(cx, |workspace, cx| workspace.force_title_bar(cx));
    settle(cx);
    for (width, height) in SMALL_WINDOWS.into_iter().chain([(800., 420.)]) {
        let window: Size<gpui::Pixels> = size(px(width), px(height));
        cx.simulate_resize(window);
        settle(cx);
        for word in MENU_WORDS {
            click("menu-button", cx);
            if word != "menu-file" {
                click(word, cx);
            }
            let word_bounds = cx.debug_bounds(word).expect("the menu word");
            let popup = cx.debug_bounds("popup").expect("the menu");

            assert!(
                popup.top() >= word_bounds.bottom(),
                "{word} at {width}x{height}"
            );
            assert!(
                popup.bottom() <= window.height,
                "{word} at {width}x{height}"
            );
            assert!(popup.left() >= px(0.), "{word} at {width}x{height}");
            assert!(popup.right() <= window.width, "{word} at {width}x{height}");
            keys("escape", cx);
        }
    }
}

#[gpui::test]
fn the_window_keeps_its_buttons_while_a_dialog_is_open(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    workspace.update(cx, |workspace, cx| workspace.force_title_bar(cx));
    run_script(&workspace, "begin", cx);
    assert!(cx.debug_bounds("dialog-window-controls").is_none());

    cx.dispatch_action(crate::actions::RenameQuery);
    settle(cx);
    assert!(dialog_open(cx));

    assert!(cx.debug_bounds("dialog-window-controls").is_some());
    // @NOTE: on Windows the system presses the button, through the area under it.
    if cfg!(not(target_os = "windows")) {
        click("window-close", cx);
        assert_eq!(
            cx.cx.windows().len(),
            1,
            "an open transaction is still asked about"
        );
        assert!(dialog_open(cx));
    }
}

#[gpui::test]
fn a_notice_leaves_on_the_next_run_and_on_escape(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    write(&workspace, "select 1", cx);
    let show = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
        workspace.update(cx, |workspace, cx| {
            workspace.state().update(cx, |state, cx| {
                state.show_notice("it went wrong".to_string());
                cx.notify();
            });
        });
        settle(cx);
        assert!(notice(workspace, cx).is_some());
    };

    show(&workspace, cx);
    keys("ctrl-enter", cx);
    assert_eq!(notice(&workspace, cx), None);

    show(&workspace, cx);
    keys("escape", cx);
    assert_eq!(notice(&workspace, cx), None);

    show(&workspace, cx);
    click("notice", cx);
    assert_eq!(notice(&workspace, cx), None);
}

fn picker_open(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    let editor = active_editor(workspace, cx);
    editor.read_with(cx, |editor, _| editor.connection_picker_is_open())
}

#[gpui::test]
fn ctrl_l_picks_the_tabs_connection_from_the_keyboard(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    write(&workspace, "select 1", cx);
    let connection = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            workspace.state().read(cx).active_connection()
        })
    };
    let before = connection(&workspace, cx);

    keys("ctrl-l", cx);
    assert!(picker_open(&workspace, cx));
    assert!(cx.debug_bounds("connection-list").is_some());
    keys("down enter", cx);

    assert!(!picker_open(&workspace, cx));
    assert_ne!(connection(&workspace, cx), before);

    keys("ctrl-l", cx);
    keys("escape", cx);
    assert!(!picker_open(&workspace, cx));
    let editor = active_editor(&workspace, cx);
    let focused = editor.update_in(cx, |editor, window, cx| {
        let state = editor.editor().read(cx);
        gpui::Focusable::focus_handle(state, cx).is_focused(window)
    });
    assert!(focused, "the editor has the keyboard again");
}

fn save_attempts(sent: &Sent) -> usize {
    saves(sent).len()
}

/// A query tab saved once, which then believes the file holds something else, as it would
/// after another program wrote to it.
fn changed_outside(cx: &mut TestAppContext) -> (Entity<Workspace>, Sent, &mut VisualTestContext) {
    let (workspace, sent, cx) = launch_saving(FakeCore::new(), cx);
    keys("ctrl-s", cx);
    let tab = active_tab(&workspace, cx);
    workspace.update(cx, |workspace, cx| {
        workspace.state().update(cx, |state, _| {
            let model = state.tabs.get_mut(tab).expect("the tab");
            model.file_stamp = Some(FileStamp::of(b"written by someone else"));
        });
    });
    write(&workspace, "select 2", cx);
    keys("ctrl-s", cx);
    assert!(dialog_open(cx), "it asks before overwriting");
    (workspace, sent, cx)
}

#[gpui::test]
fn saving_over_a_changed_file_asks_and_enter_writes_nothing(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = changed_outside(cx);

    press_key("enter", cx);

    assert!(!dialog_open(cx));
    assert_eq!(save_attempts(&sent), 2);
    assert_eq!(title(&workspace, cx), "Query 1");
}

#[gpui::test]
fn overwriting_is_one_more_save_with_nothing_expected(cx: &mut TestAppContext) {
    let (_, sent, cx) = changed_outside(cx);

    click("accept-question", cx);

    let file = QueryTarget::File {
        file: folder().join("Query 1.sql"),
        expected: None,
    };
    assert!(!dialog_open(cx));
    assert_eq!(saves(&sent)[2], (file, "select 2".to_string()));
}

#[gpui::test]
fn saving_a_copy_leaves_the_changed_file_alone(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = changed_outside(cx);

    click("other-question", cx);

    let copy = QueryTarget::New {
        folder: folder(),
        name: "Query 1".to_string(),
    };
    assert_eq!(saves(&sent)[2], (copy, "select 2".to_string()));
    assert_eq!(title(&workspace, cx), "Query 1 (2)");
}

#[gpui::test]
fn a_deleted_file_is_asked_about_too(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_saving(FakeCore::new(), cx);
    let tab = active_tab(&workspace, cx);
    workspace.update(cx, |workspace, cx| {
        workspace.state().update(cx, |state, _| {
            let model = state.tabs.get_mut(tab).expect("the tab");
            model.saved_to(folder().join("gone.sql"), Some(FileStamp::of(b"old")));
        });
    });

    keys("ctrl-s", cx);

    assert!(dialog_open(cx));
    assert_eq!(save_attempts(&sent), 1);
}

#[gpui::test]
fn kept_results_survive_a_plain_run(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let titles = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
        let shown = results(workspace, cx).into_iter().map(|(_, title)| title);
        shown.collect::<Vec<_>>()
    };
    write(&workspace, "select 1", cx);
    keys("ctrl-enter", cx);
    keys("ctrl-\\", cx);
    assert_eq!(titles(&workspace, cx).len(), 2);
    let kept = results(&workspace, cx)[1].0;

    keys("ctrl-enter", cx);

    let shown = results(&workspace, cx);
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0].0, kept, "the kept one is still there");
    keys("ctrl-enter", cx);
    assert_eq!(results(&workspace, cx)[0].0, kept);
    assert_eq!(results(&workspace, cx).len(), 2);
}

#[gpui::test]
fn opening_the_picker_sends_nothing(cx: &mut TestAppContext) {
    let (_, sent, cx) = launch_on(FakeCore::new(), cx);
    let before = commands(&sent).len();

    keys("ctrl-l", cx);
    keys("escape", cx);

    let after = commands(&sent).into_iter().skip(before);
    assert!(
        !after
            .into_iter()
            .any(|command| matches!(command, Command::OpenTab { .. }))
    );
}

#[gpui::test]
fn focus_is_drawn_on_the_control_and_never_around_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let outer_band = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.theme().focus_ring);
    assert!(!outer_band(cx));

    workspace.update_in(cx, |workspace, window, cx| {
        workspace.change_setting(Setting::Theme(ThemeChoice::Light), window, cx);
    });
    settle(cx);

    assert!(!outer_band(cx), "loading a theme again keeps it off");
}
