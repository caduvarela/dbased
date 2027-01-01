//! The saved session (docs/PROJECT.md 18): saving, restoring and reopening over a FakeCore
//! that keeps what was saved.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use dbased_commands::{
    COMMAND_CAPACITY, Command, ConnectionId, EVENT_CAPACITY, Event, RestoredSession,
    SavedConnection, SavedEditor, SavedTab, SavedTabId, SavedText, SessionLayout, SessionNotice,
    StorageProblem, TableName, bridge, fake::FakeCore,
};
use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use gpui_component::Root;

use super::{
    active_editor, browse_ids, click, confirm_alert, dialog_open, open_dialog, panel, set_text,
    settle, tab_count,
};
use crate::{
    StartupNotice, connection_dialog::Field, fill_workspace, init, settings::SettingsStore,
    workspace::Workspace,
};

mod panes;

/// A FakeCore whose commands are recorded and whose answers can be held back.
#[derive(Clone)]
struct Recorded {
    core: Rc<RefCell<FakeCore>>,
    commands: Rc<RefCell<Vec<Command>>>,
    holding: Rc<Cell<bool>>,
    held: Rc<RefCell<Vec<Event>>>,
    events: async_channel::Sender<Event>,
}

impl Recorded {
    fn saves(&self) -> Vec<(SessionLayout, Vec<SavedText>)> {
        self.commands
            .borrow()
            .iter()
            .filter_map(|command| match command {
                Command::SaveSession { layout, texts, .. } => {
                    Some((layout.as_ref().clone(), texts.clone()))
                }
                _ => None,
            })
            .collect()
    }

    fn sent(&self, wanted: fn(&Command) -> bool) -> usize {
        self.commands
            .borrow()
            .iter()
            .filter(|command| wanted(command))
            .count()
    }

    fn release(&self) {
        self.holding.set(false);
        for event in self.held.borrow_mut().drain(..) {
            self.events.try_send(event).expect("room for the answer");
        }
    }

    /// What the next start would be handed.
    fn next_start(&self) -> RestoredSession {
        self.core.borrow().saved_session()
    }

    fn saved_text_of(&self, id: SavedTabId) -> Option<String> {
        let session = self.next_start();
        let text = session.texts.iter().find(|text| text.tab == id)?;
        Some(text.text.to_string())
    }
}

/// Opens a window restored from `restored`, as `dbased_ui::run` does, before any event.
fn start(
    core: FakeCore,
    restored: RestoredSession,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Recorded, &mut VisualTestContext) {
    start_with(core, None, restored, &[], cx)
}

fn start_with<'a>(
    core: FakeCore,
    store: Option<&SettingsStore>,
    restored: RestoredSession,
    notices: &[StartupNotice],
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, Recorded, &'a mut VisualTestContext) {
    let (ui_link, core_link) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
    let recorded = Recorded {
        core: Rc::new(RefCell::new(core)),
        commands: Rc::default(),
        holding: Rc::default(),
        held: Rc::default(),
        events: core_link.events.clone(),
    };
    let serving = recorded.clone();
    cx.foreground_executor()
        .spawn(async move {
            let initial = serving.core.borrow().initial_events();
            for event in initial {
                core_link.events.send(event).await.ok();
            }
            while let Ok(command) = core_link.commands.recv().await {
                serving.commands.borrow_mut().push(command.clone());
                let is_save = matches!(command, Command::SaveSession { .. });
                let events = serving.core.borrow_mut().handle(command);
                if is_save && serving.holding.get() {
                    serving.held.borrow_mut().extend(events);
                    continue;
                }
                for event in events {
                    core_link.events.send(event).await.ok();
                }
            }
        })
        .detach();
    cx.update(init);
    super::release_app_at_end(cx);
    let (root, cx) = cx.add_window_view(|window, cx| {
        let workspace = cx.new(|cx| Workspace::new(ui_link, window, cx));
        fill_workspace(&workspace, store, restored, notices, window, cx);
        Root::new(workspace, window, cx)
    });
    cx.run_until_parked();
    let workspace = root.read_with(cx, |root, _| root.view().clone());
    let workspace = workspace
        .downcast::<Workspace>()
        .unwrap_or_else(|_| panic!("the root view is the workspace"));
    (workspace, recorded, cx)
}

