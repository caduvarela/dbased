//! Interaction tests of the autocomplete popup: the real keymap over the real input
//! (docs/PROJECT.md 15.1).

use std::sync::{Arc, Mutex};

use dbased_commands::{
    COMMAND_CAPACITY, Command, ConnectionId, EVENT_CAPACITY, Event, bridge, fake::FakeCore,
};
use gpui::{Entity, Focusable as _, Modifiers, TestAppContext, VisualTestContext};
use gpui_component::input::EditorState;

use super::{active_editor, launch, launch_over, settle};
use crate::{
    editor_panel::EditorPanel,
    state::suggest::{RowKind, Status, SuggestionRow, Suggestions},
    workspace::Workspace,
};

struct Open {
    panel: Entity<EditorPanel>,
    editor: Entity<EditorState>,
}

fn write(workspace: &Entity<Workspace>, script: &str, cx: &mut VisualTestContext) -> Open {
    let panel = active_editor(workspace, cx);
    panel.update_in(cx, |panel, window, cx| {
        panel.set_text(script, window, cx);
        panel.focus(window, cx);
    });
    let editor = panel.read_with(cx, |panel, _| panel.editor().clone());
    let end = script.len();
    editor.update(cx, |editor, cx| editor.set_selected_range(end..end, cx));
    cx.run_until_parked();
    Open { panel, editor }
}

fn row(name: &str) -> SuggestionRow {
    SuggestionRow {
        kind: RowKind::Table,
        label: name.to_string(),
        matched: Vec::new(),
        detail: String::new(),
        insert: name.to_string(),
    }
}

fn rows(word: std::ops::Range<usize>, names: &[&str], highlighted: Option<usize>) -> Suggestions {
    Suggestions {
        word,
        rows: names.iter().map(|name| row(name)).collect(),
        highlighted,
        ..Suggestions::default()
    }
}

fn show(open: &Open, suggestions: Suggestions, cx: &mut VisualTestContext) {
    open.panel
        .update(cx, |panel, cx| panel.present(suggestions, cx));
    cx.run_until_parked();
}

/// `select * from us` with two rows for `us`, the first highlighted.
fn popup(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Open {
    let open = write(workspace, "select * from us", cx);
    show(&open, rows(14..16, &["users", "user_roles"], Some(0)), cx);
    open
}

fn text(open: &Open, cx: &mut VisualTestContext) -> String {
    open.editor
        .read_with(cx, |editor, _| editor.value().to_string())
}

fn cursor(open: &Open, cx: &mut VisualTestContext) -> usize {
    open.editor.read_with(cx, |editor, _| editor.cursor())
}

fn is_open(open: &Open, cx: &mut VisualTestContext) -> bool {
    open.panel
        .read_with(cx, |panel, _| panel.suggestions_open())
}

fn highlighted(open: &Open, cx: &mut VisualTestContext) -> Option<String> {
    open.panel
        .read_with(cx, |panel, _| panel.highlighted_suggestion())
}

fn press(keystroke: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystroke);
    cx.run_until_parked();
}

#[gpui::test]
fn tab_accepts_the_highlighted_row_or_the_first(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    press("tab", cx);
    assert_eq!(text(&open, cx), "select * from users");
    assert_eq!(cursor(&open, cx), 19);
    assert!(!is_open(&open, cx));

    let open = write(&workspace, "select * from us", cx);
    show(&open, rows(14..16, &["users", "user_roles"], None), cx);
    press("tab", cx);
    assert_eq!(text(&open, cx), "select * from users");
}

#[gpui::test]
fn enter_takes_only_a_highlighted_row(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    press("enter", cx);
    assert_eq!(text(&open, cx), "select * from users");

    let open = write(&workspace, "select * from us", cx);
    show(&open, rows(14..16, &["users"], None), cx);
    press("enter", cx);
    assert_eq!(text(&open, cx), "select * from us\n");

    let open = write(&workspace, "select * from users", cx);
    show(&open, rows(14..19, &["users"], Some(0)), cx);
    press("enter", cx);
    assert_eq!(text(&open, cx), "select * from users\n");
}

