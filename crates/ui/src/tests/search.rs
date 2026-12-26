//! Interaction tests for the search box (docs/PROJECT.md 14.8), driven through the real
//! keymap. The Core here is `FakeCore` behind a relay that records the loads of names and can
//! hold their answers back.

use std::{cell::RefCell, rc::Rc};

use dbased_commands::{
    COMMAND_CAPACITY, Command, ConnectionId, ConnectionState, EVENT_CAPACITY, Event, bridge,
    fake::FakeCore,
};
use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use gpui_component::Root;

use super::{active_editor, browse_ids, connection_state, dialog_open, launch, run_script, settle};
use crate::{init, search_box::SearchBox, workspace::Workspace};

const POSTGRES: ConnectionId = ConnectionId(1);
const MYSQL: ConnectionId = ConnectionId(2);

#[derive(Default)]
struct Relay {
    loads: Vec<ConnectionId>,
    holding: bool,
    held: Vec<Event>,
}

struct Core {
    relay: Rc<RefCell<Relay>>,
    events: async_channel::Sender<Event>,
}

impl Core {
    fn loads(&self) -> usize {
        self.relay.borrow().loads.len()
    }

    fn hold_names(&self) {
        self.relay.borrow_mut().holding = true;
    }

    fn send(&self, event: Event) {
        self.events.try_send(event).expect("room for an event");
    }

    fn release(&self, cx: &mut VisualTestContext) {
        let held = std::mem::take(&mut self.relay.borrow_mut().held);
        self.relay.borrow_mut().holding = false;
        for event in held {
            self.send(event);
        }
        settle(cx);
    }
}

fn launch_with(
    mut fake: FakeCore,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Core, &mut VisualTestContext) {
    cx.update(init);
    let (ui_link, core_link) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
    let relay = Rc::new(RefCell::new(Relay::default()));
    let core = Core {
        relay: relay.clone(),
        events: core_link.events.clone(),
    };
    cx.spawn(async move |_| {
        for event in fake.initial_events() {
            core_link.events.send(event).await.ok();
        }
        while let Ok(command) = core_link.commands.recv().await {
            if let Command::LoadObjectNames { connection, .. } = &command {
                relay.borrow_mut().loads.push(*connection);
            }
            for event in fake.handle(command) {
                let names = matches!(event, Event::ObjectNamesLoaded { .. });
                let held = names && relay.borrow().holding;
                if held {
                    relay.borrow_mut().held.push(event);
                } else {
                    core_link.events.send(event).await.ok();
                }
            }
        }
    })
    .detach();
    let (root, cx) = cx.add_window_view(|window, cx| {
        let workspace = cx.new(|cx| Workspace::new(ui_link, window, cx));
        Root::new(workspace, window, cx)
    });
    cx.run_until_parked();
    let workspace = root.read_with(cx, |root, _| root.view().clone());
    let workspace = workspace
        .downcast::<Workspace>()
        .unwrap_or_else(|_| panic!("the root view is the workspace"));
    (workspace, core, cx)
}

fn connect(workspace: &Entity<Workspace>, connection: ConnectionId, cx: &mut VisualTestContext) {
    workspace.update(cx, |workspace, cx| workspace.connect(connection, cx));
    settle(cx);
}

fn open(
    workspace: &Entity<Workspace>,
    keys: &str,
    cx: &mut VisualTestContext,
) -> Entity<SearchBox> {
    cx.simulate_keystrokes(keys);
    settle(cx);
    assert!(dialog_open(cx), "the box opens");
    workspace
        .read_with(cx, |workspace, _| workspace.search_box())
        .expect("a search box")
}

fn type_text(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_input(text);
    settle(cx);
}

fn press(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

fn titles(search_box: &Entity<SearchBox>, cx: &mut VisualTestContext) -> Vec<String> {
    search_box.read_with(cx, |search_box, _| search_box.visible_titles())
}

fn details(search_box: &Entity<SearchBox>, cx: &mut VisualTestContext) -> Vec<String> {
    search_box.read_with(cx, |search_box, _| search_box.visible_details())
}

fn status(search_box: &Entity<SearchBox>, cx: &mut VisualTestContext) -> Option<String> {
    search_box.read_with(cx, |search_box, _| search_box.footer_status())
}

fn highlighted(search_box: &Entity<SearchBox>, cx: &mut VisualTestContext) -> Option<String> {
    search_box.read_with(cx, |search_box, cx| search_box.highlighted(cx))
}

fn browse_titles(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.browses.iter().map(|browse| browse.title()).collect()
    })
}

