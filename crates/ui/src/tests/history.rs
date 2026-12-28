//! The Query History dialog (docs/PROJECT.md 20.7), driven through the real keymap on
//! `FakeCore`.

use dbased_commands::{
    COMMAND_CAPACITY, Command, ConnectionId, EVENT_CAPACITY, HistoryNotice, HistoryProblem,
    StorageProblem, bridge, fake::FakeCore,
};
use gpui::{
    Entity, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, TestAppContext,
    VisualTestContext,
};

use super::{
    Sent, active_editor, click, commands, confirm_alert, dialog_open, launch_on, open_dialog,
    open_with_enter, run_script, set_text, settle, tab_count,
};
use crate::{
    connection_dialog::Field,
    export_dialog,
    history_dialog::{HistoryDialog, texts},
    i18n::{ENGLISH, PORTUGUESE},
    settings::{Language, Setting},
    state::{HistoryContent, ResultOrigin},
    workspace::Workspace,
};

fn press(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

/// A key pressed and released, which is what clicks a focused button.
fn activate(key: &'static str, cx: &mut VisualTestContext) {
    let keystroke = Keystroke::parse(key).expect("a keystroke");
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    settle(cx);
}

fn type_text(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_input(text);
    settle(cx);
}

fn open(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<HistoryDialog> {
    press("ctrl-shift-h", cx);
    assert!(dialog_open(cx), "the history opens");
    workspace
        .read_with(cx, |workspace, _| workspace.history_dialog())
        .expect("a history dialog")
}

/// The SQL of the rows on the list, newest first.
fn listed(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        let history = &workspace.state().read(cx).history;
        let rows = history.rows().iter();
        rows.map(|row| row.entry.sql.to_string()).collect()
    })
}

/// What is said below the list about the highlighted entry.
fn detail(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        let history = &workspace.state().read(cx).history;
        let entry = &history.selected_row().expect("a row").entry;
        texts::failure(entry).unwrap_or_else(|| texts::facts(entry))
    })
}

fn content(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        let history = &workspace.state().read(cx).history;
        match history.content() {
            HistoryContent::Failed(error) => crate::i18n::error_message(error),
            other => format!("{other:?}"),
        }
    })
}

fn editor_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    let editor = active_editor(workspace, cx);
    editor.read_with(cx, |editor, cx| editor.tab_text(cx).to_shared().to_string())
}

fn cursor(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    let editor = active_editor(workspace, cx);
    editor.read_with(cx, |editor, cx| editor.editor_view(cx).cursor)
}

fn tab_connection(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let tab = state.tabs.active().expect("a tab");
        state.tab_connection_name(tab)
    })
}

fn clipboard(cx: &mut VisualTestContext) -> String {
    let item = cx.update(|_, cx| cx.read_from_clipboard());
    item.and_then(|item| item.text()).unwrap_or_default()
}

fn searches(sent: &Sent) -> usize {
    let sent = commands(sent);
    let searches = sent
        .iter()
        .filter(|command| matches!(command, Command::SearchHistory { .. }));
    searches.count()
}

fn ran_or_connected(sent: &[Command]) -> bool {
    sent.iter()
        .any(|command| matches!(command, Command::Execute { .. } | Command::Connect { .. }))
}

#[gpui::test]
fn a_run_is_first_and_opens_in_a_new_tab_without_running(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let script = "select 1\nfrom   orders";
    run_script(&workspace, script, cx);
    let tabs = tab_count(&workspace, cx);
    let before = commands(&sent).len();

    open(&workspace, cx);
    assert_eq!(listed(&workspace, cx), [script]);
    press("enter", cx);

    assert!(!dialog_open(cx));
    assert_eq!(tab_count(&workspace, cx), tabs + 1);
    assert_eq!(editor_text(&workspace, cx), script);
    assert_eq!(tab_connection(&workspace, cx), "Local Postgres");
    let editor = active_editor(&workspace, cx);
    let focused = editor.update_in(cx, |editor, window, cx| editor.is_focused(window, cx));
    assert!(focused);
    assert!(!ran_or_connected(&commands(&sent)[before..]));
}