#[gpui::test]
fn up_and_down_move_the_highlight_and_stop_at_the_ends(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = write(&workspace, "select *\nfrom us\n;", cx);
    open.editor
        .update(cx, |editor, cx| editor.set_selected_range(16..16, cx));
    cx.run_until_parked();
    show(&open, rows(14..16, &["users", "user_roles"], None), cx);

    press("down", cx);
    assert_eq!(highlighted(&open, cx).as_deref(), Some("users"));
    press("down", cx);
    press("down", cx);
    assert_eq!(highlighted(&open, cx).as_deref(), Some("user_roles"));
    press("up", cx);
    press("up", cx);
    assert_eq!(highlighted(&open, cx).as_deref(), Some("users"));
    assert_eq!(cursor(&open, cx), 16);
}

#[gpui::test]
fn escape_closes_and_nothing_else_then_behaves_as_before(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    press("escape", cx);
    assert!(!is_open(&open, cx));
    assert_eq!(text(&open, cx), "select * from us");
    press("up", cx);
    assert_eq!(cursor(&open, cx), 0);
}

#[gpui::test]
fn a_reason_alone_takes_no_key_but_escape(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = write(&workspace, "select * from us", cx);
    let reason = Suggestions {
        word: 14..16,
        status: Some(Status::NoTable),
        ..Suggestions::default()
    };
    show(&open, reason.clone(), cx);
    assert!(cx.debug_bounds("suggestion-status").is_some());
    press("tab", cx);
    assert!(text(&open, cx).starts_with("select * from us "));

    let open = write(&workspace, "select * from us", cx);
    show(&open, reason.clone(), cx);
    press("enter", cx);
    assert_eq!(text(&open, cx), "select * from us\n");

    let open = write(&workspace, "select * from us", cx);
    show(&open, reason, cx);
    press("up", cx);
    assert_eq!(cursor(&open, cx), 0);

    let open = write(&workspace, "select * from us", cx);
    show(
        &open,
        Suggestions {
            word: 14..16,
            status: Some(Status::NoTable),
            ..Suggestions::default()
        },
        cx,
    );
    press("escape", cx);
    assert!(!is_open(&open, cx));
}

#[gpui::test]
fn accepting_is_one_undo_step_that_gives_the_typed_text_back(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = write(&workspace, "", cx);
    press("s e l e c t space u .", cx);
    show(&open, rows(9..9, &["email"], None), cx);

    press("tab", cx);
    assert_eq!(text(&open, cx), "select u.email");
    press("x y", cx);
    press("ctrl-z", cx);
    assert_eq!(text(&open, cx), "select u.email");
    press("ctrl-z", cx);
    assert_eq!(text(&open, cx), "select u.");
    let selection = open
        .editor
        .read_with(cx, |editor, _| editor.selected_range());
    assert_eq!(selection, 9..9);
    press("ctrl-z", cx);
    assert_ne!(text(&open, cx), "select u.email");
}

#[gpui::test]
fn accepting_in_the_middle_of_a_word_replaces_the_whole_word(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = write(&workspace, "select nick_x from t", cx);
    open.editor
        .update(cx, |editor, cx| editor.set_selected_range(9..9, cx));
    cx.run_until_parked();
    show(&open, rows(7..13, &["nickname"], Some(0)), cx);
    press("tab", cx);
    assert_eq!(text(&open, cx), "select nickname from t");
    assert_eq!(cursor(&open, cx), 15);
    press("ctrl-z", cx);
    assert_eq!(text(&open, cx), "select nick_x from t");
    assert_eq!(cursor(&open, cx), 9);
}

#[gpui::test]
fn a_click_on_a_row_accepts_it_and_the_editor_keeps_the_keyboard(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    let bounds = cx.debug_bounds("suggestion-1").expect("the second row");
    cx.simulate_click(bounds.center(), Modifiers::none());
    settle(cx);
    assert_eq!(text(&open, cx), "select * from user_roles");
    press("x", cx);
    assert_eq!(text(&open, cx), "select * from user_rolesx");
}