#[gpui::test]
fn both_shortcuts_open_the_same_empty_box_at_once(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let mut seen = Vec::new();
    for keys in ["ctrl-k", "ctrl-p"] {
        cx.simulate_keystrokes(keys);
        // @NOTE: no clock advance: a chord delay would leave the box closed.
        cx.run_until_parked();
        assert!(dialog_open(cx), "{keys}");
        let search_box = workspace
            .read_with(cx, |workspace, _| workspace.search_box())
            .expect("a search box");
        seen.push(titles(&search_box, cx));
        press("escape", cx);
        assert!(!dialog_open(cx), "{keys}");
    }

    assert_eq!(seen[0], seen[1]);
    assert!(seen[0].iter().any(|title| title == "Local Postgres"));
    let editor = active_editor(&workspace, cx);
    let focused = editor.update_in(cx, |editor, window, cx| editor.is_focused(window, cx));
    assert!(focused, "closing gives the focus back");
}

#[gpui::test]
fn the_box_opens_from_the_explorer_and_the_grid(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    press("ctrl-shift-e", cx);
    open(&workspace, "ctrl-k", cx);
    press("escape", cx);
    connect(&workspace, POSTGRES, cx);
    open(&workspace, "ctrl-k", cx);
    type_text("users", cx);
    press("enter", cx);

    open(&workspace, "ctrl-p", cx);
}

#[gpui::test]
fn a_table_is_found_and_opened_without_expanding_the_explorer(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    connect(&workspace, POSTGRES, cx);
    for _ in 0..2 {
        open(&workspace, "ctrl-k", cx);
        type_text("ord", cx);
        press("enter", cx);
        assert!(!dialog_open(cx));
    }

    assert_eq!(browse_titles(&workspace, cx), ["public.orders"]);
    assert_eq!(browse_ids(&workspace, cx).len(), 1);
}

#[gpui::test]
fn a_schema_qualifies_the_search(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    connect(&workspace, POSTGRES, cx);
    let search_box = open(&workspace, "ctrl-k", cx);

    type_text("sales.inv", cx);
    assert_eq!(titles(&search_box, cx), ["invoices"]);

    press("ctrl-a backspace", cx);
    type_text("public.inv", cx);
    assert!(titles(&search_box, cx).is_empty());
}

#[gpui::test]
fn every_connected_connection_is_searched_the_active_one_first(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    connect(&workspace, MYSQL, cx);
    connect(&workspace, POSTGRES, cx);
    let search_box = open(&workspace, "ctrl-k", cx);

    type_text("public.users", cx);

    // @NOTE: the two exact matches lead; "active_users" follows on both.
    assert_eq!(
        details(&search_box, cx)[..2],
        ["public · Local Postgres", "public · Local MySQL"]
    );
}

#[gpui::test]
fn names_are_loaded_once_and_again_after_the_schema_changes(cx: &mut TestAppContext) {
    let (workspace, core, cx) = launch_with(FakeCore::new(), cx);
    connect(&workspace, POSTGRES, cx);
    assert_eq!(core.loads(), 0, "connecting loads no names");
    open(&workspace, "ctrl-k", cx);
    type_text("audit", cx);
    press("escape escape", cx);
    open(&workspace, "ctrl-k", cx);
    press("escape", cx);
    assert_eq!(core.loads(), 1);

    run_script(&workspace, "create table audit", cx);
    let search_box = open(&workspace, "ctrl-k", cx);
    type_text("audit", cx);

    assert_eq!(core.loads(), 2);
    assert_eq!(
        titles(&search_box, cx).first().map(String::as_str),
        Some("audit")
    );
}

#[gpui::test]
fn a_disconnected_connection_is_found_and_connected(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let search_box = open(&workspace, "ctrl-k", cx);
    type_text("mysql", cx);
    assert_eq!(titles(&search_box, cx), ["Local MySQL"]);
    assert!(details(&search_box, cx)[0].ends_with("Not connected"));

    press("enter", cx);

    assert_eq!(
        connection_state(&workspace, MYSQL.0, cx),
        Some(ConnectionState::Connected)
    );
    let search_box = open(&workspace, "ctrl-k", cx);
    type_text("invoices", cx);
    assert_eq!(titles(&search_box, cx), ["invoices"]);
}

#[gpui::test]
fn a_failed_load_says_so_leaves_commands_and_is_retried(cx: &mut TestAppContext) {
    let fake = FakeCore::with_failing_object_names(POSTGRES);
    let (workspace, core, cx) = launch_with(fake, cx);
    connect(&workspace, POSTGRES, cx);
    let search_box = open(&workspace, "ctrl-k", cx);

    let shown = status(&search_box, cx).expect("a status line");
    assert!(
        shown.starts_with("Names of `Local Postgres` could not be loaded"),
        "{shown}"
    );
    assert_eq!(core.loads(), 1, "not retried in a loop");
    type_text("new tab", cx);
    assert_eq!(
        titles(&search_box, cx).first().map(String::as_str),
        Some("New tab")
    );

    press("escape escape", cx);
    open(&workspace, "ctrl-k", cx);
    assert_eq!(core.loads(), 2);
}

