//! Next, previous and close tab through the real keymap (docs/PROJECT.md 9.4).

use dbased_commands::{BrowseId, EditValue, TabId};
use gpui::Focusable as _;
use gpui::{Entity, TestAppContext, VisualTestContext, px};
use gpui_component::{
    Placement,
    dock::{DockPlacement, InsertTarget, PaneRef, PanelId},
};

use super::{
    active_editor, browse_ids, dialog_open, launch, open_public, open_with_enter, panel,
    run_script, settle, tab_count,
};
use crate::{state::RowRef, workspace::Workspace};

/// The tab on screen: an editor's, or a table's or routine's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Query(TabId),
    Object(BrowseId),
}

fn keys(keystrokes: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystrokes);
    settle(cx);
}

fn shown(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<Shown> {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        if let Some(object) = state.browses.active() {
            return Some(Shown::Object(object));
        }
        state.tabs.active_id().map(Shown::Query)
    })
}

/// Whether the keyboard is in the tab on screen.
fn shown_has_keyboard(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    let shown = shown(workspace, cx);
    let workspace = workspace.clone();
    cx.update(|window, cx| {
        let workspace = workspace.read(cx);
        match shown {
            Some(Shown::Query(tab)) => workspace
                .editor_for(tab, cx)
                .is_some_and(|panel| panel.read(cx).is_focused(window, cx)),
            Some(Shown::Object(object)) => workspace
                .browse_panel(object, cx)
                .is_some_and(|panel| panel.read(cx).has_keyboard(window, cx)),
            None => false,
        }
    })
}

/// Opens query tabs until there are `count`, returning what each shows in strip order.
fn queries(workspace: &Entity<Workspace>, count: usize, cx: &mut VisualTestContext) -> Vec<Shown> {
    let mut tabs: Vec<Shown> = shown(workspace, cx).into_iter().collect();
    while tabs.len() < count {
        keys("ctrl-t", cx);
        tabs.extend(shown(workspace, cx));
    }
    tabs
}

fn text_of(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    let editor = active_editor(workspace, cx);
    let state = editor.read_with(cx, |editor, _| editor.editor().clone());
    state.read_with(cx, |state, _| state.value().to_string())
}

#[gpui::test]
fn ctrl_tab_walks_the_strip_in_order_and_wraps_both_ways(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tabs = queries(&workspace, 3, cx);

    // @NOTE: the last one is on screen, so the next wraps to the first.
    for expected in [tabs[0], tabs[1], tabs[2], tabs[0]] {
        keys("ctrl-tab", cx);
        assert_eq!(shown(&workspace, cx), Some(expected));
        assert!(shown_has_keyboard(&workspace, cx));
    }
    for expected in [tabs[2], tabs[1], tabs[0], tabs[2]] {
        keys("ctrl-shift-tab", cx);
        assert_eq!(shown(&workspace, cx), Some(expected));
        assert!(shown_has_keyboard(&workspace, cx));
    }
    cx.simulate_input("typed here");
    settle(cx);
    assert_eq!(text_of(&workspace, cx), "typed here");
}

#[gpui::test]
fn holding_the_key_lands_where_the_presses_add_up_to(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tabs = queries(&workspace, 4, cx);

    cx.simulate_keystrokes("ctrl-tab ctrl-tab ctrl-tab");
    settle(cx);

    assert_eq!(shown(&workspace, cx), Some(tabs[2]));
    assert!(shown_has_keyboard(&workspace, cx));
}

#[gpui::test]
fn with_one_tab_or_none_nothing_happens(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let only = shown(&workspace, cx);
    for keystroke in ["ctrl-tab", "ctrl-shift-tab"] {
        keys(keystroke, cx);
        assert_eq!(shown(&workspace, cx), only);
        assert!(shown_has_keyboard(&workspace, cx));
    }
    keys("ctrl-w", cx);
    keys("ctrl-tab", cx);
    keys("ctrl-shift-tab", cx);
    assert_eq!(shown(&workspace, cx), None);
    assert_eq!(tab_count(&workspace, cx), 0);
}

#[gpui::test]
fn tables_and_queries_take_turns_from_grid_explorer_and_results(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let query = shown(&workspace, cx).expect("a query tab");
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let users = Shown::Object(browse_ids(&workspace, cx)[0]);
    assert!(shown_has_keyboard(&workspace, cx), "the grid has it");

    keys("ctrl-tab", cx);
    assert_eq!(shown(&workspace, cx), Some(query));
    assert!(shown_has_keyboard(&workspace, cx));

    keys("ctrl-shift-e", cx);
    keys("ctrl-shift-tab", cx);
    assert_eq!(shown(&workspace, cx), Some(users));
    assert!(shown_has_keyboard(&workspace, cx), "out of the explorer");

    keys("ctrl-tab", cx);
    run_script(&workspace, "select 1", cx);
    keys("ctrl-2", cx);
    assert!(!shown_has_keyboard(&workspace, cx), "the results have it");
    keys("ctrl-tab", cx);
    assert_eq!(shown(&workspace, cx), Some(users));
    assert!(shown_has_keyboard(&workspace, cx));
}

