//! Interaction tests (docs/PROJECT.md 7.1, layer 2): the real UI over `FakeCore`, driven
//! with simulated keystrokes, no display and no GPU. The helpers they share live here.

mod background;
mod bars;
mod browse;
mod browse_edit;
mod cancel_wait;
mod confirm_write;
mod connection;
mod connection_tabs;
mod connection_target;
mod data_loss;
mod density;
mod details;
mod dialog_enter;
mod dialogs;
mod edit_menu;
mod editor_keys;
mod environments;
mod error_underline;
mod export;
mod export_formats;
mod focus;
mod folders;
mod foreign_keys;
mod format;
mod format_settings;
mod grid;
mod grid_copy;
#[cfg(not(feature = "table-grid"))]
mod grid_daily;
#[cfg(not(feature = "table-grid"))]
mod grid_scroll;
mod hints;
mod history;
mod history_settings;
mod i18n;
mod indentation;
mod keys_and_saving;
mod limits;
mod local_server;
mod memory;
mod menu;
mod menus_and_texts;
mod metadata;
mod palette;
mod parameter_colors;
mod parameters;
mod portions;
mod result_bar;
mod search;
// @NOTE: the library's table has neither ranges nor row numbers.
#[cfg(not(feature = "table-grid"))]
mod selection;
mod session;
mod settings;
mod several_cursors;
mod several_cursors_timing;
mod share;
mod smooth_scroll;
mod sqlite;
mod ssh;
mod suggestions;
mod tab_keys;
mod theme_choice;
mod title_bar;
mod tls;
mod totals;
mod transaction;
mod tree;
mod tree_groups;
mod updates;
mod value_drawing;
mod value_viewer;
mod workspace;
mod zoom;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use dbased_commands::{
    BrowseId, COMMAND_CAPACITY, Command, ConnectionId, ConnectionState, CoreLink, EVENT_CAPACITY,
    UiLink, bridge, fake::FakeCore,
};
use gpui::{
    AppContext as _, Entity, KeyUpEvent, Keystroke, Modifiers, TestAppContext, VisualTestContext,
};
use gpui_component::{Root, WindowExt as _};

use crate::{
    browse_panel::BrowsePanel,
    connection_dialog::{ConnectionDialog, Field},
    editor_panel::EditorPanel,
    init,
    workspace::Workspace,
};

/// Every command the UI sent, in order.
type Sent = Arc<Mutex<Vec<Command>>>;

/// Longer than any test advances the clock.
const NEVER: Duration = Duration::from_secs(10 * 365 * 24 * 60 * 60);

/// Frees the test's app, and all its windows hold, when the test is over. Call it wherever a
/// test opens a window with `add_window_view`.
// @NOTE: GPUI's test macro ends a test with `App::quit`, which does nothing on the test
// platform, so the context `add_window_view` keeps is never freed and nothing in the window
// is either. The macro does drop the pending timers last: the context goes with one of ours.
fn release_app_at_end(cx: &TestAppContext) {
    let ending = EndedOnDrop(cx.clone());
    let never = cx.executor().timer(NEVER);
    cx.foreground_executor()
        .spawn(async move {
            let _ending = ending;
            never.await;
        })
        .detach();
}

struct EndedOnDrop(TestAppContext);

impl Drop for EndedOnDrop {
    fn drop(&mut self) {
        self.0.quit();
    }
}

/// Opens a window on a fresh `FakeCore` and lets the first events through.
fn launch(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    (workspace, cx)
}

/// The same on a `FakeCore` of the test's choosing, keeping what is sent to it.
fn launch_on(
    core: FakeCore,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Sent, &mut VisualTestContext) {
    let (ui_link, core_link) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
    let sent = Sent::default();
    cx.executor()
        .spawn(serve_recording(core, core_link, sent.clone()))
        .detach();
    let (workspace, cx) = launch_over(ui_link, cx);
    (workspace, sent, cx)
}

/// Opens a window on whatever answers the other end of `ui_link`.
fn launch_over(
    ui_link: UiLink,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    cx.update(init);
    release_app_at_end(cx);
    let (root, cx) = cx.add_window_view(|window, cx| {
        let workspace = cx.new(|cx| Workspace::new(ui_link, window, cx));
        Root::new(workspace, window, cx)
    });
    cx.run_until_parked();
    let workspace = root.read_with(cx, |root, _| root.view().clone());
    let workspace = workspace
        .downcast::<Workspace>()
        .unwrap_or_else(|_| panic!("the root view is the workspace"));
    (workspace, cx)
}