#[gpui::test]
fn opening_an_entry_of_another_connection_does_not_connect(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::with_history(), cx);

    open(&workspace, cx);
    type_text("region", cx);
    press("enter", cx);

    assert_eq!(tab_connection(&workspace, cx), "Local MySQL");
    assert!(!ran_or_connected(&commands(&sent)));
}

#[gpui::test]
fn the_cursor_is_at_the_first_match(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    let script = format!("{}select needle", "select 1;\n".repeat(80));
    run_script(&workspace, &script, cx);

    open(&workspace, cx);
    type_text("needle", cx);
    press("enter", cx);

    assert_eq!(cursor(&workspace, cx), script.find("needle").unwrap_or(0));
}

#[gpui::test]
fn the_shortcut_works_from_the_editor_the_grid_and_the_explorer(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "select 1", cx);
    for keys in ["ctrl-1", "ctrl-2", "ctrl-shift-e"] {
        press(keys, cx);
        open(&workspace, cx);
        press("escape", cx);
        assert!(!dialog_open(cx), "{keys}");
    }
    super::open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    open(&workspace, cx);
}

#[gpui::test]
fn it_does_not_open_over_another_dialog(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    press("ctrl-,", cx);

    press("ctrl-shift-h", cx);

    assert!(
        workspace
            .read_with(cx, |workspace, _| workspace.history_dialog())
            .is_none()
    );
}

#[gpui::test]
fn the_palette_finds_it(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::with_history(), cx);
    press("ctrl-shift-p", cx);

    type_text("query history", cx);
    press("enter", cx);

    assert!(dialog_open(cx));
    assert_eq!(listed(&workspace, cx).len(), 8);
}

#[gpui::test]
fn the_same_text_is_one_entry_and_another_space_makes_two(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "select 1", cx);
    run_script(&workspace, "select 1", cx);
    open(&workspace, cx);
    assert_eq!(listed(&workspace, cx).len(), 1);
    assert!(detail(&workspace, cx).contains("run 2 times"));
    press("escape", cx);

    run_script(&workspace, "select  1", cx);
    open(&workspace, cx);

    assert_eq!(listed(&workspace, cx).len(), 2);
}

#[gpui::test]
fn a_script_that_fails_is_one_entry_with_its_message(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "select 1;\nfail here;\nselect 3", cx);

    open(&workspace, cx);

    assert_eq!(listed(&workspace, cx).len(), 1);
    let said = detail(&workspace, cx);
    assert!(said.starts_with("stopped at statement 2 of 3: "), "{said}");
    assert!(cx.debug_bounds("history-mark-0").is_some());
}

#[gpui::test]
fn browsing_editing_and_exporting_add_nothing(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    workspace.update(cx, |workspace, cx| workspace.connect(ConnectionId(1), cx));
    settle(cx);
    super::open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let browse = super::browse_ids(&workspace, cx)[0];
    let grid = super::panel(&workspace, browse, cx);
    let table = grid.read_with(cx, |grid, _| grid.table().expect("a grid").clone());
    table.update(cx, |table, cx| table.set_selected_cell(0, 1, cx));
    grid.update_in(cx, |grid, window, cx| grid.focus(window, cx));
    press("f2", cx);
    type_text("!", cx);
    press("enter", cx);
    press("ctrl-s", cx);
    export_to_nowhere(&workspace, cx);

    open(&workspace, cx);

    let sent = commands(&sent);
    assert!(
        sent.iter()
            .any(|command| matches!(command, Command::ApplyChanges { .. }))
    );
    assert!(
        sent.iter()
            .any(|command| matches!(command, Command::Export { .. }))
    );
    assert_eq!(content(&workspace, cx), "Empty");
}

