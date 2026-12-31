//! Exporting and importing connections (docs/PROJECT.md 33.3). `FakeCore` reads and writes
//! no file: every file holds its sample.

use std::path::PathBuf;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, ConnectionsFileProblem, ErrorInfo, ErrorKind, Event,
    FolderId, ImportAction, ImportCounts, ImportFound, ImportPlan, ImportPlanId, PlannedConnection,
    RequestId, bridge, fake::FakeCore,
};
use dbased_commands::{Endpoint, FileEndpoint};
use gpui::{Action as _, Entity, TestAppContext, VisualTestContext};

use super::{Sent, click, commands, dialog_open, launch_on, launch_over, press_key, settle};
use crate::{
    actions::{ExportConnections, ImportConnections},
    workspace::Workspace,
};

const POSTGRES: ConnectionId = ConnectionId(1);
const MYSQL: ConnectionId = ConnectionId(2);
const SQLITE: ConnectionId = ConnectionId(3);
const TARGET: &str = "//nonexistent-dbased-test/share/dbased-connections.toml";

fn on_screen(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn open_export(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.dispatch_action(ExportConnections.boxed_clone(), cx));
    settle(cx);
    assert!(dialog_open(cx), "the export dialog opens");
}

/// Picks a file of this name in the chooser the import action brings up.
fn open_import(name: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.dispatch_action(ImportConnections.boxed_clone(), cx));
    cx.run_until_parked();
    assert!(cx.did_prompt_for_paths(), "a file is asked for first");
    let path = PathBuf::from(format!("//nonexistent-dbased-test/share/{name}"));
    cx.simulate_path_prompt_response(|_| Some(vec![path]));
    settle(cx);
    assert!(dialog_open(cx), "the import dialog opens");
}

fn save_as(cx: &mut VisualTestContext) {
    assert!(cx.did_prompt_for_new_path(), "the file is asked for");
    cx.simulate_new_path_selection(|_| Some(PathBuf::from(TARGET)));
    settle(cx);
}

fn exported(sent: &Sent) -> Option<(Vec<FolderId>, Vec<ConnectionId>)> {
    commands(sent)
        .into_iter()
        .rev()
        .find_map(|command| match command {
            Command::ExportConnections {
                folders,
                connections,
                ..
            } => Some((folders, connections)),
            _ => None,
        })
}

fn imported(sent: &Sent) -> Option<Vec<ImportAction>> {
    commands(sent)
        .into_iter()
        .rev()
        .find_map(|command| match command {
            Command::ImportConnections { actions, .. } => Some(actions),
            _ => None,
        })
}

fn names(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        let items = workspace.state().read(cx).connections.items();
        items.iter().map(|one| one.settings.name.clone()).collect()
    })
}

fn notice(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    })
}

#[gpui::test]
fn everything_is_exported_as_the_dialog_opens(cx: &mut TestAppContext) {
    let (_, sent, cx) = launch_on(FakeCore::with_folders(), cx);
    open_export(cx);
    assert!(on_screen("share-password-note", cx));

    press_key("enter", cx);
    save_as(cx);

    let folders = vec![FolderId(1), FolderId(2)];
    let connections = vec![POSTGRES, MYSQL, SQLITE];
    assert_eq!(exported(&sent), Some((folders, connections)));
    assert!(on_screen("share-done", cx));
    assert!(on_screen("share-open-folder", cx));
    press_key("enter", cx);
    assert!(!dialog_open(cx));
}

#[gpui::test]
fn space_unmarks_a_connection_and_a_folder_marks_all_of_its_own(cx: &mut TestAppContext) {
    let (_, sent, cx) = launch_on(FakeCore::with_folders(), cx);
    open_export(cx);

    press_key("down", cx);
    press_key("space", cx);
    press_key("enter", cx);
    save_as(cx);

    // @NOTE: a folder marked in part is left to the Core, which takes it along.
    let part = (vec![FolderId(2)], vec![MYSQL, SQLITE]);
    assert_eq!(exported(&sent), Some(part));
    press_key("escape", cx);

    open_export(cx);
    click("export-row-0", cx);
    click("share-export", cx);
    save_as(cx);
    assert_eq!(exported(&sent), Some((vec![FolderId(2)], vec![SQLITE])));
}

#[gpui::test]
fn nothing_marked_asks_for_no_file(cx: &mut TestAppContext) {
    let (_, sent, cx) = launch_on(FakeCore::new(), cx);
    open_export(cx);

    for _ in 0..3 {
        press_key("space", cx);
        press_key("down", cx);
    }
    press_key("enter", cx);

    assert!(!cx.did_prompt_for_new_path());
    assert_eq!(exported(&sent), None);
    press_key("escape", cx);
    assert!(!dialog_open(cx));
}