fn fresh() -> RestoredSession {
    RestoredSession {
        saving: true,
        ..RestoredSession::default()
    }
}

/// The whole start of the binary, whose settings are read before the window is complete.
#[gpui::test]
fn the_app_opens_whatever_the_settings_say_of_updates(cx: &mut TestAppContext) {
    let notices = [StartupNotice::KeychainUnavailable {
        reason: "no keychain".into(),
    }];
    for (config, checks) in [
        ("", 0),
        ("[general]\ncheck_updates = false\n", 0),
        ("[general]\ncheck_updates = true\n", 1),
        ("not a config", 0),
    ] {
        let directory = tempfile::tempdir().expect("a directory");
        std::fs::write(directory.path().join("config.toml"), config).expect("a config file");
        let store = SettingsStore::at(directory.path());

        let (workspace, recorded, cx) =
            start_with(FakeCore::new(), Some(&store), fresh(), &notices, cx);
        settle(cx);

        assert_eq!(tab_count(&workspace, cx), 1, "{config}");
        let sent = recorded.sent(|command| matches!(command, Command::CheckForUpdate { .. }));
        assert_eq!(sent, checks, "{config}");
    }
}

fn wait(duration: Duration, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(duration);
    cx.run_until_parked();
}

fn editor_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    let editor = active_editor(workspace, cx);
    editor.read_with(cx, |editor, cx| {
        editor.editor().read(cx).value().to_string()
    })
}

fn windows_open(cx: &mut VisualTestContext) -> usize {
    cx.cx.update(|cx| cx.windows().len())
}

fn postgres() -> SavedConnection {
    SavedConnection {
        id: ConnectionId(1),
        name: FakeCore::new()
            .initial_events()
            .into_iter()
            .find_map(|event| match event {
                Event::ConnectionsChanged { connections, .. } => connections
                    .into_iter()
                    .find(|connection| connection.id == ConnectionId(1))
                    .map(|connection| connection.settings.name),
                _ => None,
            })
            .expect("the first connection"),
    }
}

fn editor_tab(id: u64, connection: Option<SavedConnection>) -> SavedEditor {
    SavedEditor {
        parameters: Vec::new(),
        asks_parameters: true,
        id: SavedTabId(id),
        connection,
        number: id,
        name: None,
        file: None,
        file_stamp: None,
        anchor: 0,
        cursor: 0,
        scroll: (0.0, 0.0),
    }
}

fn session_of(tabs: Vec<(SavedEditor, &str)>, active: usize) -> RestoredSession {
    let texts = tabs
        .iter()
        .map(|(editor, text)| SavedText {
            tab: editor.id,
            text: (*text).into(),
        })
        .collect();
    RestoredSession {
        layout: SessionLayout {
            tabs: tabs
                .into_iter()
                .map(|(editor, _)| SavedTab::Editor(editor))
                .collect(),
            active: Some(active),
            ..SessionLayout::default()
        },
        texts,
        saving: true,
        notices: Vec::new(),
    }
}

/// A core that already holds `session`, as the files would.
fn core_holding(session: &RestoredSession) -> FakeCore {
    let mut core = FakeCore::new();
    core.handle(Command::SaveSession {
        request: dbased_commands::RequestId(999),
        layout: Box::new(session.layout.clone()),
        texts: session.texts.clone(),
    });
    core
}

#[gpui::test]
fn typing_is_saved_once_after_half_a_second(cx: &mut TestAppContext) {
    let (_, core, cx) = start(FakeCore::new(), fresh(), cx);
    wait(Duration::from_secs(1), cx);
    let before = core.saves().len();

    cx.simulate_input("select 1");
    wait(Duration::from_millis(400), cx);
    assert_eq!(core.saves().len(), before);
    wait(Duration::from_millis(200), cx);

    let saves = core.saves();
    assert_eq!(saves.len(), before + 1);
    let (_, texts) = saves.last().expect("a save");
    assert_eq!(texts.len(), 1);
    assert_eq!(&*texts[0].text, "select 1");
}