#[gpui::test]
fn a_cell_being_edited_is_staged_on_the_way_out(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let query = shown(&workspace, cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    let users = panel(&workspace, browse, cx);
    let grid = users.read_with(cx, |panel, _| panel.table().expect("a grid").clone());
    grid.update(cx, |grid, cx| grid.set_selected_cell(0, 1, cx));
    users.update_in(cx, |panel, window, cx| panel.focus(window, cx));
    cx.run_until_parked();
    keys("f2", cx);
    cx.simulate_input("!");

    keys("ctrl-tab", cx);

    assert_eq!(shown(&workspace, cx), query);
    assert!(shown_has_keyboard(&workspace, cx));
    assert!(!users.read_with(cx, |panel, _| panel.is_editing()));
    let value = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let model = state.browse(browse).expect("a browse");
        model.staging.value(RowRef::Loaded(0), 1).cloned()
    });
    assert_eq!(
        value,
        Some(EditValue::Text("user1@example.com!".to_string()))
    );

    // @NOTE: the second binding asks exactly as Ctrl+W does.
    keys("ctrl-tab", cx);
    keys("ctrl-shift-w", cx);
    assert!(dialog_open(cx));
    assert_eq!(browse_ids(&workspace, cx), vec![browse]);
}

#[gpui::test]
fn an_open_dialog_keeps_the_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tabs = queries(&workspace, 2, cx);
    keys("ctrl-shift-n", cx);
    assert!(dialog_open(cx));

    keys("ctrl-tab", cx);
    keys("ctrl-shift-tab", cx);

    assert!(dialog_open(cx));
    assert_eq!(shown(&workspace, cx), Some(tabs[1]));
    keys("escape", cx);
    keys("ctrl-tab", cx);
    assert_eq!(shown(&workspace, cx), Some(tabs[0]));
}

#[gpui::test]
fn the_suggestion_menu_gives_way_and_plain_tab_stays_the_editors(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tabs = queries(&workspace, 2, cx);
    keys("tab", cx);
    assert_eq!(shown(&workspace, cx), Some(tabs[1]));
    let indented = text_of(&workspace, cx);
    assert!(!indented.is_empty(), "Tab indents");
    keys("shift-tab", cx);
    assert_eq!(text_of(&workspace, cx), "");

    let editor = active_editor(&workspace, cx);
    cx.simulate_input("sel");
    keys("ctrl-space", cx);
    assert!(editor.read_with(cx, |editor, _| editor.suggestions_open()));

    keys("ctrl-tab", cx);

    assert_eq!(shown(&workspace, cx), Some(tabs[0]));
    assert!(shown_has_keyboard(&workspace, cx));
    assert!(!editor.read_with(cx, |editor, _| editor.suggestions_open()));
}

#[gpui::test]
fn the_palette_runs_next_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tabs = queries(&workspace, 2, cx);
    keys("ctrl-shift-p", cx);
    cx.simulate_input("next tab");
    cx.run_until_parked();

    keys("enter", cx);

    assert_eq!(shown(&workspace, cx), Some(tabs[0]));
    assert!(shown_has_keyboard(&workspace, cx));
}

#[gpui::test]
fn ctrl_shift_w_closes_the_active_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tabs = queries(&workspace, 2, cx);

    keys("ctrl-shift-w", cx);

    assert_eq!(tab_count(&workspace, cx), 1);
    assert_eq!(shown(&workspace, cx), Some(tabs[0]));
    keys("ctrl-shift-w", cx);
    assert_eq!(tab_count(&workspace, cx), 0);
}

fn center_panels(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<PanelId> {
    workspace.read_with(cx, |workspace, cx| {
        let dock = workspace.dock().read(cx);
        let tree = dock.layout(DockPlacement::Center).expect("a center");
        tree.panels().collect()
    })
}

/// Drags the tab at `index` into a group of its own, right of the rest.
fn split_off(workspace: &Entity<Workspace>, index: usize, cx: &mut VisualTestContext) {
    let panel = center_panels(workspace, cx)[index];
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.dock().clone().update(cx, |dock, cx| {
            let tree = dock.layout(DockPlacement::Center).expect("a center");
            let node = tree.find_panel_node(panel).expect("a group");
            let target = InsertTarget::Split {
                node,
                placement: Placement::Right,
                size: None,
            };
            dock.move_panel(panel, target, window, cx);
        });
    });
    settle(cx);
    let split = workspace.read_with(cx, |workspace, cx| {
        let dock = workspace.dock().read(cx);
        let tree = dock.layout(DockPlacement::Center).expect("a center");
        matches!(tree.root().kind(), PaneRef::Split { .. })
    });
    assert!(split, "the center is split");
}

