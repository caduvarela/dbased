//! Copying a selection (docs/PROJECT.md 22.4, 22.9): the real keymap over `FakeCore`.

use dbased_commands::{
    Command, CopiedText, CopyFormat, CopyOutcome, Event, RequestId, fake::FakeCore,
};
use gpui::{Entity, Pixels, Point, TestAppContext, VisualTestContext, point, px, size};

use super::{
    Sent, commands,
    grid::{Grid, cell_center, cell_origin, click, column_width, result_grid, row_height, users},
    launch_on, run_script, settle,
};
use crate::{actions::CopyAsJson, workspace::Workspace};

pub(super) fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

pub(super) fn set_clipboard(text: &str, cx: &mut VisualTestContext) {
    let item = gpui::ClipboardItem::new_string(text.to_string());
    cx.write_to_clipboard(item);
}

pub(super) fn keys(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

/// Request, format, row ranges and columns of one `CopyRows`.
pub(super) type Asked = (RequestId, CopyFormat, Vec<(u64, u64)>, Vec<u32>);

/// The `CopyRows` sent so far, oldest first.
pub(super) fn copies(sent: &Sent) -> Vec<Asked> {
    commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::CopyRows {
                request,
                selection,
                format,
                ..
            } => {
                let rows = selection.rows.iter().map(|rows| (rows.start, rows.end));
                Some((request, format, rows.collect(), selection.columns))
            }
            _ => None,
        })
        .collect()
}

pub(super) fn header_center(
    grid: &Grid,
    column: usize,
    cx: &mut VisualTestContext,
) -> Point<Pixels> {
    let width = column_width(grid, column, cx);
    cell_origin(grid, 0, column, cx) + point(width / 2., -row_height() / 2.)
}

/// A query result of `script` in a window of 800 by 600.
pub(super) fn result_of<'a>(
    script: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, Grid, Sent, &'a mut VisualTestContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    cx.simulate_resize(size(px(800.), px(600.)));
    run_script(&workspace, script, cx);
    let grid = result_grid(&workspace, cx);
    settle(cx);
    (workspace, grid, sent, cx)
}

fn answer(workspace: &Entity<Workspace>, request: RequestId, cx: &mut VisualTestContext) {
    let outcome = CopyOutcome::Ready(CopiedText {
        text: "late".to_string(),
        rows: 1,
        notes: Vec::new(),
    });
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.apply_events(vec![Event::RowsCopied { request, outcome }], window, cx);
    });
    settle(cx);
}

/// Lets the menu be drawn and walked to its entry.
pub(super) fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        settle(cx);
    }
}

#[gpui::test]
fn ctrl_c_on_one_cell_fetches_its_row_and_copies_the_whole_value(cx: &mut TestAppContext) {
    let (_workspace, panel, sent, cx) = users(cx);
    let grid = super::grid::grid(&panel, cx);
    click(cell_center(&grid, 2, 1, cx), cx);
    sent.lock().expect("the log").clear();

    keys("ctrl-c", cx);

    let fetches: Vec<(u64, u32)> = commands(&sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::FetchRows { start, count, .. } => Some((start, count)),
            _ => None,
        })
        .collect();
    assert_eq!(fetches, [(2, 1)]);
    assert!(copies(&sent).is_empty());
    assert_eq!(clipboard(cx).as_deref(), Some("user3@example.com"));
}

#[gpui::test]
fn ctrl_shift_c_and_enter_repeat_the_format_used_last(cx: &mut TestAppContext) {
    let (workspace, grid, sent, cx) = result_of("select 40", cx);
    click(cell_center(&grid, 1, 0, cx), cx);

    for _ in 0..2 {
        keys("ctrl-shift-c", cx);
        frames(cx);
        keys("enter", cx);
    }

    let formats: Vec<CopyFormat> = copies(&sent).into_iter().map(|copy| copy.1).collect();
    assert_eq!(formats, [CopyFormat::TextWithHeaders; 2]);
    assert!(clipboard(cx).is_some_and(|text| text.starts_with("TextWithHeaders 1x1")));

    // From the palette, with the keyboard in the editor.
    let editor = super::active_editor(&workspace, cx);
    editor.update_in(cx, |editor, window, cx| editor.focus(window, cx));
    cx.update(|window, cx| window.dispatch_action(Box::new(CopyAsJson), cx));
    settle(cx);
    assert_eq!(
        copies(&sent).last().map(|copy| copy.1),
        Some(CopyFormat::Json)
    );

    keys("ctrl-t", cx);
    run_script(&workspace, "select 3", cx);
    let other = workspace.read_with(cx, |workspace, cx| {
        workspace.result_tables(cx).last().cloned()
    });
    let other = other.expect("the grid of the new tab");
    click(cell_center(&other, 0, 0, cx), cx);
    keys("ctrl-shift-c", cx);
    frames(cx);
    keys("enter", cx);
    assert_eq!(
        copies(&sent).last().map(|copy| copy.1),
        Some(CopyFormat::Json)
    );
}

#[gpui::test]
fn too_large_a_copy_says_so_and_leaves_the_clipboard_alone(cx: &mut TestAppContext) {
    let (_workspace, grid, sent, cx) = result_of("select 5000000", cx);
    click(header_center(&grid, 0, cx), cx);
    set_clipboard("kept", cx);
    sent.lock().expect("the log").clear();

    keys("ctrl-c", cx);

    let copies = copies(&sent);
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].1, CopyFormat::Text);
    assert_eq!(copies[0].2, [(0, 5_000_000)]);
    assert!(cx.debug_bounds("copy-notice").is_some());
    assert_eq!(clipboard(cx).as_deref(), Some("kept"));
}

#[gpui::test]
fn a_late_answer_after_a_newer_copy_leaves_the_clipboard_alone(cx: &mut TestAppContext) {
    let (workspace, grid, sent, cx) = result_of("select 77777", cx);
    click(header_center(&grid, 0, cx), cx);
    keys("ctrl-c", cx);
    let held = copies(&sent)[0].0;

    click(cell_center(&grid, 1, 0, cx), cx);
    keys("ctrl-c", cx);
    let copied = clipboard(cx);
    let cancelled = commands(&sent)
        .iter()
        .any(|command| matches!(command, Command::CancelCopy { request } if *request == held));
    assert!(cancelled);
    answer(&workspace, held, cx);

    assert_eq!(clipboard(cx), copied);
}

#[gpui::test]
fn an_answer_for_a_closed_tab_leaves_the_clipboard_alone(cx: &mut TestAppContext) {
    let (workspace, grid, sent, cx) = result_of("select 77777", cx);
    click(header_center(&grid, 0, cx), cx);
    keys("ctrl-c", cx);
    let held = copies(&sent)[0].0;
    set_clipboard("kept", cx);

    keys("ctrl-w", cx);
    assert!(workspace.read_with(cx, |workspace, cx| workspace.result_tables(cx).is_empty()));
    answer(&workspace, held, cx);

    assert_eq!(clipboard(cx).as_deref(), Some("kept"));
}