#[gpui::test]
fn typing_without_a_pause_is_saved_and_one_save_waits_for_the_last(cx: &mut TestAppContext) {
    let (_, core, cx) = start(FakeCore::new(), fresh(), cx);
    wait(Duration::from_secs(1), cx);
    let before = core.saves().len();

    for _ in 0..25 {
        cx.simulate_input("a");
        wait(Duration::from_millis(200), cx);
    }
    assert!(core.saves().len() >= before + 2);

    wait(Duration::from_secs(1), cx);
    core.holding.set(true);
    let in_flight = core.saves().len() + 1;
    for _ in 0..25 {
        cx.simulate_input("b");
        wait(Duration::from_millis(200), cx);
    }
    assert_eq!(core.saves().len(), in_flight);

    core.release();
    wait(Duration::from_secs(1), cx);
    assert_eq!(core.saves().len(), in_flight + 1);
}

#[gpui::test]
fn three_tabs_return_with_the_second_active_and_only_it_filled(cx: &mut TestAppContext) {
    let lines = "select 1;\n".repeat(200);
    let mut second = editor_tab(2, Some(postgres()));
    second.anchor = 1500;
    second.cursor = 1506;
    second.scroll = (0.0, -2000.0);
    let session = session_of(
        vec![
            (editor_tab(1, Some(postgres())), "one"),
            (second, &lines),
            (editor_tab(3, None), "three"),
        ],
        1,
    );

    let (workspace, core, cx) = start(core_holding(&session), session, cx);
    settle(cx);

    assert_eq!(tab_count(&workspace, cx), 3);
    let editor = active_editor(&workspace, cx);
    editor.read_with(cx, |editor, cx| {
        let state = editor.editor().read(cx);
        assert_eq!(state.value().to_string(), lines);
        assert_eq!(state.selected_range(), 1500..1506);
        assert_eq!(state.cursor(), 1506);
        assert_eq!(state.scroll_offset().y.as_f32(), -2000.0);
    });
    let filled = workspace.read_with(cx, |workspace, cx| workspace.filled_editors(cx));
    assert_eq!(filled, 1);
    let connecting = core.sent(|command| {
        matches!(
            command,
            Command::Connect { .. } | Command::Execute { .. } | Command::OpenBrowse { .. }
        )
    });
    assert_eq!(connecting, 0);
    // @NOTE: the tab without a connection is not opened in the Core.
    assert_eq!(
        core.sent(|command| matches!(command, Command::OpenTab { .. })),
        2
    );
    wait(Duration::from_secs(10), cx);
    let held = core.next_start();
    assert_eq!(held.texts.len(), 3);
}

#[gpui::test]
fn what_was_typed_right_before_quitting_is_saved(cx: &mut TestAppContext) {
    let (_, core, cx) = start(FakeCore::new(), fresh(), cx);
    wait(Duration::from_secs(1), cx);

    cx.simulate_input("select 'last words'");
    cx.simulate_keystrokes("ctrl-q");
    cx.cx.run_until_parked();

    assert_eq!(windows_open(cx), 0);
    let saves = core.saves();
    let (layout, _) = saves.last().expect("a last save");
    let id = layout.editors().next().expect("a tab").id;
    assert_eq!(
        core.saved_text_of(id).as_deref(),
        Some("select 'last words'")
    );
}

#[gpui::test]
fn losing_the_focus_saves_at_once(cx: &mut TestAppContext) {
    let (_, core, cx) = start(FakeCore::new(), fresh(), cx);
    wait(Duration::from_secs(1), cx);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let before = core.saves().len();

    cx.simulate_input("select 2");
    cx.deactivate_window();
    cx.run_until_parked();

    assert_eq!(core.saves().len(), before + 1);
}