#[gpui::test]
fn disconnecting_removes_the_rows_and_a_late_answer_is_ignored(cx: &mut TestAppContext) {
    let (workspace, core, cx) = launch_with(FakeCore::new(), cx);
    connect(&workspace, POSTGRES, cx);
    let search_box = open(&workspace, "ctrl-k", cx);
    type_text("invoices", cx);
    assert_eq!(titles(&search_box, cx), ["invoices"]);

    core.send(Event::ConnectionStateChanged {
        id: POSTGRES,
        state: ConnectionState::Disconnected,
    });
    settle(cx);
    assert!(titles(&search_box, cx).is_empty());

    press("escape escape", cx);
    core.hold_names();
    connect(&workspace, POSTGRES, cx);
    let search_box = open(&workspace, "ctrl-k", cx);
    type_text("invoices", cx);
    assert_eq!(
        status(&search_box, cx).as_deref(),
        Some("Loading names of `Local Postgres`…")
    );
    core.send(Event::ConnectionStateChanged {
        id: POSTGRES,
        state: ConnectionState::Disconnected,
    });
    settle(cx);
    core.release(cx);

    assert!(titles(&search_box, cx).is_empty());
}

#[gpui::test]
fn late_rows_do_not_move_the_highlight_the_user_placed(cx: &mut TestAppContext) {
    let (workspace, core, cx) = launch_with(FakeCore::new(), cx);
    connect(&workspace, POSTGRES, cx);
    core.hold_names();
    let search_box = open(&workspace, "ctrl-k", cx);
    type_text("new", cx);
    press("down", cx);
    let chosen = highlighted(&search_box, cx);
    assert!(chosen.is_some());
    assert_ne!(chosen, titles(&search_box, cx).first().cloned());

    run_names_in_front_of_the_commands(&core, cx);

    assert_eq!(highlighted(&search_box, cx), chosen);
}

/// A table that outranks every command for "new" arrives with the held answer.
fn run_names_in_front_of_the_commands(core: &Core, cx: &mut VisualTestContext) {
    let held = std::mem::take(&mut core.relay.borrow_mut().held);
    for event in held {
        let Event::ObjectNamesLoaded {
            request,
            connection,
            mut names,
        } = event
        else {
            continue;
        };
        names.schemas[0].objects.push(dbased_commands::ObjectName {
            kind: dbased_commands::ObjectKind::Table,
            name: "news".to_string(),
        });
        core.send(Event::ObjectNamesLoaded {
            request,
            connection,
            names,
        });
    }
    settle(cx);
}

#[gpui::test]
fn without_a_move_the_first_row_stays_highlighted(cx: &mut TestAppContext) {
    let (workspace, core, cx) = launch_with(FakeCore::new(), cx);
    connect(&workspace, POSTGRES, cx);
    core.hold_names();
    let search_box = open(&workspace, "ctrl-k", cx);
    type_text("new", cx);

    run_names_in_front_of_the_commands(&core, cx);

    assert_eq!(highlighted(&search_box, cx).as_deref(), Some("news"));
}

#[gpui::test]
fn open_tabs_are_found_and_focused(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    press("ctrl-t", cx);
    let search_box = open(&workspace, "ctrl-k", cx);
    type_text("query 1", cx);
    assert_eq!(titles(&search_box, cx), ["Query 1"]);

    press("enter", cx);

    let active = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.tabs.active().map(|tab| tab.title.clone())
    });
    assert_eq!(active.as_deref(), Some("Query 1"));
    let editor = active_editor(&workspace, cx);
    assert!(editor.update_in(cx, |editor, window, cx| editor.is_focused(window, cx)));
}

#[gpui::test]
fn the_prefix_turns_the_box_into_the_command_list_and_back(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let search_box = open(&workspace, "ctrl-shift-p", cx);
    assert_eq!(
        titles(&search_box, cx).first().map(String::as_str),
        Some("New tab")
    );

    press("backspace", cx);
    assert!(
        titles(&search_box, cx)
            .iter()
            .any(|title| title == "Local Postgres")
    );

    type_text(">new tab", cx);
    assert_eq!(
        titles(&search_box, cx).first().map(String::as_str),
        Some("New tab")
    );
}

#[gpui::test]
fn the_entry_in_the_menu_row_opens_the_box(cx: &mut TestAppContext) {
    let (_, cx) = launch(cx);

    super::click("search-entry", cx);
    settle(cx);

    assert!(dialog_open(cx));
}
