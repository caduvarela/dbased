//! Explorer folders (docs/PROJECT.md Part 17), against `FakeCore::with_folders`: "Client A"
//! holds the first two connections, "Client B" is empty and "Local SQLite" is in none.

use dbased_commands::{
    Command, ConnectionId, ConnectionState, ConnectionSummary, FolderId, fake::FakeCore,
};
use gpui::{Entity, Modifiers, MouseButton, Point, TestAppContext, VisualTestContext, point, px};

use super::{
    Sent, active_editor, click, commands, connection_state, dialog_open, labels, launch_on, settle,
};
use crate::{connection_dialog::Field, registry::ActionId, workspace::Workspace};

const FOLDER_A: FolderId = FolderId(1);
const FOLDER_B: FolderId = FolderId(2);
const POSTGRES: ConnectionId = ConnectionId(1);
const MYSQL: ConnectionId = ConnectionId(2);
const SQLITE: ConnectionId = ConnectionId(3);

const AT_START: [&str; 6] = [
    "Client A",
    "Local Postgres",
    "Local MySQL",
    "Client B",
    "No connections",
    "Local SQLite",
];

fn foldered(cx: &mut TestAppContext) -> (Entity<Workspace>, Sent, &mut VisualTestContext) {
    launch_on(FakeCore::with_folders(), cx)
}

/// Selects a row of the tree and gives it the keyboard.
fn select(workspace: &Entity<Workspace>, label: &str, cx: &mut VisualTestContext) {
    let row = labels(workspace, cx)
        .iter()
        .position(|visible| visible == label)
        .unwrap_or_else(|| panic!("no row {label:?}"));
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    tree.update_in(cx, |tree, window, cx| {
        tree.set_selected_index(Some(row), cx);
        tree.focus(window, cx);
    });
    cx.run_until_parked();
}

fn folders(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        let folders = workspace.state().read(cx).connections.folders();
        folders.iter().map(|folder| folder.name.clone()).collect()
    })
}

/// The connections of `folder`, in order.
fn inside(
    workspace: &Entity<Workspace>,
    folder: Option<FolderId>,
    cx: &mut VisualTestContext,
) -> Vec<ConnectionId> {
    workspace.read_with(cx, |workspace, cx| {
        let connections = &workspace.state().read(cx).connections;
        connections.ids_in(folder).collect()
    })
}

fn moves(sent: &Sent) -> usize {
    let commands = commands(sent);
    let moved = commands.iter().filter(|command| {
        matches!(
            command,
            Command::MoveConnection { .. } | Command::MoveFolder { .. }
        )
    });
    moved.count()
}

fn type_name(name: &'static str, cx: &mut VisualTestContext) {
    cx.simulate_input(name);
    cx.simulate_keystrokes("enter");
    settle(cx);
}

fn keys(keystrokes: &'static str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystrokes);
    settle(cx);
}

fn run_action(workspace: &Entity<Workspace>, id: &str, cx: &mut VisualTestContext) {
    let spec = crate::registry::ACTIONS
        .iter()
        .find(|spec| spec.title() == id)
        .unwrap_or_else(|| panic!("no action {id:?}"));
    let action = spec.action();
    let focus = workspace.read_with(cx, |workspace, cx| {
        gpui::Focusable::focus_handle(workspace, cx)
    });
    cx.update(|window, cx| focus.dispatch_action(action.as_ref(), window, cx));
    settle(cx);
}

#[gpui::test]
fn folders_come_first_and_an_empty_one_says_so(cx: &mut TestAppContext) {
    let (workspace, _, cx) = foldered(cx);
    assert_eq!(labels(&workspace, cx), AT_START);

    select(&workspace, "Client B", cx);
    keys("left", cx);

    assert!(!labels(&workspace, cx).contains(&"No connections".to_string()));
    keys("right", cx);
    assert_eq!(labels(&workspace, cx), AT_START);
}

#[gpui::test]
fn a_folder_is_created_renamed_and_deleted_from_the_keyboard(cx: &mut TestAppContext) {
    let (workspace, _, cx) = foldered(cx);

    run_action(&workspace, "New folder", cx);
    type_name("client a", cx);
    assert!(dialog_open(cx), "a taken name keeps the dialog open");
    let dialog = workspace
        .read_with(cx, |workspace, _| workspace.folder_dialog())
        .expect("the folder dialog");
    assert!(dialog.read_with(cx, |dialog, _| dialog.error().is_some()));
    assert!(cx.debug_bounds("folder-error").is_some());
    keys("ctrl-a", cx);
    type_name("Client C", cx);
    assert!(!dialog_open(cx));
    assert_eq!(
        folders(&workspace, cx),
        ["Client A", "Client B", "Client C"]
    );

    select(&workspace, "Client C", cx);
    keys("f2", cx);
    assert!(dialog_open(cx));
    // The old name is selected, so typing replaces it.
    type_name("Archive", cx);
    assert_eq!(folders(&workspace, cx), ["Client A", "Client B", "Archive"]);

    select(&workspace, "Archive", cx);
    keys("delete", cx);
    assert!(!dialog_open(cx));
    assert_eq!(folders(&workspace, cx), ["Client A", "Client B"]);
}