#[gpui::test]
fn shortcuts_close_the_popup_and_still_act(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    for keystroke in ["ctrl-enter", "alt-up", "ctrl-up", "ctrl-a"] {
        let open = popup(&workspace, cx);
        press(keystroke, cx);
        settle(cx);
        assert!(!is_open(&open, cx), "{keystroke}");
        assert_eq!(text(&open, cx), "select * from us", "{keystroke}");
    }
    let has_run = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let tab = state.tabs.active_id().expect("a tab");
        state
            .tabs
            .get(tab)
            .is_some_and(|tab| tab.last_run.is_some())
    });
    assert!(has_run, "Ctrl+Enter ran the statement");
}

#[gpui::test]
fn moving_out_of_the_word_selecting_and_clicking_close_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    workspace.update(cx, |workspace, cx| {
        workspace.connect(dbased_commands::ConnectionId(1), cx);
    });
    settle(cx);
    let open = popup(&workspace, cx);
    press("left", cx);
    assert!(is_open(&open, cx), "still inside the word");
    press("left left", cx);
    assert!(!is_open(&open, cx));

    let open = popup(&workspace, cx);
    press("shift-left", cx);
    assert!(!is_open(&open, cx));

    let open = popup(&workspace, cx);
    let start = open
        .editor
        .read_with(cx, |editor, _| editor.range_to_bounds(&(0..1)))
        .expect("painted");
    cx.simulate_click(start.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(!is_open(&open, cx));

    // @NOTE: gpui reports a blur only in an active window.
    cx.update(|window, _| window.activate_window());
    let open = popup(&workspace, cx);
    workspace.update_in(cx, |workspace, window, cx| {
        let explorer = workspace.explorer().focus_handle(cx);
        explorer.focus(window, cx);
    });
    settle(cx);
    assert!(!is_open(&open, cx), "the explorer took the focus");
}

#[gpui::test]
fn the_side_is_chosen_when_it_opens_and_kept(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    let above = open
        .panel
        .read_with(cx, |panel, _| panel.suggestions_above());
    let first = cx.debug_bounds("suggestions").expect("drawn");
    show(&open, rows(14..16, &["users"], Some(0)), cx);
    let second = cx.debug_bounds("suggestions").expect("drawn");
    assert_eq!(
        open.panel
            .read_with(cx, |panel, _| panel.suggestions_above()),
        above
    );
    assert_eq!(first.origin.x, second.origin.x);
}

#[gpui::test]
fn late_rows_go_below_and_keep_the_highlight(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = popup(&workspace, cx);
    press("down", cx);
    let late = rows(14..16, &["aaa", "users"], Some(0));
    open.panel
        .update(cx, |panel, cx| panel.present_late(late, cx));
    cx.run_until_parked();
    let labels = open
        .panel
        .read_with(cx, |panel, _| panel.suggestion_labels());
    assert_eq!(labels, ["users", "user_roles", "aaa"]);
    assert_eq!(highlighted(&open, cx).as_deref(), Some("user_roles"));
}

#[gpui::test]
fn escape_with_a_running_query_closes_the_popup_first(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let open = write(&workspace, "sleep", cx);
    press("ctrl-enter", cx);
    let can_cancel = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let state = workspace.state().read(cx);
            state
                .tabs
                .active_id()
                .is_some_and(|tab| state.can_cancel(tab))
        })
    };
    assert!(can_cancel(cx), "the statement runs");
    show(&open, rows(0..5, &["sleepers"], None), cx);
    press("escape", cx);
    assert!(!is_open(&open, cx));
    assert!(can_cancel(cx));
    press("escape", cx);
    settle(cx);
    assert!(!can_cancel(cx));
}

/// A `FakeCore` behind a wire that records the commands and can hold column answers back.
#[derive(Clone, Default)]
struct Wire {
    sent: Arc<Mutex<Vec<Command>>>,
    holding: Arc<Mutex<bool>>,
    held: Arc<Mutex<Vec<Event>>>,
}

impl Wire {
    fn name_loads(&self) -> usize {
        let sent = self.sent.lock().expect("the lock");
        sent.iter()
            .filter(|command| matches!(command, Command::LoadObjectNames { .. }))
            .count()
    }

    fn column_loads(&self) -> Vec<Vec<String>> {
        let sent = self.sent.lock().expect("the lock");
        sent.iter()
            .filter_map(|command| match command {
                Command::LoadColumns { tables, .. } => {
                    Some(tables.iter().map(|table| table.name.clone()).collect())
                }
                _ => None,
            })
            .collect()
    }
}

