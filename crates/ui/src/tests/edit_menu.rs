//! The clipboard and history entries of the Edit menu, and Ctrl+C on the grids.

use gpui::{ClipboardItem, Entity, Focusable as _, TestAppContext, VisualTestContext};

use super::{
    active_editor, browse_ids, launch, open_public, open_with_enter, panel, run_script, settle,
};
use crate::{registry::ActionId, workspace::Workspace};

const HISTORY_AND_CLIPBOARD: [ActionId; 6] = [
    ActionId::Undo,
    ActionId::Redo,
    ActionId::Cut,
    ActionId::Copy,
    ActionId::Paste,
    ActionId::SelectAll,
];

fn enabled(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<ActionId> {
    workspace.update_in(cx, |workspace, window, cx| {
        let edit = workspace.edit_targets(window, cx);
        HISTORY_AND_CLIPBOARD
            .into_iter()
            .filter(|id| workspace.entry_state(*id, edit, cx).enabled)
            .collect()
    })
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

fn editor_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    active_editor(workspace, cx).read_with(cx, |editor, cx| {
        editor.editor().read(cx).value().to_string()
    })
}

fn choose_from_edit_menu(downs: usize, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("f10 right");
    for _ in 0..downs {
        cx.simulate_keystrokes("down");
    }
    cx.simulate_keystrokes("enter");
    settle(cx);
}

fn type_in_editor(workspace: &Entity<Workspace>, text: &str, cx: &mut VisualTestContext) {
    active_editor(workspace, cx).update_in(cx, |editor, window, cx| editor.focus(window, cx));
    cx.run_until_parked();
    cx.simulate_input(text);
    settle(cx);
}

#[gpui::test]
fn an_empty_editor_offers_no_copy_and_no_select_all(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);

    assert_eq!(enabled(&workspace, cx), [ActionId::Undo, ActionId::Redo]);
}

#[gpui::test]
fn a_selection_in_the_editor_can_be_cut_and_copied(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    cx.write_to_clipboard(ClipboardItem::new_string("7".to_string()));
    type_in_editor(&workspace, "select 1", cx);
    cx.simulate_keystrokes("ctrl-a");
    settle(cx);

    assert_eq!(enabled(&workspace, cx), HISTORY_AND_CLIPBOARD);
}

#[gpui::test]
fn the_menu_entries_act_on_the_editor(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    type_in_editor(&workspace, "select 1", cx);

    // @NOTE: the arrows skip disabled entries. With no selection and no clipboard text,
    // Select all is the third one; with a selection, Copy is the fourth and Cut the third.
    choose_from_edit_menu(3, cx);
    choose_from_edit_menu(4, cx);

    assert_eq!(clipboard(cx).as_deref(), Some("select 1"));

    choose_from_edit_menu(3, cx);
    assert_eq!(editor_text(&workspace, cx), "");
}

#[gpui::test]
fn ctrl_c_on_a_result_cell_copies_its_value(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 3", cx);
    let table = workspace.read_with(cx, |workspace, cx| {
        workspace.result_tables(cx).first().cloned()
    });
    let table = table.expect("a result grid");
    table.update_in(cx, |table, window, cx| {
        table.set_selected_cell(1, 0, cx);
        table.focus_handle(cx).focus(window, cx);
    });
    settle(cx);
    let shown = table.read_with(cx, |table, cx| table.delegate(cx).cell_text(1, 0, cx));

    // @NOTE: the library's table cannot select everything.
    let mut expected = vec![ActionId::Copy, ActionId::SelectAll];
    expected.truncate(if cfg!(feature = "table-grid") { 1 } else { 2 });
    assert_eq!(enabled(&workspace, cx), expected);
    cx.simulate_keystrokes("ctrl-c");
    settle(cx);

    assert_eq!(clipboard(cx), Some(shown));
}

#[gpui::test]
fn ctrl_c_on_a_browse_cell_copies_the_staged_value(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    settle(cx);
    let browse = browse_ids(&workspace, cx)[0];
    let table = panel(&workspace, browse, cx)
        .read_with(cx, |panel, _| panel.table().cloned())
        .expect("a grid");
    table.update_in(cx, |table, window, cx| {
        table.set_selected_cell(0, 1, cx);
        table.focus_handle(cx).focus(window, cx);
    });
    settle(cx);

    cx.simulate_keystrokes("ctrl-c");
    settle(cx);
    let loaded = clipboard(cx).expect("the loaded value");
    assert!(!loaded.is_empty());

    cx.simulate_keystrokes("f2");
    settle(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("renamed");
    cx.simulate_keystrokes("enter");
    settle(cx);
    table.update_in(cx, |table, window, cx| {
        table.set_selected_cell(0, 1, cx);
        table.focus_handle(cx).focus(window, cx);
    });
    cx.simulate_keystrokes("ctrl-c");
    settle(cx);
    assert_eq!(clipboard(cx).as_deref(), Some("renamed"));
}