#[gpui::test]
fn deleting_a_folder_keeps_its_connections_and_their_sessions(cx: &mut TestAppContext) {
    let (workspace, _, cx) = foldered(cx);
    workspace.update(cx, |workspace, cx| workspace.connect(POSTGRES, cx));
    settle(cx);

    select(&workspace, "Client A", cx);
    keys("delete", cx);

    assert_eq!(inside(&workspace, None, cx), [SQLITE, POSTGRES, MYSQL]);
    assert_eq!(
        connection_state(&workspace, POSTGRES.0, cx),
        Some(ConnectionState::Connected)
    );
}

#[gpui::test]
fn alt_arrows_reorder_in_the_explorer_and_move_lines_in_the_editor(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = foldered(cx);

    select(&workspace, "Local Postgres", cx);
    keys("alt-down", cx);
    assert_eq!(inside(&workspace, Some(FOLDER_A), cx), [MYSQL, POSTGRES]);
    // At the end of its folder there is nowhere lower to go.
    keys("alt-down", cx);
    select(&workspace, "Client B", cx);
    keys("alt-up", cx);
    assert_eq!(folders(&workspace, cx), ["Client B", "Client A"]);
    assert_eq!(moves(&sent), 2);

    let editor = active_editor(&workspace, cx);
    editor.update_in(cx, |editor, window, cx| {
        editor.set_text("one\ntwo", window, cx);
        editor.focus(window, cx);
    });
    cx.run_until_parked();
    keys("ctrl-home alt-down", cx);
    assert_eq!(moves(&sent), 2);
}

fn middle(selector: &str, cx: &mut VisualTestContext) -> Point<gpui::Pixels> {
    let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"))
        .center()
}

