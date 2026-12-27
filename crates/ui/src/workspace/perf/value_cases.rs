//! The value viewer's cases (docs/PROJECT.md 23.9): the active cell moving and the grid
//! scrolling with the panel closed and open, and large values put on screen.

use dbased_commands::TableName;
use gpui::{AsyncWindowContext, Entity};

use super::{GRID, POSTGRES, SETTLE, Samples, answered, breathe, frame, pause, scenario, scroll};
use crate::workspace::Workspace;

const MOVES: usize = 200;
/// The column of the JSON values, and of the long texts.
const PAYLOAD: usize = 3;
const TEXT: usize = 2;
const LINES_ROW: usize = 14;
const LONG_LINE_ROW: usize = 13;

pub(super) async fn measure(
    workspace: &Entity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let table = TableName {
                schema: "public".to_string(),
                name: "samples".to_string(),
            };
            workspace.open_table(POSTGRES, table, window, cx);
        });
    })
    .ok()?;
    pause(cx, SETTLE).await;
    select(workspace, 0, PAYLOAD, cx)?;
    holding_down("value: Down over 2 KB JSON, closed", cx).await?;
    scroll("value: table scroll, closed", GRID, (0.0, -26.0), 4, cx).await?;
    select(workspace, 0, PAYLOAD, cx)?;
    set_open(workspace, true, cx)?;
    pause(cx, SETTLE).await;
    holding_down("value: Down over 2 KB JSON, open", cx).await?;
    scroll("value: table scroll, open", GRID, (0.0, -26.0), 4, cx).await?;
    large(workspace, "value: first 5,000 lines", LINES_ROW, cx).await?;
    large(workspace, "value: one 40 KB line", LONG_LINE_ROW, cx).await?;
    set_open(workspace, false, cx)
}

async fn holding_down(name: &str, cx: &mut AsyncWindowContext) -> Option<()> {
    let mut samples = Samples::default();
    for index in 0..MOVES {
        // @NOTE: the table has 16 rows, so the run turns back.
        let key = if (index / 15).is_multiple_of(2) {
            "down"
        } else {
            "up"
        };
        frame(&mut samples, cx, |window, cx| {
            scenario::press(key, window, cx);
        })?;
        breathe(index, cx).await;
    }
    samples.report(name);
    Some(())
}

/// The cost of putting a large value on screen: the input, the fill of the editor and the
/// frames they leave to draw.
async fn large(
    workspace: &Entity<Workspace>,
    name: &str,
    row: usize,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let mut samples = Samples::default();
    for _ in 0..8 {
        select(workspace, 0, TEXT, cx)?;
        pause(cx, SETTLE).await;
        answered(&mut samples, cx, |window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.select_browse_cell(row, TEXT, window, cx);
            });
        })
        .await?;
    }
    samples.report(name);
    Some(())
}

fn select(
    workspace: &Entity<Workspace>,
    row: usize,
    column: usize,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.select_browse_cell(row, column, window, cx);
        });
    })
    .ok()
}

fn set_open(workspace: &Entity<Workspace>, open: bool, cx: &mut AsyncWindowContext) -> Option<()> {
    cx.update(|_, cx| {
        let state = workspace.read(cx).state.clone();
        state.update(cx, |state, cx| {
            if state.viewer.open != open {
                state.toggle_value_viewer(cx);
            }
        });
    })
    .ok()
}