struct Session {
    wire: Wire,
    events: async_channel::Sender<Event>,
}

impl Session {
    fn release(&self, cx: &mut VisualTestContext) {
        *self.wire.holding.lock().expect("the lock") = false;
        for event in self.wire.held.lock().expect("the lock").drain(..) {
            self.events.try_send(event).expect("room for events");
        }
        cx.run_until_parked();
    }
}

/// A window with the first connection connected and its tab's editor focused.
fn connected(
    core: FakeCore,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Session, &mut VisualTestContext) {
    let (ui_link, outer) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
    let (inner_ui, inner_core) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
    let wire = Wire::default();
    let session = Session {
        wire: wire.clone(),
        events: outer.events.clone(),
    };
    cx.executor().spawn(core.serve(inner_core)).detach();
    let commands = wire.clone();
    cx.executor()
        .spawn(async move {
            while let Ok(command) = outer.commands.recv().await {
                commands
                    .sent
                    .lock()
                    .expect("the lock")
                    .push(command.clone());
                if inner_ui.commands.send(command).await.is_err() {
                    return;
                }
            }
        })
        .detach();
    let answers = wire;
    cx.executor()
        .spawn(async move {
            while let Ok(event) = inner_ui.events.recv().await {
                let columns = matches!(event, Event::ColumnsLoaded { .. });
                if columns && *answers.holding.lock().expect("the lock") {
                    answers.held.lock().expect("the lock").push(event);
                    continue;
                }
                if outer.events.send(event).await.is_err() {
                    return;
                }
            }
        })
        .detach();
    let (workspace, cx) = launch_over(ui_link, cx);
    workspace.update(cx, |workspace, cx| workspace.connect(ConnectionId(1), cx));
    settle(cx);
    (workspace, session, cx)
}

/// Types into an empty editor, one key at a time.
fn type_text(typed: &str, cx: &mut VisualTestContext) {
    for character in typed.chars() {
        let keystroke = match character {
            ' ' => "space".to_string(),
            '\n' => "enter".to_string(),
            '=' => "=".to_string(),
            other => other.to_string(),
        };
        press(&keystroke, cx);
    }
}