#[gpui::test]
fn closing_the_file_chooser_keeps_the_choices(cx: &mut TestAppContext) {
    let (_, sent, cx) = launch_on(FakeCore::new(), cx);
    open_export(cx);

    click("share-export", cx);
    cx.simulate_new_path_selection(|_| None);
    settle(cx);

    assert!(dialog_open(cx));
    assert!(on_screen("export-row-0", cx));
    assert_eq!(exported(&sent), None);
}

#[gpui::test]
fn the_focus_returns_where_it_was(cx: &mut TestAppContext) {
    let (_, _, cx) = launch_on(FakeCore::new(), cx);
    let before = cx.update(|window, cx| window.focused(cx));
    open_export(cx);

    press_key("escape", cx);

    assert!(!dialog_open(cx));
    assert_eq!(cx.update(|window, cx| window.focused(cx)), before);
}

#[gpui::test]
fn each_finding_starts_at_its_default(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_import("dbased-connections.toml", cx);
    assert!(on_screen("share-summary", cx));
    assert!(on_screen("share-new-folders", cx));
    assert!(on_screen("share-unknown-keys", cx));
    assert!(!on_screen("share-changed", cx));

    press_key("enter", cx);

    use ImportAction::{Add, Skip};
    let defaults = vec![Skip, Add, Add, Add, Skip, Skip, Skip, Skip];
    assert_eq!(imported(&sent), Some(defaults));
    assert!(on_screen("share-done", cx));
    assert!(names(&workspace, cx).contains(&"Local MySQL (2)".to_string()));
    press_key("enter", cx);
    assert!(!dialog_open(cx));
}

#[gpui::test]
fn the_keyboard_changes_each_choice(cx: &mut TestAppContext) {
    let (_, sent, cx) = launch_on(FakeCore::new(), cx);
    open_import("dbased-connections.toml", cx);

    // The saved one: Skip, then Add as a copy.
    press_key("space", cx);
    // The taken name: back from "Add as" to Replace.
    press_key("down", cx);
    press_key("left", cx);
    // A new one: Skip.
    press_key("down", cx);
    press_key("right", cx);
    // One that cannot be imported has no choice.
    press_key("end", cx);
    press_key("space", cx);
    press_key("enter", cx);

    use ImportAction::{Add, Replace, Skip};
    let chosen = vec![Add, Replace, Skip, Add, Skip, Skip, Skip, Skip];
    assert_eq!(imported(&sent), Some(chosen));
}

#[gpui::test]
fn a_click_chooses_too(cx: &mut TestAppContext) {
    let (_, sent, cx) = launch_on(FakeCore::new(), cx);
    open_import("dbased-connections.toml", cx);

    click("import-choice-1-skip", cx);
    click("import-choice-0-add", cx);
    click("share-import", cx);

    use ImportAction::{Add, Skip};
    let chosen = vec![Add, Skip, Add, Add, Skip, Skip, Skip, Skip];
    assert_eq!(imported(&sent), Some(chosen));
}

#[gpui::test]
fn skipping_everything_leaves_nothing_to_import(cx: &mut TestAppContext) {
    let (_, sent, cx) = launch_on(FakeCore::new(), cx);
    open_import("dbased-connections.toml", cx);

    for row in 1..4 {
        press_key("down", cx);
        press_key("space", cx);
        assert!(row < 3 || !on_screen("share-new-folders", cx));
    }
    press_key("enter", cx);

    assert_eq!(imported(&sent), None);
    assert!(dialog_open(cx));
}

#[gpui::test]
fn a_file_that_cannot_be_read_says_why(cx: &mut TestAppContext) {
    let (_, sent, cx) = launch_on(FakeCore::new(), cx);

    for name in ["newer", "broken", "large", "many"] {
        open_import(&format!("{name}.toml"), cx);

        assert!(on_screen("share-error", cx), "{name}");
        assert!(!on_screen("share-import", cx), "{name}");
        press_key("enter", cx);
        assert!(!dialog_open(cx), "{name}: Close has the focus");
    }
    assert_eq!(imported(&sent), None);
}

/// A Core that answers only what the test says.
struct Scripted<'a> {
    commands: Box<dyn FnMut() -> Vec<Command> + 'a>,
    events: Box<dyn Fn(Event) + 'a>,
}

fn scripted(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Scripted<'static>, &mut VisualTestContext) {
    let (ui_link, core_link) = bridge(64, 64);
    let (receiver, sender) = (core_link.commands, core_link.events);
    let (workspace, cx) = launch_over(ui_link, cx);
    for event in FakeCore::new().initial_events() {
        sender.try_send(event).expect("room for an event");
    }
    settle(cx);
    let scripted = Scripted {
        commands: Box::new(move || std::iter::from_fn(|| receiver.try_recv().ok()).collect()),
        events: Box::new(move |event| {
            sender.try_send(event).expect("room for an event");
        }),
    };
    (workspace, scripted, cx)
}

