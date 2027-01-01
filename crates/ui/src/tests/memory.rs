//! What closing something frees: a tab, a result, a dialog or the window that stays alive
//! is memory the app never gets back.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gpui::{
    Context, Global, IntoElement, Render, TestAppContext, VisualTestContext, WeakEntity, Window,
    div,
};

use super::*;
use crate::results_panel::ResultPanel;

/// Typed, and everything it starts let through.
fn keys(typed: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(typed);
    settle(cx);
}

#[gpui::test]
fn closing_an_editor_tab_frees_its_panel(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    settle(cx);
    keys("ctrl-t", cx);
    let tabs = tab_count(&workspace, cx);
    let editor = active_editor(&workspace, cx).downgrade();

    keys("ctrl-w", cx);

    assert_eq!(tab_count(&workspace, cx), tabs - 1);
    editor.assert_released();
}

#[gpui::test]
fn running_again_and_closing_the_tab_free_the_results(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    settle(cx);
    keys("ctrl-t", cx);
    let first = result_of(&workspace, cx);

    let second = result_of(&workspace, cx);
    keys("ctrl-w", cx);

    first.assert_released();
    second.assert_released();
}

/// Runs a query in the active tab and gives the panel of its result.
fn result_of(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> WeakEntity<ResultPanel> {
    run_script(workspace, "select * from users", cx);
    let result = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state
            .tabs
            .active()
            .and_then(|tab| tab.results.first().copied())
    });
    let result = result.expect("the script has a result");
    workspace
        .read_with(cx, |workspace, cx| workspace.result_panel(result, cx))
        .expect("a result panel")
        .downgrade()
}

#[gpui::test]
fn closing_a_table_tab_frees_its_panel_and_structure_views(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    settle(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    settle(cx);
    let browse = browse_ids(&workspace, cx)[0];
    let table = panel(&workspace, browse, cx);
    let details = table.read_with(cx, |panel, _| panel.details().downgrade());
    // @NOTE: shadowing would keep the strong handle until the end of the test.
    let weak_table = table.downgrade();
    drop(table);

    keys("ctrl-w", cx);

    assert!(browse_ids(&workspace, cx).is_empty());
    weak_table.assert_released();
    details.assert_released();
}

#[gpui::test]
fn closing_a_dialog_frees_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    settle(cx);
    let dialog = open_dialog(&workspace, None, cx).downgrade();

    keys("escape", cx);

    assert!(!dialog_open(cx));
    dialog.assert_released();
}

#[gpui::test]
fn closing_the_window_frees_the_workspace(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    settle(cx);
    run_script(&workspace, "select * from users", cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    settle(cx);
    let weak = workspace.downgrade();
    drop(workspace);

    cx.update(|window, _| window.remove_window());
    settle(cx);

    weak.assert_released();
}

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

struct Freed(Arc<AtomicBool>);

impl Global for Freed {}

impl Drop for Freed {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[gpui::test]
fn the_app_of_a_test_with_a_window_is_freed_at_its_end(cx: &mut TestAppContext) {
    let freed = Arc::new(AtomicBool::new(false));
    let mut other = cx.new_app();
    other.update(|cx| cx.set_global(Freed(freed.clone())));
    release_app_at_end(&other);
    other.add_window_view(|_, _| Blank);
    drop(other);
    assert!(!freed.load(Ordering::SeqCst), "the window keeps the app");

    // @NOTE: what the test macro does last.
    cx.dispatcher.drain_tasks();

    assert!(freed.load(Ordering::SeqCst));
}