/// Sends an export of a statement that was not run by the user.
fn export_to_nowhere(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let (state, sink) = workspace.read_with(cx, |workspace, _| workspace.export_context());
    let origin = ResultOrigin {
        connection: ConnectionId(1),
        tab: None,
        sql: "select 3".to_string(),
        values: crate::state::RunValues::AS_WRITTEN,
    };
    let dialog = cx.update(|window, cx| export_dialog::open(state, sink, origin, None, window, cx));
    settle(cx);
    let input = dialog.read_with(cx, |dialog, _| dialog.path_input().clone());
    input.update_in(cx, |input, window, cx| {
        input.set_value("//nonexistent-dbased-test/share/a.csv", window, cx);
    });
    press("enter", cx);
}

#[gpui::test]
fn words_match_in_any_order_and_a_percent_is_only_itself(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    for script in ["select late from orders", "select '100%'", "select 1000"] {
        run_script(&workspace, script, cx);
    }
    open(&workspace, cx);

    type_text("orders late", cx);
    assert_eq!(listed(&workspace, cx), ["select late from orders"]);
    press("ctrl-a", cx);
    type_text("100%", cx);
    assert_eq!(listed(&workspace, cx), ["select '100%'"]);
    press("ctrl-a", cx);
    type_text("nowhere", cx);
    assert_eq!(content(&workspace, cx), "NoMatch");
}

#[gpui::test]
fn typing_quickly_sends_one_search(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::with_history(), cx);
    open(&workspace, cx);
    let before = searches(&sent);

    type_text("order", cx);

    assert!(searches(&sent) - before <= 2);
    assert!(
        listed(&workspace, cx)
            .iter()
            .all(|sql| sql.contains("order"))
    );
}

#[gpui::test]
fn enter_right_after_typing_opens_what_was_typed(cx: &mut TestAppContext) {
    let (workspace, _sent, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "select 1 from orders", cx);
    run_script(&workspace, "select 2 from customers", cx);

    open(&workspace, cx);
    cx.simulate_input("orders");
    press("enter", cx);
    assert!(!dialog_open(cx));
    assert_eq!(editor_text(&workspace, cx), "select 1 from orders");
}

#[gpui::test]
fn escape_clears_the_text_and_then_closes(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::with_history(), cx);
    let dialog = open(&workspace, cx);
    type_text("region", cx);

    press("escape", cx);

    assert!(dialog_open(cx));
    assert_eq!(
        dialog.read_with(cx, |dialog, cx| dialog.search_text(cx)),
        ""
    );
    assert_eq!(listed(&workspace, cx).len(), 8);
    press("escape", cx);
    assert!(!dialog_open(cx));
}

#[gpui::test]
fn scrolling_to_the_end_shows_each_entry_once(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::with_generated_history(250), cx);
    open(&workspace, cx);
    assert_eq!(listed(&workspace, cx).len(), 100);

    // @NOTE: up from the first entry goes nowhere, so the end is reached one page at a time.
    for _ in 0..250 {
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
    }
    settle(cx);

    let listed = listed(&workspace, cx);
    let distinct: std::collections::HashSet<&String> = listed.iter().collect();
    assert_eq!((listed.len(), distinct.len()), (250, 250));
}

#[gpui::test]
fn only_the_rows_in_view_are_built(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::with_generated_history(10_000), cx);
    let dialog = open(&workspace, cx);
    for _ in 0..30 {
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
    }

    let built = dialog.read_with(cx, |dialog, cx| dialog.built_rows(cx));

    assert_eq!(listed(&workspace, cx).len(), 100);
    assert!(built < 60, "{built} rows built");
}

