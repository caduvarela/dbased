//! Several cursors through the real keymap (docs/PROJECT.md 30.3, 30.4 and the acceptance
//! list of 30.7).

use dbased_commands::{Command, ExecuteTarget, LimitKey, fake::FakeCore};
use gpui::{Entity, TestAppContext, VisualTestContext};
use gpui_component::input::EditorState;

use super::{Sent, active_editor, commands, dialog_open, launch, launch_on, press_key, settle};
use crate::{state::TabStatus, workspace::Workspace};

const SCRIPT: &str = "select id, id_2\nfrom grid\nwhere id > 0\n  and id < 9";

/// Puts `script` in the editor with a cursor at `cursor`.
fn write(
    workspace: &Entity<Workspace>,
    script: &str,
    cursor: usize,
    cx: &mut VisualTestContext,
) -> Entity<EditorState> {
    let panel = active_editor(workspace, cx);
    panel.update_in(cx, |panel, window, cx| {
        panel.set_text(script, window, cx);
        panel.focus(window, cx);
    });
    let editor = panel.read_with(cx, |panel, _| panel.editor().clone());
    put_cursor(&editor, cursor, cx);
    editor
}

fn put_cursor(editor: &Entity<EditorState>, offset: usize, cx: &mut VisualTestContext) {
    editor.update(cx, |editor, cx| {
        editor.set_selected_range(offset..offset, cx)
    });
    cx.run_until_parked();
}

fn put_cursors(editor: &Entity<EditorState>, offsets: &[usize], cx: &mut VisualTestContext) {
    let selections = offsets.iter().map(|at| (*at..*at, false)).collect();
    editor.update(cx, |editor, cx| editor.set_selections(selections, cx));
    cx.run_until_parked();
}

fn press(keystroke: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystroke);
    cx.run_until_parked();
}

fn type_text(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

fn text(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| editor.value().to_string())
}

/// Where each selection starts, the first one first.
fn starts(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> Vec<usize> {
    editor.read_with(cx, |editor, _| {
        let selections = editor.selections();
        selections.iter().map(|(range, _)| range.start).collect()
    })
}

fn count(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> usize {
    starts(editor, cx).len()
}

fn status_shows_cursors(cx: &mut VisualTestContext) -> bool {
    settle(cx);
    cx.debug_bounds("status-cursors").is_some()
}

#[gpui::test]
fn ctrl_d_takes_the_word_then_the_next_ones_and_each_edit_is_one_undo(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, SCRIPT, 8, cx);
    assert!(!status_shows_cursors(cx));

    press("ctrl-d", cx);
    assert_eq!(starts(&editor, cx), [7]);
    assert!(!status_shows_cursors(cx));
    press("ctrl-d", cx);
    press("ctrl-d", cx);
    // Whole words only: neither `id_2` nor `grid`.
    assert_eq!(starts(&editor, cx), [7, 32, 45]);
    assert!(status_shows_cursors(cx));

    type_text("user_id", cx);
    let renamed = SCRIPT
        .replace("id,", "user_id,")
        .replace("id >", "user_id >");
    assert_eq!(text(&editor, cx), renamed.replace("id <", "user_id <"));

    // As with one cursor, what replaced the selection is a step of its own.
    press("ctrl-z", cx);
    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), SCRIPT);
    assert_eq!(starts(&editor, cx), [7, 32, 45]);
    assert!(status_shows_cursors(cx));

    // Undo brought the cursors back, and Up still moves all of them.
    press("up", cx);
    assert_eq!(count(&editor, cx), 3);
    press("escape", cx);
    assert_eq!(count(&editor, cx), 1);
    assert!(!status_shows_cursors(cx));
}

#[gpui::test]
fn skip_undo_last_cursor_and_select_all(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, "x x x x", 0, cx);

    press("ctrl-d", cx);
    press("ctrl-d", cx);
    press("shift-alt-d", cx);
    assert_eq!(starts(&editor, cx), [0, 4]);
    press("ctrl-u", cx);
    assert_eq!(starts(&editor, cx), [0, 2]);
    press("ctrl-u", cx);
    assert_eq!(starts(&editor, cx), [0]);

    put_cursor(&editor, 4, cx);
    press("ctrl-shift-l", cx);
    assert_eq!(starts(&editor, cx), [4, 0, 2, 6]);
    press("ctrl-u", cx);
    assert_eq!(starts(&editor, cx), [4]);
    assert_eq!(text(&editor, cx), "x x x x");
}

