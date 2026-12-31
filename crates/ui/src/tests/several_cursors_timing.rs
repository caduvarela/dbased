//! The speed limits of several cursors (docs/PROJECT.md 30.6, 30.7), with layout but no GPU:
//! `cargo test --release -p dbased-ui -- --ignored --nocapture several_cursors_timing`.

use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext, VisualTestContext};
use gpui_component::input::EditorState;

use super::{active_editor, launch};
use crate::workspace::Workspace;

/// Three lines a statement, so that there are blocks to fold.
fn script(lines: usize) -> String {
    "select id,\n  name\nfrom app.users;\n".repeat(lines / 3)
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort_unstable();
    times[times.len() / 2]
}

fn timed(cx: &mut VisualTestContext, act: impl FnOnce(&mut VisualTestContext)) -> Duration {
    let start = Instant::now();
    act(cx);
    cx.run_until_parked();
    start.elapsed()
}

fn write(
    workspace: &Entity<Workspace>,
    script: &str,
    cursors: usize,
    cx: &mut VisualTestContext,
) -> Entity<EditorState> {
    let panel = active_editor(workspace, cx);
    panel.update_in(cx, |panel, window, cx| {
        panel.set_text(script, window, cx);
        panel.focus(window, cx);
    });
    let editor = panel.read_with(cx, |panel, _| panel.editor().clone());
    let places = script.match_indices("id").take(cursors);
    let selections = places.map(|(at, _)| (at + 2..at + 2, false)).collect();
    editor.update(cx, |editor, cx| editor.set_selections(selections, cx));
    cx.run_until_parked();
    editor
}

#[gpui::test]
#[ignore = "timing: needs a release build and a quiet machine"]
fn several_cursors_timing(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    for lines in [1_000, 10_000] {
        let text = script(lines);
        for cursors in [1, 10, 100] {
            let editor = write(&workspace, &text, cursors, cx);
            let letters = (0..30)
                .map(|_| timed(cx, |cx| cx.simulate_input("a")))
                .collect();
            let letter = median(letters);

            let undos = (0..5)
                .map(|_| {
                    write(&workspace, &text, cursors, cx);
                    cx.simulate_input("abcdefghi");
                    cx.run_until_parked();
                    timed(cx, |cx| cx.simulate_keystrokes("ctrl-z"))
                })
                .collect();
            let undo = median(undos);

            write(&workspace, &text, cursors, cx);
            cx.simulate_input("a");
            let back = timed(cx, |cx| cx.simulate_keystrokes("escape"));
            println!(
                "{lines} lines, {cursors} cursors: letter {letter:?}, undo of nine {undo:?}, \
                 back to one {back:?}"
            );
            drop(editor);
        }
        write(&workspace, &text, 1, cx);
        let first = timed(cx, |cx| cx.simulate_keystrokes("ctrl-d"));
        let second = timed(cx, |cx| cx.simulate_keystrokes("ctrl-d"));
        println!("{lines} lines: first Ctrl+D {first:?}, second {second:?}");
    }
}