#[gpui::test]
fn a_deleted_connection_can_be_filtered_and_opens_unknown(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::with_history(), cx);
    open(&workspace, cx);

    press("tab", cx);
    activate("enter", cx);
    // All, Local Postgres, Local MySQL, Old staging, Local SQLite.
    press("down", cx);
    press("down", cx);
    press("down", cx);
    press("down", cx);
    press("enter", cx);

    assert!(dialog_open(cx));
    assert_eq!(
        listed(&workspace, cx),
        ["delete from sessions where expires_at < now()"]
    );
    press("enter", cx);
    assert!(!dialog_open(cx));
    assert_eq!(tab_connection(&workspace, cx), "Unknown connection");
}

#[gpui::test]
fn an_old_entry_follows_a_rename(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "select 1", cx);
    let dialog = open_dialog(&workspace, Some(ConnectionId(1)), cx);
    set_text(&dialog, Field::Name, "Reports", cx);
    dialog.update_in(cx, |dialog, window, cx| dialog.submit(window, cx));
    drop(dialog);
    settle(cx);

    assert!(!dialog_open(cx), "the connection dialog closed");
    open(&workspace, cx);
    press("enter", cx);

    assert_eq!(tab_connection(&workspace, cx), "Reports");
}

#[gpui::test]
fn ctrl_shift_c_copies_the_sql_and_ctrl_c_the_search_text(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::with_history(), cx);
    open(&workspace, cx);
    type_text("monthly", cx);

    press("ctrl-shift-c", cx);

    assert!(dialog_open(cx));
    let copied = clipboard(cx);
    assert!(
        copied.starts_with("-- monthly report\nselect count(*)"),
        "{copied}"
    );
    assert!(copied.ends_with("from refunds;"), "{copied}");
    press("ctrl-a", cx);
    press("ctrl-c", cx);
    assert_eq!(clipboard(cx), "monthly");
}

#[gpui::test]
fn shift_delete_removes_the_entry_for_good(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::with_history(), cx);
    open(&workspace, cx);
    let before = listed(&workspace, cx);
    press("down", cx);

    press("shift-delete", cx);

    let after = listed(&workspace, cx);
    assert_eq!(after.len(), 7);
    assert!(!after.contains(&before[1]));
    assert!(
        detail(&workspace, cx).contains("cancelled"),
        "the next is highlighted"
    );
    press("escape", cx);
    open(&workspace, cx);
    assert_eq!(listed(&workspace, cx), after);
}

#[gpui::test]
fn the_buttons_act_on_the_highlighted_entry(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::with_history(), cx);
    open(&workspace, cx);
    click("history-copy", cx);
    assert_eq!(clipboard(cx), "select * from orders\nwhere status = 'late'");
    click("history-delete", cx);
    assert_eq!(listed(&workspace, cx).len(), 7);
    press("down", cx);

    click("history-open", cx);

    assert!(!dialog_open(cx));
    assert!(editor_text(&workspace, cx).starts_with("select * from events"));
}

#[gpui::test]
fn a_click_opens_and_a_right_click_offers_the_actions(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::with_history(), cx);
    open(&workspace, cx);
    let second = cx.debug_bounds("history-row-1").expect("a second row");
    cx.simulate_mouse_down(second.center(), MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(second.center(), MouseButton::Right, Modifiers::none());
    settle(cx);
    press("down", cx);
    press("down", cx);
    press("enter", cx);
    assert!(clipboard(cx).starts_with("update customers"), "Copy");

    click("history-row-2", cx);

    assert!(!dialog_open(cx));
    assert!(editor_text(&workspace, cx).starts_with("select * from events"));
}

#[gpui::test]
fn clearing_asks_first(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::with_history(), cx);
    open(&workspace, cx);

    click("history-clear", cx);
    assert!(
        !commands(&sent)
            .iter()
            .any(|command| matches!(command, Command::ClearHistory { .. }))
    );
    press("escape", cx);
    assert_eq!(listed(&workspace, cx).len(), 8);

    click("history-clear", cx);
    confirm_alert(cx);

    assert!(dialog_open(cx), "the history stays open");
    assert_eq!(content(&workspace, cx), "Empty");
}