#[gpui::test]
fn a_tab_whose_connection_changed_name_keeps_its_text(cx: &mut TestAppContext) {
    let gone = SavedConnection {
        id: ConnectionId(1),
        name: "another server".to_string(),
    };
    let session = session_of(
        vec![(editor_tab(1, Some(gone.clone())), "delete from x")],
        0,
    );

    let (workspace, core, cx) = start(core_holding(&session), session, cx);
    settle(cx);

    assert_eq!(editor_text(&workspace, cx), "delete from x");
    assert_eq!(
        core.sent(|command| matches!(command, Command::OpenTab { .. })),
        0
    );
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let tab = state.tabs.active().expect("a tab");
        assert_eq!(state.tab_connection_name(tab), "Unknown connection");
        assert!(!state.can_run(tab.id));
    });
    cx.simulate_input("y");
    wait(Duration::from_secs(1), cx);
    let saves = core.saves();
    let (layout, _) = saves.last().expect("a save");
    let kept = layout.editors().next().expect("a tab");
    assert_eq!(kept.connection, Some(gone));
}

#[gpui::test]
fn picking_another_connection_keeps_the_saved_tab(cx: &mut TestAppContext) {
    let (workspace, core, cx) = start(FakeCore::new(), fresh(), cx);
    cx.simulate_input("select 3");
    wait(Duration::from_secs(1), cx);
    let first = core.saves().last().expect("a save").0.clone();

    let editor = active_editor(&workspace, cx);
    editor.update(cx, |_, cx| {
        cx.emit(crate::editor_panel::EditorPanelEvent::ConnectionPicked(
            ConnectionId(2),
        ));
    });
    wait(Duration::from_secs(1), cx);

    let second = core.saves().last().expect("a save").0.clone();
    let id = |layout: &SessionLayout| layout.editors().next().map(|editor| editor.id);
    assert_eq!(id(&first), id(&second));
    let connection = second
        .editors()
        .next()
        .and_then(|editor| editor.connection.as_ref())
        .map(|connection| connection.id);
    assert_eq!(connection, Some(ConnectionId(2)));
}

fn browse_session() -> RestoredSession {
    let layout = SessionLayout {
        tabs: vec![SavedTab::Browse {
            connection: postgres(),
            table: TableName {
                schema: "public".to_string(),
                name: "users".to_string(),
            },
        }],
        active: Some(0),
        ..SessionLayout::default()
    };
    RestoredSession {
        layout,
        saving: true,
        ..RestoredSession::default()
    }
}

#[gpui::test]
fn a_browse_tab_returns_not_loaded_and_load_connects(cx: &mut TestAppContext) {
    let (workspace, core, cx) = start(FakeCore::new(), browse_session(), cx);
    settle(cx);
    let browse = browse_ids(&workspace, cx)[0];
    assert_eq!(tab_count(&workspace, cx), 0);
    assert_eq!(
        core.sent(|command| matches!(command, Command::Connect { .. })),
        0
    );
    assert!(cx.debug_bounds("browse-load").is_some());

    click("browse-load", cx);

    assert_eq!(
        core.sent(|command| matches!(command, Command::Connect { .. })),
        1
    );
    assert!(panel(&workspace, browse, cx).read_with(cx, |panel, _| panel.has_grid()));
}

#[gpui::test]
fn a_browse_tab_not_loaded_yet_follows_a_rename(cx: &mut TestAppContext) {
    let (workspace, core, cx) = start(FakeCore::new(), browse_session(), cx);
    settle(cx);

    let dialog = open_dialog(&workspace, Some(postgres().id), cx);
    set_text(&dialog, Field::Name, "Renamed", cx);
    click("save-connection", cx);
    wait(Duration::from_secs(1), cx);

    let saves = core.saves();
    let layout = &saves.last().expect("a save").0;
    let Some(SavedTab::Browse { connection, .. }) = layout.tabs.first() else {
        panic!("the browse tab is saved: {layout:?}");
    };
    assert_eq!(connection.name, "Renamed");
}

#[gpui::test]
fn enter_loads_a_restored_browse_tab(cx: &mut TestAppContext) {
    let (_, core, cx) = start(FakeCore::new(), browse_session(), cx);
    settle(cx);

    cx.simulate_keystrokes("enter");
    settle(cx);

    assert_eq!(
        core.sent(|command| matches!(command, Command::OpenBrowse { .. })),
        1
    );
}