/// `FakeCore::serve`, writing down each command.
async fn serve_recording(mut core: FakeCore, link: CoreLink, sent: Sent) {
    for event in core.initial_events() {
        if link.events.send(event).await.is_err() {
            return;
        }
    }
    while let Ok(command) = link.commands.recv().await {
        if let Ok(mut sent) = sent.lock() {
            sent.push(command.clone());
        }
        for event in core.handle(command) {
            if link.events.send(event).await.is_err() {
                return;
            }
        }
    }
}

fn commands(sent: &Sent) -> Vec<Command> {
    sent.lock().map(|sent| sent.clone()).unwrap_or_default()
}

/// Lets the events through and any timer they started run out.
fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    settle(cx);
}

/// A key pressed and released: a focused button is clicked on the release.
fn press_key(typed: &'static str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(typed);
    // @NOTE: Enter can close the last window.
    if cx.cx.windows().is_empty() {
        return;
    }
    if let Ok(keystroke) = Keystroke::parse(typed) {
        cx.simulate_event(KeyUpEvent { keystroke });
    }
    settle(cx);
}

/// Says yes to the open alert from the keyboard: from its Cancel to the other button.
fn confirm_alert(cx: &mut VisualTestContext) {
    for typed in ["tab", "enter"] {
        press_key(typed, cx);
    }
}

fn dialog_open(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

fn active_editor(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<EditorPanel> {
    workspace
        .read_with(cx, |workspace, cx| workspace.active_editor(cx))
        .expect("an editor")
}

/// Types `script` in the active editor and runs all of it.
fn run_script(workspace: &Entity<Workspace>, script: &str, cx: &mut VisualTestContext) {
    active_editor(workspace, cx).update_in(cx, |editor, window, cx| {
        editor.set_text(script, window, cx);
        editor.focus(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-enter");
    settle(cx);
}

fn tab_count(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    workspace.read_with(cx, |workspace, cx| workspace.state().read(cx).tabs.len())
}

fn connection_state(
    workspace: &Entity<Workspace>,
    id: u64,
    cx: &mut VisualTestContext,
) -> Option<ConnectionState> {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.connections.state_of(Some(ConnectionId(id)))
    })
}

/// Opens the connection dialog: a new connection, or `editing`'s settings.
fn open_dialog(
    workspace: &Entity<Workspace>,
    editing: Option<ConnectionId>,
    cx: &mut VisualTestContext,
) -> Entity<ConnectionDialog> {
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.open_connection_dialog(editing, window, cx);
    });
    cx.run_until_parked();
    workspace
        .read_with(cx, |workspace, _| workspace.connection_dialog())
        .expect("the dialog is open")
}

fn set_text(
    dialog: &Entity<ConnectionDialog>,
    field: Field,
    text: &str,
    cx: &mut VisualTestContext,
) {
    let input = dialog.read_with(cx, |dialog, _| dialog.input(field).clone());
    input.update_in(cx, |input, window, cx| input.set_value(text, window, cx));
    dialog.update(cx, |_, cx| cx.notify());
    settle(cx);
}

fn labels(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).visible_labels(cx)
    })
}

/// Expands Postgres and `public`, leaving the tree focused.
fn open_public(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    tree.update_in(cx, |tree, window, cx| {
        tree.set_selected_index(Some(0), cx);
        tree.focus(window, cx);
    });
    for keys in ["right", "down", "right"] {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
    }
}

/// Selects the row labelled `label` and focuses the tree.
fn select(workspace: &Entity<Workspace>, label: &str, cx: &mut VisualTestContext) {
    let index = labels(workspace, cx)
        .iter()
        .position(|shown| shown == label)
        .unwrap_or_else(|| panic!("{label} is in the tree"));
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    tree.update_in(cx, |tree, window, cx| {
        tree.set_selected_index(Some(index), cx);
        tree.focus(window, cx);
    });
    cx.run_until_parked();
}

/// Opens `label` of `public` with the Enter key.
fn open_with_enter(workspace: &Entity<Workspace>, label: &str, cx: &mut VisualTestContext) {
    select(workspace, label, cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

fn browse_ids(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<BrowseId> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .state()
            .read(cx)
            .browses
            .iter()
            .map(|browse| browse.id)
            .collect()
    })
}

fn panel(
    workspace: &Entity<Workspace>,
    browse: BrowseId,
    cx: &mut VisualTestContext,
) -> Entity<BrowsePanel> {
    workspace
        .read_with(cx, |workspace, cx| workspace.browse_panel(browse, cx))
        .expect("a browse panel")
}

fn grid_rows(panel: &Entity<BrowsePanel>, cx: &mut VisualTestContext) -> u64 {
    panel.read_with(cx, |panel, cx| {
        panel
            .table()
            .expect("a grid")
            .read(cx)
            .delegate(cx)
            .total_rows()
    })
}