impl Scripted<'_> {
    fn answer(&self, event: Event, cx: &mut VisualTestContext) {
        (self.events)(event);
        settle(cx);
    }

    /// The request of the last command about a connections file.
    fn request(&mut self) -> RequestId {
        (self.commands)()
            .into_iter()
            .rev()
            .find_map(|command| match command {
                Command::ReadConnectionsFile { request, .. }
                | Command::ImportConnections { request, .. }
                | Command::ExportConnections { request, .. } => Some(request),
                _ => None,
            })
            .expect("a command about a connections file")
    }
}

fn new_connections(count: usize) -> Box<ImportPlan> {
    let connections = (0..count)
        .map(|index| {
            let name = format!("Database {index}");
            let path = format!("//nonexistent-dbased-test/{index}.sqlite");
            let endpoint = Endpoint::File(FileEndpoint { path: path.into() });
            PlannedConnection {
                name: name.clone(),
                folder: None,
                found: ImportFound::New {
                    settings: Box::new(ConnectionSettings::new(name, endpoint)),
                    warnings: Vec::new(),
                },
            }
        })
        .collect();
    Box::new(ImportPlan {
        id: ImportPlanId(count as u64),
        folders: Vec::new(),
        connections,
        unknown_keys: 0,
    })
}

fn refused(request: RequestId, problem: ConnectionsFileProblem) -> Event {
    Event::RequestFailed {
        request,
        error: ErrorInfo {
            kind: ErrorKind::ConnectionsFile(problem),
            message: "refused".to_string(),
            database: None,
            identity: None,
        },
    }
}

#[gpui::test]
fn a_new_plan_in_place_of_the_import_says_that_something_changed(cx: &mut TestAppContext) {
    let (_, mut core, cx) = scripted(cx);
    open_import("team.toml", cx);
    assert!(on_screen("share-reading", cx));
    let request = core.request();
    let plan = new_connections(1);
    core.answer(Event::ConnectionsFileRead { request, plan }, cx);
    press_key("space", cx);
    press_key("space", cx);

    press_key("enter", cx);
    let request = core.request();
    let plan = new_connections(2);
    core.answer(Event::ConnectionsFileRead { request, plan }, cx);

    assert!(dialog_open(cx));
    assert!(on_screen("share-changed", cx));
    assert!(on_screen("import-row-1", cx));
    press_key("enter", cx);
    let request = core.request();
    let counts = ImportCounts {
        added: 2,
        replaced: 0,
        skipped: 0,
    };
    core.answer(Event::ConnectionsImported { request, counts }, cx);
    assert!(on_screen("share-done", cx));
}

#[gpui::test]
fn a_refused_import_keeps_the_plan(cx: &mut TestAppContext) {
    let (workspace, mut core, cx) = scripted(cx);
    open_import("team.toml", cx);
    let request = core.request();
    let plan = new_connections(1);
    core.answer(Event::ConnectionsFileRead { request, plan }, cx);

    press_key("enter", cx);
    let request = core.request();
    core.answer(
        refused(request, ConnectionsFileProblem::AnswersMismatch),
        cx,
    );

    assert!(on_screen("share-error", cx));
    assert!(on_screen("import-row-0", cx));
    assert!(on_screen("share-import", cx));
    assert_eq!(notice(&workspace, cx), None, "the dialog says it");
}

#[gpui::test]
fn a_failure_after_the_dialog_closed_is_still_told(cx: &mut TestAppContext) {
    let (workspace, mut core, cx) = scripted(cx);
    open_import("team.toml", cx);
    let request = core.request();

    press_key("escape", cx);
    assert!(!dialog_open(cx));
    core.answer(refused(request, ConnectionsFileProblem::TooLarge), cx);

    assert!(notice(&workspace, cx).is_some());
}

#[gpui::test]
fn a_refused_export_says_why_and_can_be_tried_again(cx: &mut TestAppContext) {
    let (_, mut core, cx) = scripted(cx);
    open_export(cx);
    press_key("enter", cx);
    save_as(cx);
    let request = core.request();

    core.answer(refused(request, ConnectionsFileProblem::Unreadable), cx);

    assert!(on_screen("share-error", cx));
    assert!(on_screen("share-export", cx));
}

#[gpui::test]
fn thousands_of_connections_build_only_the_rows_on_screen(cx: &mut TestAppContext) {
    let (_, mut core, cx) = scripted(cx);
    open_import("team.toml", cx);
    let request = core.request();
    let plan = new_connections(5_000);
    core.answer(Event::ConnectionsFileRead { request, plan }, cx);
    assert!(on_screen("import-row-0", cx));
    assert!(!on_screen("import-row-100", cx));

    press_key("end", cx);
    assert!(on_screen("import-row-4999", cx));
    press_key("space", cx);
    press_key("enter", cx);

    let actions = (core.commands)()
        .into_iter()
        .find_map(|command| match command {
            Command::ImportConnections { actions, .. } => Some(actions),
            _ => None,
        });
    let actions = actions.expect("an import");
    assert_eq!(actions.len(), 5_000);
    assert_eq!(actions.last(), Some(&ImportAction::Skip));
}