#[gpui::test]
fn a_table_passed_over_by_ctrl_tab_is_neither_loaded_nor_connected(cx: &mut TestAppContext) {
    let mut session = session_of(vec![(editor_tab(1, None), "")], 0);
    session.layout.tabs.extend(browse_session().layout.tabs);
    let (workspace, core, cx) = start(FakeCore::new(), session, cx);
    settle(cx);

    for keys in ["ctrl-tab", "ctrl-tab", "ctrl-shift-tab"] {
        cx.simulate_keystrokes(keys);
    }
    settle(cx);

    assert!(workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).browses.active().is_some()
    }));
    let asks_data = |command: &Command| {
        matches!(
            command,
            Command::Connect { .. } | Command::OpenBrowse { .. }
        )
    };
    assert_eq!(core.sent(asks_data), 0);
    assert!(cx.debug_bounds("browse-load").is_some());
}

#[gpui::test]
fn a_closed_tab_reopens_also_after_a_restart(cx: &mut TestAppContext) {
    let (workspace, core, cx) = start(FakeCore::new(), fresh(), cx);
    cx.simulate_input("select 4;\nselect 5");
    cx.simulate_keystrokes("left left");
    let cursor = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
        let editor = active_editor(workspace, cx);
        editor.read_with(cx, |editor, cx| editor.editor().read(cx).cursor())
    };
    let at = cursor(&workspace, cx);
    cx.simulate_keystrokes("ctrl-w");
    wait(Duration::from_secs(1), cx);
    assert_eq!(tab_count(&workspace, cx), 0);
    let session = core.next_start();
    assert_eq!(session.layout.closed.len(), 1);

    cx.simulate_keystrokes("ctrl-shift-t");
    settle(cx);

    assert_eq!(editor_text(&workspace, cx), "select 4;\nselect 5");
    assert_eq!(cursor(&workspace, cx), at);
    wait(Duration::from_secs(1), cx);
    assert!(core.next_start().layout.closed.is_empty());

    let (restarted, _, cx) = start(core_holding(&session), session, cx);
    settle(cx);
    assert_eq!(tab_count(&restarted, cx), 1);
    cx.simulate_keystrokes("ctrl-shift-t");
    settle(cx);
    assert_eq!(tab_count(&restarted, cx), 2);
    assert_eq!(editor_text(&restarted, cx), "select 4;\nselect 5");
    assert_eq!(cursor(&restarted, cx), at);
}

#[gpui::test]
fn a_failed_save_shows_in_the_status_bar_until_one_works(cx: &mut TestAppContext) {
    let (workspace, core, cx) = start(FakeCore::with_failing_session(), fresh(), cx);
    cx.simulate_input("select 6");
    wait(Duration::from_secs(1), cx);

    let warning = workspace.update(cx, |workspace, cx| workspace.session_warning(cx));
    let warning = warning.expect("a warning");
    assert!(
        warning.starts_with("SQL text is not being saved:"),
        "{warning}"
    );
    assert!(cx.debug_bounds("session-status").is_some());
    let attempts = core.saves().len();
    wait(Duration::from_secs(31), cx);
    assert_eq!(core.saves().len(), attempts + 1);

    core.core.replace(FakeCore::new());
    wait(Duration::from_secs(31), cx);
    assert_eq!(
        workspace.update(cx, |workspace, cx| workspace.session_warning(cx)),
        None
    );
}

#[gpui::test]
fn the_screenshot_of_a_session_that_is_not_saved_shows_the_warning(cx: &mut TestAppContext) {
    let scenario = crate::workspace::scenario_sessions::saving_nothing();
    let core = if scenario.saving_fails {
        FakeCore::with_failing_session()
    } else {
        FakeCore::new()
    };
    let (workspace, _, cx) = start(core, scenario.restored, cx);

    wait(Duration::from_secs(35), cx);

    let warning = workspace.update(cx, |workspace, cx| workspace.session_warning(cx));
    assert!(warning.is_some_and(|warning| warning.contains("disk is full")));
    assert!(cx.debug_bounds("session-status").is_some());
}