#[gpui::test]
fn over_the_limit_nothing_is_selected_and_it_is_said(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = "x ".repeat(1_200);
    let editor = write(&workspace, &script, 0, cx);
    workspace.update(cx, |workspace, cx| {
        let state = workspace.state().clone();
        state.update(cx, |state, _| state.limits.set(LimitKey::Cursors, 10));
    });

    press("ctrl-shift-l", cx);

    assert_eq!(count(&editor, cx), 1);
    let notice = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    });
    assert_eq!(
        notice.as_deref(),
        Some("1,200 occurrences; the limit is 10. Replace (Ctrl+H) changes them all.")
    );
}

#[gpui::test]
fn the_search_field_ignores_the_keys(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, "id id", 0, cx);
    press("ctrl-f", cx);
    let panel = active_editor(&workspace, cx);
    assert!(!panel.update_in(cx, |panel, window, cx| panel.is_focused(window, cx)));
    let before = editor.read_with(cx, |editor, _| editor.selections());

    for keys in ["ctrl-d", "shift-alt-d", "ctrl-shift-l", "ctrl-u"] {
        press(keys, cx);
        let after = editor.read_with(cx, |editor, _| editor.selections());
        assert_eq!(after, before, "{keys}");
    }
}

#[gpui::test]
fn ctrl_backspace_and_ctrl_left_stop_at_the_dot_at_every_cursor(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = "a.id, b";
    for cursors in [[4, 7], [7, 4]] {
        let editor = write(&workspace, script, 0, cx);
        put_cursors(&editor, &cursors, cx);
        press("ctrl-backspace", cx);
        assert_eq!(text(&editor, cx), "a., ", "{cursors:?}");
        press("ctrl-z", cx);
        assert_eq!(text(&editor, cx), script);
        assert_eq!(count(&editor, cx), 2);

        put_cursors(&editor, &cursors, cx);
        press("ctrl-left", cx);
        let mut moved = starts(&editor, cx);
        moved.sort_unstable();
        assert_eq!(moved, [2, 6], "{cursors:?}");
    }
}

#[gpui::test]
fn line_commands_act_at_every_cursor_and_undo_in_one_step(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = "aa\nbb\ncc\ndd";
    let editor = write(&workspace, script, 0, cx);

    for (keys, expected, cursors) in [
        ("ctrl-down", "bb\naa\ndd\ncc", [4, 10]),
        ("shift-alt-down", "aa\naa\nbb\ncc\ncc\ndd", [4, 13]),
        ("shift-alt-up", "aa\naa\nbb\ncc\ncc\ndd", [1, 10]),
        ("ctrl-/", "-- aa\nbb\n-- cc\ndd", [4, 13]),
    ] {
        let editor = write(&workspace, script, 0, cx);
        put_cursors(&editor, &[1, 7], cx);
        press(keys, cx);
        assert_eq!(text(&editor, cx), expected, "{keys}");
        assert_eq!(starts(&editor, cx), cursors, "{keys}");
        press("ctrl-z", cx);
        assert_eq!(text(&editor, cx), script, "{keys}");
        assert_eq!(starts(&editor, cx), [1, 7], "{keys}");
    }

    // Twice: two steps to undo.
    put_cursors(&editor, &[1], cx);
    let editor = write(&workspace, script, 0, cx);
    put_cursors(&editor, &[1, 7], cx);
    press("ctrl-/", cx);
    press("ctrl-/", cx);
    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), "-- aa\nbb\n-- cc\ndd");
    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), script);
}

#[gpui::test]
fn suggestions_stay_closed_until_ctrl_space_leaves_one_cursor(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, "select  from a;\nselect  from b;", 0, cx);
    put_cursors(&editor, &[7, 23], cx);
    let panel = active_editor(&workspace, cx);

    type_text("s", cx);
    assert!(!panel.read_with(cx, |panel, _| panel.suggestions_open()));
    assert_eq!(count(&editor, cx), 2);

    press("ctrl-space", cx);
    assert_eq!(count(&editor, cx), 1);
}

#[gpui::test]
fn a_name_is_inserted_once(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, "a  b", 0, cx);
    put_cursors(&editor, &[2, 4], cx);

    active_editor(&workspace, cx).update_in(cx, |panel, window, cx| {
        panel.insert("users", window, cx);
    });
    cx.run_until_parked();

    assert_eq!(text(&editor, cx), "a users b");
    assert_eq!(count(&editor, cx), 1);
}

#[gpui::test]
fn folding_is_back_with_one_cursor_and_untouched_blocks_follow_the_text(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = "-- id\n\n-- id\n\nselect (\n  select 2\n) as b;";
    let editor = write(&workspace, script, 3, cx);
    settle(cx);
    let blocks = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| {
            let candidates = editor.fold_candidates();
            let lines = candidates
                .iter()
                .map(|fold| (fold.start_line, fold.end_line));
            lines.collect::<Vec<_>>()
        })
    };
    let before = blocks(cx);
    assert!(!before.is_empty());

    press("ctrl-d", cx);
    press("ctrl-d", cx);
    assert_eq!(count(&editor, cx), 2);
    press("end", cx);
    press("enter", cx);
    press("escape", cx);
    settle(cx);

    let moved: Vec<_> = before.iter().map(|(from, to)| (from + 2, to + 2)).collect();
    assert_eq!(blocks(cx), moved);
}