#[gpui::test]
fn a_split_group_cycles_its_own_tabs_and_a_lone_one_steps_across(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tabs = queries(&workspace, 3, cx);
    split_off(&workspace, 2, cx);
    let Shown::Query(first) = tabs[0] else {
        panic!("a query tab");
    };
    let editor = workspace
        .read_with(cx, |workspace, cx| workspace.editor_for(first, cx))
        .expect("an editor");
    keys("ctrl-1", cx);
    // @NOTE: a click in the left split, on the tab it then shows.
    let panel = center_panels(&workspace, cx)[0];
    workspace.update_in(cx, |workspace, window, cx| {
        let dock = workspace.dock().clone();
        dock.update(cx, |dock, cx| dock.select_panel(panel, window, cx));
    });
    settle(cx);
    editor.update_in(cx, |editor, window, cx| editor.focus(window, cx));
    cx.run_until_parked();

    for expected in [tabs[1], tabs[0], tabs[1]] {
        keys("ctrl-tab", cx);
        assert_eq!(shown(&workspace, cx), Some(expected));
        assert!(shown_has_keyboard(&workspace, cx));
    }

    // @NOTE: the lone tab of the right split, picked without the state being told.
    let Shown::Query(lone) = tabs[2] else {
        panic!("a query tab");
    };
    let alone = workspace
        .read_with(cx, |workspace, cx| workspace.editor_for(lone, cx))
        .expect("an editor");
    alone.update_in(cx, |editor, window, cx| editor.focus(window, cx));
    cx.run_until_parked();
    keys("ctrl-tab", cx);
    assert_eq!(shown(&workspace, cx), Some(tabs[1]));
    assert!(shown_has_keyboard(&workspace, cx));
}

#[gpui::test]
fn closing_in_a_split_closes_the_tab_being_typed_in(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tabs = queries(&workspace, 3, cx);
    split_off(&workspace, 2, cx);
    let left = center_panels(&workspace, cx)[0];
    workspace.update_in(cx, |workspace, window, cx| {
        let dock = workspace.dock().clone();
        dock.update(cx, |dock, cx| dock.select_panel(left, window, cx));
    });
    settle(cx);
    let Shown::Query(lone) = tabs[2] else {
        panic!("a query tab");
    };
    let editor = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| workspace.editor_for(lone, cx))
    };
    // @NOTE: the right split, typed in without the state being told.
    let typed_in = editor(&workspace, cx).expect("an editor");
    typed_in.update_in(cx, |editor, window, cx| editor.focus(window, cx));
    cx.run_until_parked();
    assert_eq!(shown(&workspace, cx), Some(tabs[0]));

    keys("ctrl-w", cx);
    assert!(editor(&workspace, cx).is_none());
    assert_eq!(center_panels(&workspace, cx).len(), 2);
}

#[gpui::test]
fn the_tab_reached_is_scrolled_into_the_strip(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tabs = queries(&workspace, 30, cx);
    keys("ctrl-tab", cx);
    assert_eq!(shown(&workspace, cx), Some(tabs[0]));
    let window_width = cx.update(|window, _| window.viewport_size().width);
    let first = cx.debug_bounds("dock-tab-0").expect("the first tab");
    assert!(
        first.left() >= px(0.0) && first.right() <= window_width,
        "{first:?}"
    );

    keys("ctrl-shift-tab", cx);
    let last = cx.debug_bounds("dock-tab-29").expect("the last tab");
    assert!(
        last.left() >= px(0.0) && last.right() <= window_width,
        "{last:?}"
    );
}

#[gpui::test]
fn a_tab_dragged_into_a_split_takes_the_keyboard(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tabs = queries(&workspace, 3, cx);

    split_off(&workspace, 2, cx);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();

    let Shown::Query(dragged) = tabs[2] else {
        panic!("a query tab");
    };
    let editor = workspace
        .read_with(cx, |workspace, cx| workspace.editor_for(dragged, cx))
        .expect("an editor");
    let typing = editor.update_in(cx, |editor, window, cx| {
        editor.editor().read(cx).focus_handle(cx).is_focused(window)
    });
    assert!(typing, "typing goes to the dragged tab");
    assert_eq!(shown(&workspace, cx), Some(tabs[2]));
}