#[gpui::test]
fn quitting_while_saving_fails_asks_first(cx: &mut TestAppContext) {
    let (_, _, cx) = start(FakeCore::with_failing_session(), fresh(), cx);
    cx.simulate_input("select 7");

    cx.simulate_keystrokes("ctrl-q");
    settle(cx);

    assert!(dialog_open(cx));
    assert_eq!(windows_open(cx), 1);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!dialog_open(cx));

    cx.simulate_keystrokes("ctrl-q");
    settle(cx);

    assert!(dialog_open(cx));
    confirm_alert(cx);
    assert_eq!(windows_open(cx), 0);
}

#[gpui::test]
fn a_text_over_the_limit_warns_and_quitting_asks(cx: &mut TestAppContext) {
    let session = session_of(vec![(editor_tab(1, None), "small")], 0);
    let (workspace, core, cx) = start(core_holding(&session), session, cx);
    let huge = "x".repeat(6 * 1024 * 1024);

    let editor = active_editor(&workspace, cx);
    editor.update_in(cx, |editor, window, cx| editor.set_text(&huge, window, cx));
    wait(Duration::from_secs(11), cx);

    let warning = workspace.update(cx, |workspace, cx| workspace.session_warning(cx));
    assert!(warning.expect("a warning").contains("over 5 MB"));
    assert_eq!(core.saved_text_of(SavedTabId(1)).as_deref(), Some("small"));
    cx.simulate_keystrokes("ctrl-q");
    settle(cx);
    assert!(dialog_open(cx));
}

#[gpui::test]
fn a_new_tab_over_the_limit_is_sent_empty_once(cx: &mut TestAppContext) {
    let (workspace, core, cx) = start(FakeCore::new(), fresh(), cx);
    let huge = "x".repeat(6 * 1024 * 1024);
    let editor = active_editor(&workspace, cx);

    editor.update_in(cx, |editor, window, cx| editor.set_text(&huge, window, cx));
    wait(Duration::from_secs(11), cx);

    let layout = core.next_start().layout;
    let id = layout.editors().next().expect("a tab").id;
    assert_eq!(core.saved_text_of(id).as_deref(), Some(""));
}

#[gpui::test]
fn turning_saving_off_asks_and_then_quitting_with_text_asks(cx: &mut TestAppContext) {
    let (workspace, core, cx) = start(FakeCore::new(), fresh(), cx);
    cx.simulate_input("select 8");
    wait(Duration::from_secs(1), cx);

    cx.simulate_keystrokes("ctrl-,");
    settle(cx);
    click("settings-restore-session", cx);
    assert_eq!(
        core.sent(|command| matches!(command, Command::SetSessionSaving { .. })),
        0
    );
    confirm_alert(cx);

    assert!(!workspace.read_with(cx, |workspace, _| workspace.session_saving()));
    assert!(core.next_start().texts.is_empty());
    cx.simulate_keystrokes("escape");
    settle(cx);
    let saves = core.saves().len();
    wait(Duration::from_secs(10), cx);
    assert_eq!(core.saves().len(), saves);
    cx.simulate_keystrokes("ctrl-q");
    settle(cx);
    assert!(dialog_open(cx));
}

#[gpui::test]
fn what_did_not_come_back_is_said(cx: &mut TestAppContext) {
    let tabs = vec![(editor_tab(1, None), ""), (editor_tab(2, None), "select 2")];
    let mut session = session_of(tabs, 0);
    session.notices = vec![
        SessionNotice::TextMissing { tab: SavedTabId(1) },
        SessionNotice::Recovered { tab: SavedTabId(2) },
        SessionNotice::NotSaving {
            problem: StorageProblem::PermissionDenied,
        },
    ];

    let (workspace, _, cx) = start(FakeCore::new(), session, cx);

    let notice = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    });
    assert_eq!(notice.as_deref(), Some("The text of “Query 1” is missing."));
    let recovered = workspace.update(cx, |workspace, cx| workspace.recovered_message(cx));
    assert_eq!(
        recovered.as_deref(),
        Some("Query 2 was recovered: its text was still saved from an earlier session.")
    );
    assert!(cx.debug_bounds("session-recovered").is_some());
    click("session-recovered", cx);
    assert!(cx.debug_bounds("session-recovered").is_none());
    let warning = workspace.update(cx, |workspace, cx| workspace.session_warning(cx));
    assert_eq!(
        warning.as_deref(),
        Some("SQL text is not being saved: no permission to write in the session folder")
    );
}