fn statements_run(sent: &Sent) -> Vec<(String, ExecuteTarget, bool)> {
    let executes = commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Execute {
                script,
                target,
                confirmed,
                ..
            } => Some((script, target, confirmed)),
            _ => None,
        });
    executes.collect()
}

#[gpui::test]
fn run_current_after_ctrl_d_sends_the_statement_and_production_asks(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::with_production(), cx);
    let script = "delete from users where id = id";
    let at = script.find("id").unwrap_or_default();
    write(&workspace, script, at, cx);

    for presses in [1, 2] {
        let editor = write(&workspace, script, at, cx);
        for _ in 0..presses {
            press("ctrl-d", cx);
        }
        assert_eq!(count(&editor, cx), presses);
        press_key("ctrl-enter", cx);
        assert!(dialog_open(cx), "{presses}");
        press_key("tab", cx);
        press_key("space", cx);
        let run = statements_run(&sent);
        let (sent_script, target, confirmed) = run.last().cloned().expect("sent");
        assert_eq!(sent_script, script);
        assert!(
            matches!(target, ExecuteTarget::Current { .. }),
            "{target:?}"
        );
        assert!(confirmed);
    }
}

#[gpui::test]
fn a_word_the_user_selected_is_still_run_as_text(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let editor = write(&workspace, "select 1; select 2", 0, cx);
    editor.update(cx, |editor, cx| editor.set_selected_range(10..18, cx));
    cx.run_until_parked();

    press_key("ctrl-enter", cx);

    let run = statements_run(&sent);
    assert_eq!(
        run.last().map(|(_, target, _)| *target),
        Some(ExecuteTarget::Selection { start: 10, end: 18 })
    );
}

#[gpui::test]
fn escape_leaves_the_other_cursors_before_it_cancels_a_run(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, "sleep", 5, cx);
    press("ctrl-enter", cx);
    let status = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let state = workspace.state().read(cx);
            state.tabs.active_id().and_then(|tab| state.tab_status(tab))
        })
    };
    assert_eq!(status(cx), Some(TabStatus::Running));
    type_text(";\n-- zz zz\nsel", cx);
    press("ctrl-space", cx);
    let panel = active_editor(&workspace, cx);
    assert!(panel.read_with(cx, |panel, _| panel.suggestions_open()));
    // The suggestions close first; the run goes on.
    press("escape", cx);
    assert_eq!(status(cx), Some(TabStatus::Running));
    let at = text(&editor, cx).find("zz").unwrap_or_default();
    put_cursor(&editor, at, cx);
    press("ctrl-d", cx);
    press("ctrl-d", cx);
    assert_eq!(count(&editor, cx), 2);

    press("escape", cx);
    assert_eq!(count(&editor, cx), 1);
    assert_eq!(status(cx), Some(TabStatus::Running));

    press("escape", cx);
    assert_eq!(status(cx), Some(TabStatus::Connected));
}

#[gpui::test]
fn typing_over_a_selection_undoes_in_the_same_steps_with_one_cursor(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, "id", 0, cx);
    press("ctrl-d", cx);
    type_text("user_id", cx);

    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), "u");
    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), "id");
}

#[gpui::test]
fn the_palette_runs_them_on_the_editor(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, "id id id", 0, cx);

    press("ctrl-shift-p", cx);
    type_text("select all occurrences", cx);
    press("enter", cx);
    settle(cx);

    assert_eq!(starts(&editor, cx), [0, 3, 6]);
    let panel = active_editor(&workspace, cx);
    assert!(panel.update_in(cx, |panel, window, cx| panel.is_focused(window, cx)));
}

#[gpui::test]
fn the_text_does_not_move_when_folding_goes_and_comes_back(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, "id id", 0, cx);
    let left = |cx: &mut VisualTestContext| {
        settle(cx);
        editor.read_with(cx, |editor, _| {
            let bounds = editor.range_to_bounds(&(0..0));
            bounds.map(|bounds| bounds.left())
        })
    };
    let before = left(cx);
    assert!(before.is_some());

    for _ in 0..2 {
        press("ctrl-d", cx);
        press("ctrl-d", cx);
        assert_eq!(count(&editor, cx), 2);
        assert_eq!(left(cx), before);
        press("escape", cx);
        assert_eq!(left(cx), before);
        put_cursor(&editor, 0, cx);
    }
}