fn blank(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Open {
    write(workspace, "", cx)
}

fn labels(open: &Open, cx: &mut VisualTestContext) -> Vec<String> {
    open.panel
        .read_with(cx, |panel, _| panel.suggestion_labels())
}

fn status(open: &Open, cx: &mut VisualTestContext) -> Option<String> {
    open.panel
        .read_with(cx, |panel, _| panel.suggestion_status())
}

#[gpui::test]
fn a_table_is_accepted_and_its_columns_follow_the_alias(cx: &mut TestAppContext) {
    let (workspace, session, cx) = connected(FakeCore::new(), cx);
    let open = blank(&workspace, cx);
    type_text("select * from us", cx);
    assert_eq!(highlighted(&open, cx).as_deref(), Some("users"));
    press("enter", cx);
    assert_eq!(text(&open, cx), "select * from users");

    type_text(" u where u.", cx);
    assert_eq!(labels(&open, cx), ["id", "email", "nickname"]);
    assert_eq!(highlighted(&open, cx), None);
    type_text("em", cx);
    press("tab", cx);
    assert_eq!(text(&open, cx), "select * from users u where u.email");
    assert_eq!(session.wire.name_loads(), 1);
    assert_eq!(session.wire.column_loads(), [["users"]]);
}

#[gpui::test]
fn the_popup_is_ready_in_the_flush_of_the_edit(cx: &mut TestAppContext) {
    // @NOTE: nothing serves the channel, so any wait, task or debounce shows nothing.
    let (workspace, _session, cx) = connected(FakeCore::new(), cx);
    let open = blank(&workspace, cx);
    type_text("select * from ", cx);
    open.editor.update_in(cx, |editor, window, cx| {
        gpui::EntityInputHandler::replace_text_in_range(editor, None, "u", window, cx);
    });
    let ready = open
        .panel
        .read_with(cx, |panel, _| panel.suggestion_labels());
    assert_eq!(ready.first().map(String::as_str), Some("users"));
}

#[gpui::test]
fn the_search_path_decides_whether_a_table_is_qualified(cx: &mut TestAppContext) {
    let (workspace, _session, cx) = connected(FakeCore::new(), cx);
    let open = blank(&workspace, cx);
    type_text("select * from inv", cx);
    press("tab", cx);
    assert_eq!(text(&open, cx), "select * from sales.invoices");

    run_in_tab(&open, "set search_path to sales", cx);
    let open = blank(&workspace, cx);
    type_text("select * from inv", cx);
    press("tab", cx);
    assert_eq!(text(&open, cx), "select * from invoices");
}

fn run_in_tab(open: &Open, script: &str, cx: &mut VisualTestContext) {
    open.panel.update_in(cx, |panel, window, cx| {
        panel.set_text(script, window, cx);
        panel.focus(window, cx);
    });
    cx.run_until_parked();
    press("ctrl-shift-enter", cx);
    settle(cx);
}

#[gpui::test]
fn columns_of_the_statement_are_offered_wherever_they_are_written(cx: &mut TestAppContext) {
    let (workspace, _session, cx) = connected(FakeCore::new(), cx);
    let open = write(&workspace, "select  from users", cx);
    open.editor
        .update(cx, |editor, cx| editor.set_selected_range(7..7, cx));
    cx.run_until_parked();
    type_text("ni", cx);
    assert_eq!(labels(&open, cx), ["nickname"]);

    let open = blank(&workspace, cx);
    type_text("select * from users a join users b on id", cx);
    let shown = labels(&open, cx);
    assert_eq!(shown.iter().filter(|label| *label == "id").count(), 2);
    press("tab", cx);
    assert!(text(&open, cx).ends_with(" on a.id"));

    let open = blank(&workspace, cx);
    type_text("insert into users (id, ", cx);
    press("ctrl-space", cx);
    assert_eq!(labels(&open, cx), ["email", "nickname"]);
}

#[gpui::test]
fn where_no_name_goes_only_ctrl_space_answers(cx: &mut TestAppContext) {
    let (workspace, _session, cx) = connected(FakeCore::new(), cx);
    for script in ["select 'us", "-- us", "select 1", "select * from users "] {
        let open = blank(&workspace, cx);
        type_text(script, cx);
        assert!(!is_open(&open, cx), "{script}");
    }
    let open = blank(&workspace, cx);
    type_text("-- us", cx);
    press("ctrl-space", cx);
    assert_eq!(
        status(&open, cx).as_deref(),
        Some("No names inside a comment")
    );
    press("escape", cx);
    press("ctrl-i", cx);
    assert!(is_open(&open, cx), "the second binding asks too");

    let open = blank(&workspace, cx);
    type_text("select * from users ", cx);
    press("ctrl-space", cx);
    assert!(labels(&open, cx).contains(&"email".to_string()));

    let open = blank(&workspace, cx);
    type_text("select * from users", cx);
    press("enter", cx);
    assert_eq!(text(&open, cx), "select * from users\n");
}

#[gpui::test]
fn typing_asks_the_database_once_per_new_table(cx: &mut TestAppContext) {
    let (workspace, session, cx) = connected(FakeCore::new(), cx);
    let open = blank(&workspace, cx);
    let script = "select u.id, u.email, o.total, o.id from users u join orders o on o.id = u.id \
                  where u.email = u.nickname and o.total > u.id and u.nickname = u.email \
                  order by o.total, u.email, u.id, u.nickname, o.id, o.total, u.id, u.email";
    for character in script.chars() {
        press("escape", cx);
        open.editor.update_in(cx, |editor, window, cx| {
            gpui::EntityInputHandler::replace_text_in_range(
                editor,
                None,
                &character.to_string(),
                window,
                cx,
            );
        });
        cx.run_until_parked();
    }
    assert!(script.len() > 200);
    assert_eq!(session.wire.name_loads(), 1);
    assert_eq!(session.wire.column_loads(), [["users"], ["orders"]]);
}

#[gpui::test]
fn late_columns_appear_in_place_and_nothing_gets_highlighted(cx: &mut TestAppContext) {
    let (workspace, session, cx) = connected(FakeCore::new(), cx);
    *session.wire.holding.lock().expect("the lock") = true;
    let open = blank(&workspace, cx);
    type_text("select * from users u where u.", cx);
    assert_eq!(
        status(&open, cx).as_deref(),
        Some("Loading columns of users…")
    );
    let before = cx.debug_bounds("suggestions").expect("drawn");
    session.release(cx);
    assert_eq!(labels(&open, cx), ["id", "email", "nickname"]);
    assert_eq!(highlighted(&open, cx), None);
    assert_eq!(status(&open, cx), None);
    let after = cx.debug_bounds("suggestions").expect("drawn");
    assert_eq!(before.origin, after.origin);
}

#[gpui::test]
fn a_changed_table_is_reloaded_once_at_the_next_edit(cx: &mut TestAppContext) {
    let (workspace, session, cx) = connected(FakeCore::new(), cx);
    let open = blank(&workspace, cx);
    type_text("select * from users u where u.", cx);
    run_in_tab(&open, "alter table users add column x int", cx);
    blank(&workspace, cx);
    type_text("select * from users u where u.", cx);
    assert_eq!(session.wire.column_loads(), [["users"], ["users"]]);
    assert_eq!(session.wire.name_loads(), 2);
}

#[gpui::test]
fn failed_loads_say_why_and_ctrl_space_tries_again(cx: &mut TestAppContext) {
    let core = FakeCore::with_failing_columns(ConnectionId(1));
    let (workspace, session, cx) = connected(core, cx);
    let open = blank(&workspace, cx);
    type_text("select * from users u where u.", cx);
    let shown = status(&open, cx).expect("a reason");
    assert!(
        shown.starts_with("Columns of users could not be loaded"),
        "{shown}"
    );
    press("escape", cx);
    press("ctrl-space", cx);
    settle(cx);
    assert_eq!(session.wire.column_loads().len(), 2);

    let core = FakeCore::with_failing_object_names(ConnectionId(1));
    let (workspace, session, cx) = connected(core, cx);
    let open = blank(&workspace, cx);
    type_text("select * from us", cx);
    let shown = status(&open, cx).expect("a reason");
    assert!(shown.contains("could not be loaded"), "{shown}");
    assert_eq!(session.wire.name_loads(), 1, "not retried by typing");
    press("escape", cx);
    press("ctrl-space", cx);
    assert_eq!(session.wire.name_loads(), 2);
}

#[gpui::test]
fn disconnecting_leaves_no_popup_and_late_answers_are_ignored(cx: &mut TestAppContext) {
    let (workspace, session, cx) = connected(FakeCore::new(), cx);
    *session.wire.holding.lock().expect("the lock") = true;
    let open = blank(&workspace, cx);
    type_text("select * from users u where u.", cx);
    press("escape", cx);
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.disconnect(ConnectionId(1), window, cx);
    });
    settle(cx);
    session.release(cx);
    assert!(!is_open(&open, cx));
    open.panel
        .update_in(cx, |panel, window, cx| panel.focus(window, cx));
    type_text("id = u.", cx);
    let shown = status(&open, cx).unwrap_or_default();
    assert!(shown.starts_with("Not connected"), "{shown}");
}

#[gpui::test]
fn undo_and_paste_never_open_it(cx: &mut TestAppContext) {
    let (workspace, _session, cx) = connected(FakeCore::new(), cx);
    let open = blank(&workspace, cx);
    type_text("select * from us", cx);
    press("escape", cx);
    press("ctrl-z", cx);
    press("ctrl-y", cx);
    assert!(!is_open(&open, cx));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("e".to_string()));
    press("ctrl-v", cx);
    assert!(!is_open(&open, cx));
}

#[gpui::test]
fn an_accepted_schema_goes_on_with_its_tables(cx: &mut TestAppContext) {
    let (workspace, _session, cx) = connected(FakeCore::new(), cx);
    let open = blank(&workspace, cx);
    type_text("select * from sal", cx);
    press("tab", cx);
    assert_eq!(text(&open, cx), "select * from sales.");
    assert_eq!(labels(&open, cx), ["invoices"]);
}