#[gpui::test]
fn expanded_nodes_open_again_only_once_the_user_connects(cx: &mut TestAppContext) {
    let (workspace, core, cx) = start(FakeCore::new(), fresh(), cx);
    super::open_public(&workspace, cx);
    settle(cx);
    let open = super::labels(&workspace, cx);
    wait(Duration::from_secs(10), cx);
    let session = core.next_start();
    assert!(!session.layout.expanded.is_empty());

    let (restarted, core, cx) = start(core_holding(&session), session, cx);
    settle(cx);
    assert_eq!(
        core.sent(|command| matches!(command, Command::Connect { .. })),
        0
    );
    assert!(!super::labels(&restarted, cx).contains(&"users".to_string()));

    restarted.update(cx, |workspace, cx| workspace.connect(ConnectionId(1), cx));
    settle(cx);

    assert_eq!(super::labels(&restarted, cx), open);
}

#[gpui::test]
fn a_restored_production_tab_is_marked_before_connecting_and_running_it_asks(
    cx: &mut TestAppContext,
) {
    let session = session_of(
        vec![(editor_tab(1, Some(postgres())), "delete from users")],
        0,
    );
    let (workspace, recorded, cx) = start(FakeCore::with_production(), session, cx);
    settle(cx);

    workspace.update(cx, |workspace, cx| workspace.force_title_bar(cx));
    settle(cx);

    for mark in ["title-environment", "status-environment", "tab-environment"] {
        assert!(cx.debug_bounds(mark).is_some(), "{mark}");
    }
    assert_eq!(recorded.sent(|c| matches!(c, Command::Connect { .. })), 0);
    let editor = active_editor(&workspace, cx);
    editor.update_in(cx, |editor, window, cx| editor.focus(window, cx));
    cx.run_until_parked();

    cx.simulate_keystrokes("ctrl-enter");
    settle(cx);

    assert!(dialog_open(cx));
    assert_eq!(recorded.sent(|c| matches!(c, Command::Execute { .. })), 0);
    assert_eq!(recorded.sent(|c| matches!(c, Command::Connect { .. })), 0);
    click("write-run", cx);
    let runs = |c: &Command| {
        matches!(
            c,
            Command::Execute {
                confirmed: true,
                ..
            }
        )
    };
    assert!(recorded.sent(runs) >= 1);
    let unconfirmed = |c: &Command| {
        matches!(
            c,
            Command::Execute {
                confirmed: false,
                ..
            }
        )
    };
    assert_eq!(recorded.sent(unconfirmed), 0);
}

#[gpui::test]
fn closing_a_folder_is_saved(cx: &mut TestAppContext) {
    let (workspace, recorded, cx) = start(FakeCore::with_folders(), fresh(), cx);
    wait(Duration::from_secs(1), cx);
    let state = workspace.read_with(cx, |workspace, _| workspace.state().clone());
    let folder = state.read_with(cx, |state, _| state.connections.folders()[0].id);

    state.update(cx, |state, cx| {
        state.explorer.set_folder_open(folder, false);
        cx.notify();
    });
    wait(Duration::from_secs(6), cx);

    assert_eq!(recorded.next_start().layout.closed_folders, [folder]);
}

