//! Interaction tests for the editor's error underline (docs/PROJECT.md 7.1, layer 2).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use gpui::{Entity, TestAppContext, VisualTestContext};

use crate::{editor_panel::EditorPanel, tests::launch, workspace::Workspace};

fn active_editor(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<EditorPanel> {
    workspace
        .read_with(cx, |workspace, cx| workspace.active_editor(cx))
        .expect("an editor")
}

fn type_and_run(workspace: &Entity<Workspace>, script: &str, cx: &mut VisualTestContext) {
    active_editor(workspace, cx).update_in(cx, |editor, window, cx| {
        editor.set_text(script, window, cx);
        editor.focus(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-enter");
    cx.run_until_parked();
}

fn underlined(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    active_editor(workspace, cx).read_with(cx, |editor, cx| editor.underlined(cx))
}

#[gpui::test]
fn a_failed_statement_is_underlined_in_the_editor(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    type_and_run(&workspace, "select 'ção ✓';\nfail ñandú", cx);
    assert_eq!(
        underlined(&workspace, cx),
        vec![("ñandú".to_string(), "syntax error".to_string())]
    );
}

#[gpui::test]
fn editing_clears_the_underline(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    type_and_run(&workspace, "fail now", cx);
    assert_eq!(underlined(&workspace, cx).len(), 1);
    cx.simulate_input("x");
    cx.run_until_parked();
    assert!(underlined(&workspace, cx).is_empty());
    let marked = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let tab = state.tabs.active_id().expect("a tab");
        state.markers.get(tab).is_some()
    });
    assert!(!marked);
}

#[gpui::test]
fn running_again_clears_the_underline(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    type_and_run(&workspace, "select 1; fail now", cx);
    assert_eq!(underlined(&workspace, cx).len(), 1);
    // @NOTE: the text is unchanged, so only the new run can remove the underline.
    active_editor(&workspace, cx).update_in(cx, |editor, _, cx| {
        editor
            .editor()
            .clone()
            .update(cx, |state, cx| state.set_selected_range(0..8, cx));
    });
    cx.simulate_keystrokes("ctrl-enter");
    cx.run_until_parked();
    assert!(underlined(&workspace, cx).is_empty());
}