#[gpui::test]
fn a_failure_says_why_and_retry_searches_again(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::with_failing_history(), cx);
    open(&workspace, cx);
    assert_eq!(content(&workspace, cx), "the disk is full");
    let before = searches(&sent);

    click("history-retry", cx);

    assert_eq!(searches(&sent), before + 1);
    assert_eq!(content(&workspace, cx), "the disk is full");
}

#[gpui::test]
fn the_date_and_the_states_follow_the_language(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::with_history(), cx);
    for (language, date) in [
        (Language::Portuguese, "25/12/2026"),
        (Language::English, "2026-12-25"),
    ] {
        workspace.update_in(cx, |workspace, window, cx| {
            workspace.change_setting(Setting::Language(language), window, cx);
        });
        settle(cx);
        open(&workspace, cx);
        let times = workspace.read_with(cx, |workspace, cx| {
            let history = &workspace.state().read(cx).history;
            let rows = history.rows().iter();
            rows.map(|row| texts::time(row.entry.ran_at, history.now()))
                .collect::<Vec<_>>()
        });
        assert!(times.iter().any(|time| time.starts_with(date)), "{times:?}");
        assert_eq!(times[0].len(), 5, "today shows only the time: {times:?}");
        press("escape", cx);
    }
}

#[test]
fn every_problem_has_a_text_in_both_languages() {
    let problems = [
        HistoryProblem::Busy,
        HistoryProblem::NewerVersion,
        HistoryProblem::Damaged,
        HistoryProblem::Storage(StorageProblem::DiskFull),
        HistoryProblem::Storage(StorageProblem::PermissionDenied),
        HistoryProblem::Storage(StorageProblem::ReadOnly),
        HistoryProblem::Storage(StorageProblem::NoDirectory),
        HistoryProblem::Storage(StorageProblem::Other { code: Some(5) }),
        HistoryProblem::Storage(StorageProblem::Other { code: None }),
    ];
    for problem in problems {
        crate::i18n::set_locale(ENGLISH);
        let english = crate::i18n::history_problem(problem);
        crate::i18n::set_locale(PORTUGUESE);
        let portuguese = crate::i18n::history_problem(problem);
        assert_ne!(english, portuguese, "{problem:?}");
        assert!(!english.contains("history."), "{english}");
    }
    crate::i18n::set_locale(ENGLISH);
}

#[gpui::test]
fn the_notices_are_shown_in_the_dialog(cx: &mut TestAppContext) {
    let notices = [
        HistoryNotice::NotSaved(HistoryProblem::Storage(StorageProblem::DiskFull)),
        HistoryNotice::Replaced {
            broken: "history.broken-1.db".into(),
        },
    ];
    for notice in notices {
        let core = FakeCore::with_history().with_history_notice(notice.clone());
        let (ui_link, core_link) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
        cx.executor().spawn(core.serve(core_link)).detach();
        let (workspace, window) = super::launch_over(ui_link, cx);

        open(&workspace, window);

        assert!(
            window.debug_bounds("history-notice").is_some(),
            "{notice:?}"
        );
    }
}

#[gpui::test]
fn opening_an_entry_fills_the_tabs_values_and_a_secret_is_asked_for(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::with_parameter_history(), cx);
    open(&workspace, cx);
    assert!(cx.debug_bounds("history-values").is_some());

    press("enter", cx);
    press("ctrl-shift-enter", cx);

    assert!(
        dialog_open(cx),
        "nothing ran by itself, and the secret is missing"
    );
    let dialog = workspace
        .read_with(cx, |workspace, _| workspace.parameters_dialog())
        .expect("the values dialog");
    let fields = dialog.read_with(cx, |dialog, cx| {
        (0..4)
            .map(|index| dialog.field_text(index, cx))
            .collect::<Vec<_>>()
    });
    assert_eq!(fields, ["42", "late\npaid", "", ""]);
    let focused = dialog.update_in(cx, |dialog, window, cx| dialog.focused_row(window, cx));
    assert_eq!(focused, Some(3));
}