/// Presses on `from` and moves to `to` with the button down.
fn drag(from: &str, to: Point<gpui::Pixels>, cx: &mut VisualTestContext) {
    let from = middle(from, cx);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    let started = from + point(px(8.0), px(0.0));
    cx.simulate_mouse_move(started, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    settle(cx);
}

fn drop_at(to: Point<gpui::Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    settle(cx);
}

fn drag_and_drop(from: &str, to: &str, cx: &mut VisualTestContext) {
    let to = middle(to, cx);
    drag(from, to, cx);
    drop_at(to, cx);
}

// Rows: 0 Client A, 1 Local Postgres, 2 Local MySQL, 3 Client B, 4 its empty row,
// 5 Local SQLite.

#[gpui::test]
fn a_connection_is_dragged_into_a_closed_folder(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = foldered(cx);
    select(&workspace, "Client B", cx);
    keys("left", cx);

    drag_and_drop("explorer-row-4", "explorer-row-3", cx);

    assert_eq!(inside(&workspace, Some(FOLDER_B), cx), [SQLITE]);
    assert_eq!(moves(&sent), 1);
    let closed = !labels(&workspace, cx).contains(&"Local SQLite".to_string());
    assert!(closed, "a drop does not open the folder");
    assert_eq!(
        connection_state(&workspace, SQLITE.0, cx),
        Some(ConnectionState::Disconnected),
        "a drag is not a click"
    );
}

#[gpui::test]
fn a_connection_is_dropped_before_or_after_another(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = foldered(cx);

    drag_and_drop("explorer-row-5", "drop-above-2", cx);
    assert_eq!(
        inside(&workspace, Some(FOLDER_A), cx),
        [POSTGRES, SQLITE, MYSQL]
    );

    // Now rows 1 to 3 are Postgres, SQLite and MySQL.
    drag_and_drop("explorer-row-1", "drop-below-3", cx);
    assert_eq!(
        inside(&workspace, Some(FOLDER_A), cx),
        [SQLITE, MYSQL, POSTGRES]
    );
    assert_eq!(moves(&sent), 2);
    assert_eq!(
        connection_state(&workspace, POSTGRES.0, cx),
        Some(ConnectionState::Disconnected)
    );
}

#[gpui::test]
fn a_drop_on_empty_space_takes_a_connection_out_of_its_folder(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = foldered(cx);
    let body = cx.debug_bounds("explorer-body").expect("the explorer");
    let below = point(body.center().x, body.bottom() - px(40.0));

    drag("explorer-row-1", below, cx);
    drop_at(below, cx);

    assert_eq!(inside(&workspace, None, cx), [SQLITE, POSTGRES]);
    assert_eq!(moves(&sent), 1);
}

#[gpui::test]
fn a_folder_is_dropped_only_beside_a_folder_and_escape_cancels(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = foldered(cx);

    drag_and_drop("explorer-row-3", "explorer-row-1", cx);
    assert_eq!(moves(&sent), 0);

    let above = middle("drop-above-0", cx);
    drag("explorer-row-3", above, cx);
    keys("escape", cx);
    drop_at(above, cx);
    assert_eq!(moves(&sent), 0);

    drag_and_drop("explorer-row-3", "drop-above-0", cx);
    assert_eq!(folders(&workspace, cx), ["Client B", "Client A"]);
    assert_eq!(moves(&sent), 1);
}

#[gpui::test]
fn move_to_folder_lists_the_folders_and_can_make_one(cx: &mut TestAppContext) {
    let (workspace, _, cx) = foldered(cx);

    // Choices: Client A, Client B, No folder, New folder.
    select(&workspace, "Local SQLite", cx);
    run_action(&workspace, "Move to folder…", cx);
    keys("up enter", cx);
    assert!(!dialog_open(cx));
    assert_eq!(inside(&workspace, Some(FOLDER_B), cx), [SQLITE]);

    select(&workspace, "Local SQLite", cx);
    run_action(&workspace, "Move to folder…", cx);
    click("move-choice-3", cx);
    type_name("Files", cx);

    assert!(!dialog_open(cx));
    assert_eq!(folders(&workspace, cx), ["Client A", "Client B", "Files"]);
    assert_eq!(inside(&workspace, Some(FolderId(3)), cx), [SQLITE]);
}

#[gpui::test]
fn a_connection_made_inside_a_folder_is_saved_there(cx: &mut TestAppContext) {
    let (workspace, _, cx) = foldered(cx);
    select(&workspace, "Client B", cx);
    keys("left", cx);

    run_action(&workspace, "New connection here", cx);
    let dialog = workspace
        .read_with(cx, |workspace, _| workspace.connection_dialog())
        .expect("the connection dialog");
    super::set_text(&dialog, Field::Name, "Reports", cx);
    super::set_text(&dialog, Field::User, "reader", cx);
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.submit(window, cx);
    });
    settle(cx);

    let inside: Vec<Option<ConnectionSummary>> = inside(&workspace, Some(FOLDER_B), cx)
        .into_iter()
        .map(|id| {
            workspace.read_with(cx, |workspace, cx| {
                workspace.state().read(cx).connections.get(id).cloned()
            })
        })
        .collect();
    let names: Vec<String> = inside
        .into_iter()
        .flatten()
        .map(|c| c.settings.name)
        .collect();
    assert_eq!(names, ["Reports"]);
    assert!(labels(&workspace, cx).contains(&"Reports".to_string()));
}

#[gpui::test]
fn the_search_tells_the_folder_and_opens_it_to_show_a_connection(cx: &mut TestAppContext) {
    let (workspace, _, cx) = foldered(cx);
    select(&workspace, "Client A", cx);
    keys("left", cx);

    keys("ctrl-k", cx);
    cx.simulate_input("mysql");
    settle(cx);
    let details = workspace
        .read_with(cx, |workspace, _| workspace.search_box())
        .expect("the search box")
        .read_with(cx, |search, _| search.visible_details());
    assert!(details[0].starts_with("Client A · "), "{details:?}");
    keys("enter", cx);

    assert!(labels(&workspace, cx).contains(&"Local MySQL".to_string()));
}

#[gpui::test]
fn a_selected_folder_is_named_by_its_menu_and_is_no_connection(cx: &mut TestAppContext) {
    let (workspace, _, cx) = foldered(cx);
    let delete_title = |cx: &mut VisualTestContext| {
        workspace.update_in(cx, |workspace, window, cx| {
            let edit = workspace.edit_targets(window, cx);
            let entry = workspace.entry_state(ActionId::DeleteFolder, edit, cx);
            let connect = workspace.entry_state(ActionId::Connect, edit, cx);
            (entry.title.map(String::from), connect.enabled)
        })
    };

    select(&workspace, "Client A", cx);
    assert_eq!(
        delete_title(cx),
        (Some("Delete folder (keeps connections)".to_string()), false)
    );

    select(&workspace, "Client B", cx);
    assert_eq!(delete_title(cx).0, None);
}