#[gpui::test]
fn a_folder_closed_last_time_starts_closed(cx: &mut TestAppContext) {
    let folder = FakeCore::with_folders()
        .initial_events()
        .into_iter()
        .find_map(|event| match event {
            Event::ConnectionsChanged { folders, .. } => folders.first().map(|folder| folder.id),
            _ => None,
        })
        .expect("a folder");
    let mut session = fresh();
    session.layout.closed_folders = vec![folder];

    let (workspace, recorded, cx) = start(FakeCore::with_folders(), session, cx);
    wait(Duration::from_secs(6), cx);

    let is_open = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).explorer.is_folder_open(folder)
    });
    assert!(!is_open);
    // @NOTE: opening as it was is not a change to save over the files.
    let saved = recorded.saves();
    assert!(
        saved
            .iter()
            .all(|(layout, _)| layout.closed_folders == [folder])
    );
}

/// Releases a key too, which the buttons and the dialog's runs answer to.
fn run_all(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-shift-enter");
    settle(cx);
}

fn asked_fields(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    let dialog = workspace
        .read_with(cx, |workspace, _| workspace.parameters_dialog())
        .expect("the values dialog");
    dialog.read_with(cx, |dialog, cx| {
        (0..2).map(|index| dialog.field_text(index, cx)).collect()
    })
}

#[gpui::test]
fn values_survive_a_closed_tab_and_a_restart_and_secrets_are_asked_again(cx: &mut TestAppContext) {
    const SCRIPT: &str = "select 4 where a = :status and t = :api_token";
    let (workspace, core, cx) = start(FakeCore::new(), fresh(), cx);
    cx.simulate_input(SCRIPT);
    settle(cx);
    run_all(cx);
    cx.simulate_input("late");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("hunter2");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(!dialog_open(cx));
    wait(Duration::from_secs(2), cx);
    let session = core.next_start();
    let written = format!("{:?}", session.layout);
    assert!(written.contains(":api_token"), "{written}");
    assert!(!written.contains("hunter2"), "{written}");

    cx.simulate_keystrokes("ctrl-w");
    wait(Duration::from_secs(1), cx);
    cx.simulate_keystrokes("ctrl-shift-t");
    settle(cx);
    run_all(cx);
    assert!(dialog_open(cx), "a reopened tab asks for its secret again");
    assert_eq!(asked_fields(&workspace, cx), ["late", ""]);
    cx.simulate_keystrokes("escape");

    let (restarted, _, cx) = start(core_holding(&session), session, cx);
    settle(cx);
    run_all(cx);
    assert!(dialog_open(cx));
    assert_eq!(asked_fields(&restarted, cx), ["late", ""]);
}

#[gpui::test]
fn a_tab_keeps_its_file_when_reopened_and_after_a_restart(cx: &mut TestAppContext) {
    let session = session_of(vec![(editor_tab(1, None), "select 1")], 0);
    let (workspace, core, cx) = start(FakeCore::new(), session, cx);
    // @NOTE: never written: the Core here is the fake one.
    let folder = std::env::temp_dir().join("dbased-fake-queries");
    let state = workspace.read_with(cx, |workspace, _| workspace.state().clone());
    state.update(cx, |state, _| state.query_folder = Some(folder.clone()));
    settle(cx);
    let file = folder.join("Query 1.sql");

    cx.simulate_keystrokes("ctrl-s");
    wait(Duration::from_secs(1), cx);
    cx.simulate_keystrokes("ctrl-w");
    wait(Duration::from_secs(1), cx);
    cx.simulate_keystrokes("ctrl-shift-t");
    wait(Duration::from_secs(1), cx);

    let saved = core.next_start();
    let files: Vec<_> = saved.layout.editors().map(|tab| tab.file.clone()).collect();
    assert_eq!(files, [Some(file.clone())]);

    let (restarted, core, cx) = start(core_holding(&saved), saved, cx);
    settle(cx);
    cx.simulate_keystrokes("ctrl-s");
    settle(cx);
    let sent = core.sent(|command| {
        matches!(
            command,
            Command::SaveQuery {
                target: dbased_commands::QueryTarget::File { .. },
                ..
            }
        )
    });
    assert_eq!(sent, 1);
    assert_eq!(tab_count(&restarted, cx), 1);
}
