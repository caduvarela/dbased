//! The result grid and table tab cases of the benchmark: the sizes a frame's cost grows with.

use std::time::Duration;

use gpui::{App, AsyncWindowContext, Entity, px};
use gpui_component::dock::DockPlacement;

use super::{
    GRID, POSTGRES, SCROLL_FRAMES, SETTLE, connect_and_select, pause, scenario, scroll, set_script,
    wheel,
};
use crate::{editor_panel::RunMode, workspace::Workspace};

/// The height of the results dock that shows 18 rows; the usual one shows 8.
const TALL_DOCK: f32 = 620.0;
const USUAL_DOCK: f32 = 300.0;
// @NOTE: rows that stay on screen while the staged case scrolls a few rows back and forth.
const STAGED_ROWS: [usize; 4] = [5, 9, 13, 17];

/// The 100k x 40 result, at the usual height and with the divider dragged up.
pub(super) async fn small_and_tall(
    workspace: &Entity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    report_size(workspace, "grid", cx)?;
    scroll(
        "grid scroll vertical",
        GRID,
        (0.0, -78.0),
        SCROLL_FRAMES,
        cx,
    )
    .await?;
    scroll("grid scroll horizontal", GRID, (-60.0, 0.0), 80, cx).await?;
    set_dock_height(workspace, TALL_DOCK, cx)?;
    pause(cx, SETTLE).await;
    report_size(workspace, "grid, tall", cx)?;
    scroll(
        "grid 18 rows, scroll vertical",
        GRID,
        (0.0, -78.0),
        SCROLL_FRAMES,
        cx,
    )
    .await?;
    scroll(
        "grid 18 rows, scroll horizontal",
        GRID,
        (-60.0, 0.0),
        80,
        cx,
    )
    .await?;
    set_dock_height(workspace, USUAL_DOCK, cx)
}

pub(super) async fn wide(workspace: &Entity<Workspace>, cx: &mut AsyncWindowContext) -> Option<()> {
    set_script(workspace, "select 100000 400", cx)?;
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.run(RunMode::All, window, cx));
    })
    .ok()?;
    pause(cx, SETTLE).await;
    report_size(workspace, "grid, 400 columns", cx)?;
    scroll(
        "grid 400 columns, scroll vertical",
        GRID,
        (0.0, -78.0),
        SCROLL_FRAMES,
        cx,
    )
    .await?;
    scroll(
        "grid 400 columns, scroll horizontal",
        GRID,
        (-60.0, 0.0),
        80,
        cx,
    )
    .await
}

/// A table tab has the whole center, so it shows the most rows.
pub(super) async fn table_tab(
    workspace: &Entity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    connect_and_select(workspace, "select 40", cx).await?;
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_table(POSTGRES, scenario::users_table(), window, cx);
        });
    })
    .ok()?;
    pause(cx, SETTLE).await;
    report_size(workspace, "table tab", cx)?;
    scroll("table tab, scroll vertical", GRID, (0.0, -78.0), 50, cx).await?;

    cx.update(|window, cx| wheel(GRID, 0.0, 1_000_000.0, window, cx))
        .ok()?;
    pause(cx, SETTLE).await;
    for row in STAGED_ROWS {
        stage(workspace, row, cx).await?;
    }
    report_staged(workspace, cx)?;
    scroll(
        "table tab with staged changes, scroll",
        GRID,
        (0.0, -26.0),
        4,
        cx,
    )
    .await
}

async fn stage(
    workspace: &Entity<Workspace>,
    row: usize,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.edit_users_cell(row, "staged@example.com", window, cx);
        });
    })
    .ok()?;
    // @NOTE: the field opens once its row has been fetched.
    pause(cx, Duration::from_millis(300)).await;
    cx.update(|window, cx| {
        let Some(panel) = workspace.read(cx).active_browse(cx) else {
            return;
        };
        panel.update(cx, |panel, cx| panel.commit_edit(window, cx));
    })
    .ok()?;
    pause(cx, Duration::from_millis(100)).await;
    Some(())
}

fn set_dock_height(
    workspace: &Entity<Workspace>,
    height: f32,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    cx.update(|window, cx| {
        let dock = workspace.read(cx).dock.clone();
        dock.update(cx, |dock, cx| {
            dock.set_dock_size(DockPlacement::Bottom, px(height), window, cx);
        });
    })
    .ok()
}

/// Rows and columns the grid on screen draws, so that a layout change shows in the figures.
fn visible_cells(workspace: &Workspace, cx: &App) -> Option<(usize, usize)> {
    let table = match workspace.active_browse(cx) {
        Some(panel) => panel.read(cx).table().cloned(),
        None => workspace
            .results
            .first()
            .and_then(|panel| panel.read(cx).table().cloned()),
    }?;
    let visible = table.read(cx).visible_range();
    Some((visible.rows().len(), visible.cols().len()))
}

fn report_size(
    workspace: &Entity<Workspace>,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let size = cx
        .update(|_, cx| visible_cells(workspace.read(cx), cx))
        .ok()?;
    match size {
        Some((rows, columns)) => eprintln!("perf grid\t{name}\t{rows}\t{columns}"),
        None => eprintln!("perf error\tno grid on screen for {name}"),
    }
    Some(())
}

fn report_staged(workspace: &Entity<Workspace>, cx: &mut AsyncWindowContext) -> Option<()> {
    let staged = cx
        .update(|_, cx| {
            let state = workspace.read(cx).state.read(cx);
            let browse = state.browses.active();
            browse.map_or(0, |browse| state.staged_change_count(browse))
        })
        .ok()?;
    if staged != STAGED_ROWS.len() {
        eprintln!(
            "perf error\t{staged} changes staged instead of {}",
            STAGED_ROWS.len()
        );
    }
    Some(())
}
