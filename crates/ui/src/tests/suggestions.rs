//! Interaction tests of the autocomplete popup: the real keymap over the real input
//! (docs/PROJECT.md 15.1).

use gpui::{Entity, Focusable as _, Modifiers, TestAppContext, VisualTestContext};
use gpui_component::input::EditorState;

use super::{active_editor, launch, settle};
use crate::{
    editor_panel::EditorPanel,
    state::suggest::{RowKind, Status, SuggestionRow, Suggestions},
    workspace::Workspace,
};

struct Open {
    panel: Entity<EditorPanel>,
    editor: Entity<EditorState>,
}

fn write(workspace: &Entity<Workspace>, script: &str, cx: &mut VisualTestContext) -> Open {
    let panel = active_editor(workspace, cx);
    panel.update_in(cx, |panel, window, cx| {
        panel.set_text(script, window, cx);
        panel.focus(window, cx);
    });
    let editor = panel.read_with(cx, |panel, _| panel.editor().clone());
    let end = script.len();
    editor.update(cx, |editor, cx| editor.set_selected_range(end..end, cx));
    cx.run_until_parked();
    Open { panel, editor }
}

fn row(name: &str) -> SuggestionRow {
    SuggestionRow {
        kind: RowKind::Table,
        label: name.to_string(),
        matched: Vec::new(),
        detail: String::new(),
        insert: name.to_string(),
    }
}

fn rows(word: std::ops::Range<usize>, names: &[&str], highlighted: Option<usize>) -> Suggestions {
    Suggestions {
        word,
        rows: names.iter().map(|name| row(name)).collect(),
        highlighted,
        status: None,
    }
}

fn show(open: &Open, suggestions: Suggestions, cx: &mut VisualTestContext) {
    open.panel
        .update(cx, |panel, cx| panel.present(suggestions, cx));
    cx.run_until_parked();
}

/// `select * from us` with two rows for `us`, the first highlighted.
fn popup(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Open {
    let open = write(workspace, "select * from us", cx);
    show(&open, rows(14..16, &["users", "user_roles"], Some(0)), cx);
    open
}

fn text(open: &Open, cx: &mut VisualTestContext) -> String {
    open.editor
        .read_with(cx, |editor, _| editor.value().to_string())
}

fn cursor(open: &Open, cx: &mut VisualTestContext) -> usize {
    open.editor.read_with(cx, |editor, _| editor.cursor())
}

fn is_open(open: &Open, cx: &mut VisualTestContext) -> bool {
    open.panel
        .read_with(cx, |panel, _| panel.suggestions_open())
}

fn highlighted(open: &Open, cx: &mut VisualTestContext) -> Option<String> {
    open.panel
        .read_with(cx, |panel, _| panel.highlighted_suggestion())
}

fn press(keystroke: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystroke);
    cx.run_until_parked();
}

#[gpui::test]
fn tab_accepts_the_highlighted_row_or_the_first(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    press("tab", cx);
    assert_eq!(text(&open, cx), "select * from users");
    assert_eq!(cursor(&open, cx), 19);
    assert!(!is_open(&open, cx));

    let open = write(&workspace, "select * from us", cx);
    show(&open, rows(14..16, &["users", "user_roles"], None), cx);
    press("tab", cx);
    assert_eq!(text(&open, cx), "select * from users");
}

#[gpui::test]
fn enter_takes_only_a_highlighted_row(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    press("enter", cx);
    assert_eq!(text(&open, cx), "select * from users");

    let open = write(&workspace, "select * from us", cx);
    show(&open, rows(14..16, &["users"], None), cx);
    press("enter", cx);
    assert_eq!(text(&open, cx), "select * from us\n");

    let open = write(&workspace, "select * from users", cx);
    show(&open, rows(14..19, &["users"], Some(0)), cx);
    press("enter", cx);
    assert_eq!(text(&open, cx), "select * from users\n");
}

#[gpui::test]
fn up_and_down_move_the_highlight_and_stop_at_the_ends(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = write(&workspace, "select *\nfrom us\n;", cx);
    open.editor
        .update(cx, |editor, cx| editor.set_selected_range(16..16, cx));
    cx.run_until_parked();
    show(&open, rows(14..16, &["users", "user_roles"], None), cx);

    press("down", cx);
    assert_eq!(highlighted(&open, cx).as_deref(), Some("users"));
    press("down", cx);
    press("down", cx);
    assert_eq!(highlighted(&open, cx).as_deref(), Some("user_roles"));
    press("up", cx);
    press("up", cx);
    assert_eq!(highlighted(&open, cx).as_deref(), Some("users"));
    assert_eq!(cursor(&open, cx), 16);
}

#[gpui::test]
fn escape_closes_and_nothing_else_then_behaves_as_before(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    press("escape", cx);
    assert!(!is_open(&open, cx));
    assert_eq!(text(&open, cx), "select * from us");
    press("up", cx);
    assert_eq!(cursor(&open, cx), 0);
}

#[gpui::test]
fn a_reason_alone_takes_no_key_but_escape(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = write(&workspace, "select * from us", cx);
    let reason = Suggestions {
        word: 14..16,
        status: Some(Status::NoTable),
        ..Suggestions::default()
    };
    show(&open, reason.clone(), cx);
    assert!(cx.debug_bounds("suggestion-status").is_some());
    press("tab", cx);
    assert!(text(&open, cx).starts_with("select * from us "));

    let open = write(&workspace, "select * from us", cx);
    show(&open, reason.clone(), cx);
    press("enter", cx);
    assert_eq!(text(&open, cx), "select * from us\n");

    let open = write(&workspace, "select * from us", cx);
    show(&open, reason, cx);
    press("up", cx);
    assert_eq!(cursor(&open, cx), 0);

    let open = write(&workspace, "select * from us", cx);
    show(
        &open,
        Suggestions {
            word: 14..16,
            status: Some(Status::NoTable),
            ..Suggestions::default()
        },
        cx,
    );
    press("escape", cx);
    assert!(!is_open(&open, cx));
}

#[gpui::test]
fn accepting_is_one_undo_step_that_gives_the_typed_text_back(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = write(&workspace, "", cx);
    press("s e l e c t space u .", cx);
    show(&open, rows(9..9, &["email"], None), cx);

    press("tab", cx);
    assert_eq!(text(&open, cx), "select u.email");
    press("x y", cx);
    press("ctrl-z", cx);
    assert_eq!(text(&open, cx), "select u.email");
    press("ctrl-z", cx);
    assert_eq!(text(&open, cx), "select u.");
    let selection = open
        .editor
        .read_with(cx, |editor, _| editor.selected_range());
    assert_eq!(selection, 9..9);
    press("ctrl-z", cx);
    assert_ne!(text(&open, cx), "select u.email");
}

#[gpui::test]
fn accepting_in_the_middle_of_a_word_replaces_the_whole_word(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = write(&workspace, "select nick_x from t", cx);
    open.editor
        .update(cx, |editor, cx| editor.set_selected_range(9..9, cx));
    cx.run_until_parked();
    show(&open, rows(7..13, &["nickname"], Some(0)), cx);
    press("tab", cx);
    assert_eq!(text(&open, cx), "select nickname from t");
    assert_eq!(cursor(&open, cx), 15);
    press("ctrl-z", cx);
    assert_eq!(text(&open, cx), "select nick_x from t");
    assert_eq!(cursor(&open, cx), 9);
}

#[gpui::test]
fn a_click_on_a_row_accepts_it_and_the_editor_keeps_the_keyboard(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    let bounds = cx.debug_bounds("suggestion-1").expect("the second row");
    cx.simulate_click(bounds.center(), Modifiers::none());
    settle(cx);
    assert_eq!(text(&open, cx), "select * from user_roles");
    press("x", cx);
    assert_eq!(text(&open, cx), "select * from user_rolesx");
}

#[gpui::test]
fn shortcuts_close_the_popup_and_still_act(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    for keystroke in ["ctrl-enter", "alt-up", "ctrl-up", "ctrl-a"] {
        let open = popup(&workspace, cx);
        press(keystroke, cx);
        settle(cx);
        assert!(!is_open(&open, cx), "{keystroke}");
        assert_eq!(text(&open, cx), "select * from us", "{keystroke}");
    }
    let has_run = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let tab = state.tabs.active_id().expect("a tab");
        state
            .tabs
            .get(tab)
            .is_some_and(|tab| tab.last_run.is_some())
    });
    assert!(has_run, "Ctrl+Enter ran the statement");
}

#[gpui::test]
fn moving_out_of_the_word_selecting_and_clicking_close_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    press("left", cx);
    assert!(is_open(&open, cx), "still inside the word");
    press("left left", cx);
    assert!(!is_open(&open, cx));

    let open = popup(&workspace, cx);
    press("shift-left", cx);
    assert!(!is_open(&open, cx));

    let open = popup(&workspace, cx);
    let start = open
        .editor
        .read_with(cx, |editor, _| editor.range_to_bounds(&(0..1)))
        .expect("painted");
    cx.simulate_click(start.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(!is_open(&open, cx));

    // @NOTE: gpui reports a blur only in an active window.
    cx.update(|window, _| window.activate_window());
    let open = popup(&workspace, cx);
    workspace.update_in(cx, |workspace, window, cx| {
        let explorer = workspace.explorer().focus_handle(cx);
        explorer.focus(window, cx);
    });
    settle(cx);
    assert!(!is_open(&open, cx), "the explorer took the focus");
}

#[gpui::test]
fn the_side_is_chosen_when_it_opens_and_kept(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    let above = open
        .panel
        .read_with(cx, |panel, _| panel.suggestions_above());
    let first = cx.debug_bounds("suggestions").expect("drawn");
    show(&open, rows(14..16, &["users"], Some(0)), cx);
    let second = cx.debug_bounds("suggestions").expect("drawn");
    assert_eq!(
        open.panel
            .read_with(cx, |panel, _| panel.suggestions_above()),
        above
    );
    assert_eq!(first.origin.x, second.origin.x);
}

#[gpui::test]
fn late_rows_go_below_and_keep_the_highlight(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    press("down", cx);
    let late = rows(14..16, &["aaa", "users"], Some(0));
    open.panel
        .update(cx, |panel, cx| panel.present_late(late, cx));
    cx.run_until_parked();
    let labels = open
        .panel
        .read_with(cx, |panel, _| panel.suggestion_labels());
    assert_eq!(labels, ["users", "user_roles", "aaa"]);
    assert_eq!(highlighted(&open, cx).as_deref(), Some("user_roles"));
}

#[gpui::test]
fn escape_with_a_running_query_closes_the_popup_first(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = write(&workspace, "sleep", cx);
    press("ctrl-enter", cx);
    let can_cancel = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let state = workspace.state().read(cx);
            state
                .tabs
                .active_id()
                .is_some_and(|tab| state.can_cancel(tab))
        })
    };
    assert!(can_cancel(cx), "the statement runs");
    show(&open, rows(0..5, &["sleepers"], None), cx);
    press("escape", cx);
    assert!(!is_open(&open, cx));
    assert!(can_cancel(cx));
    press("escape", cx);
    settle(cx);
    assert!(!can_cancel(cx));
}
