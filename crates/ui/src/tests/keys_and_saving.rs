//! The keys of 0.3, and saving a query tab (docs/PROJECT.md 32.7).

use std::path::PathBuf;

use dbased_commands::{
    Command, FileStamp, QueryTarget, QueryText, ResultId, TabId, TransactionEnd, fake::FakeCore,
};
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, VisualTestContext,
};

use super::{
    Sent, active_editor, browse_ids, commands, dialog_open, launch, launch_on, open_public,
    open_with_enter, panel, run_script, select, settle, tab_count,
};
use crate::{settings::Setting, workspace::Workspace};

pub(super) fn keys(keystrokes: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystrokes);
    settle(cx);
}

fn middle_click(selector: &'static str, cx: &mut VisualTestContext) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    let position = bounds.center();
    cx.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Middle,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Middle,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    settle(cx);
}

pub(super) fn write(workspace: &Entity<Workspace>, script: &str, cx: &mut VisualTestContext) {
    active_editor(workspace, cx).update_in(cx, |editor, window, cx| {
        editor.set_text(script, window, cx);
        editor.focus(window, cx);
    });
    cx.run_until_parked();
}

pub(super) fn text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    let editor = active_editor(workspace, cx);
    let state = editor.read_with(cx, |editor, _| editor.editor().clone());
    state.read_with(cx, |state, _| state.value().to_string())
}

pub(super) fn title(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let tab = state.tabs.active().expect("a tab");
        tab.title.clone()
    })
}

pub(super) fn active_tab(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> TabId {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.tabs.active_id().expect("a tab")
    })
}

pub(super) fn results(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<(ResultId, String)> {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let tab = state.tabs.active().expect("a tab");
        tab.results
            .iter()
            .map(|result| (*result, state.result(*result).expect("a result").title()))
            .collect()
    })
}

pub(super) fn notice(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    })
}

/// A folder no test writes to: the Core here is the fake one.
pub(super) fn folder() -> PathBuf {
    std::env::temp_dir().join("dbased-fake-queries")
}

pub(super) fn launch_saving(
    core: FakeCore,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Sent, &mut VisualTestContext) {
    let (workspace, sent, cx) = launch_on(core, cx);
    let state = workspace.read_with(cx, |workspace, _| workspace.state().clone());
    state.update(cx, |state, _| state.query_folder = Some(folder()));
    write(&workspace, "select 1", cx);
    (workspace, sent, cx)
}

pub(super) fn saves(sent: &Sent) -> Vec<(QueryTarget, String)> {
    let saves = commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::SaveQuery { target, text, .. } => Some((target, text.0.to_string())),
            _ => None,
        });
    saves.collect()
}

#[gpui::test]
fn a_middle_click_closes_a_query_tab_and_a_result_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    keys("ctrl-t", cx);
    assert_eq!(tab_count(&workspace, cx), 2);

    middle_click("dock-tab-1", cx);
    assert_eq!(tab_count(&workspace, cx), 1);

    run_script(&workspace, "select 1;\nselect 2", cx);
    assert_eq!(results(&workspace, cx).len(), 2);
    middle_click("dock-tab-1", cx);
    assert_eq!(results(&workspace, cx).len(), 1);
    assert_eq!(tab_count(&workspace, cx), 1);
}

#[gpui::test]
fn a_middle_click_on_a_tab_in_a_transaction_asks(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "begin;\nupdate users set id = 1", cx);

    middle_click("editor-tab-title", cx);

    assert!(dialog_open(cx));
    assert_eq!(tab_count(&workspace, cx), 1);
    let ended = commands(&sent).into_iter().any(|command| {
        matches!(
            command,
            Command::EndTransaction {
                end: TransactionEnd::Rollback,
                ..
            } | Command::CloseTab { .. }
        )
    });
    assert!(!ended);
}

#[gpui::test]
fn a_middle_click_on_a_table_with_staged_changes_asks(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    let users = panel(&workspace, browse, cx);
    let grid = users.read_with(cx, |panel, _| panel.table().expect("a grid").clone());
    grid.update(cx, |grid, cx| grid.set_selected_cell(0, 1, cx));
    users.update_in(cx, |panel, window, cx| panel.focus(window, cx));
    cx.run_until_parked();
    keys("f2", cx);
    cx.simulate_input("!");
    keys("enter", cx);

    middle_click("browse-tab-title", cx);

    assert!(dialog_open(cx));
    assert_eq!(browse_ids(&workspace, cx), [browse]);
}

#[gpui::test]
fn ctrl_bracket_opens_a_query_on_the_current_connection(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    write(&workspace, "    select 1", cx);
    let connection = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let state = workspace.state().read(cx);
            state.tabs.active().map(|tab| tab.connection)
        })
    };
    let first = connection(&workspace, cx);

    // @NOTE: the keys are the input's "outdent" too; ours wins and the text stays.
    keys("ctrl-[", cx);

    assert_eq!(tab_count(&workspace, cx), 2);
    assert_eq!(connection(&workspace, cx), first);
    keys("ctrl-shift-tab", cx);
    assert_eq!(text(&workspace, cx), "    select 1");
    keys("shift-tab", cx);
    assert_eq!(text(&workspace, cx), "select 1");
}

#[gpui::test]
fn ctrl_bracket_without_a_tab_takes_the_explorers_connection(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    keys("ctrl-w", cx);
    assert_eq!(tab_count(&workspace, cx), 0);
    let label = super::labels(&workspace, cx)[1].clone();
    select(&workspace, &label, cx);

    keys("ctrl-[", cx);

    assert_eq!(tab_count(&workspace, cx), 1);
    let shown = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let tab = state.tabs.active().expect("a tab");
        state.connections.name(tab.connection)
    });
    assert_eq!(shown, label);
}

#[gpui::test]
fn ctrl_backslash_keeps_the_earlier_results(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    write(&workspace, "select 1", cx);
    keys("ctrl-enter", cx);
    let first = results(&workspace, cx);
    assert_eq!(first.len(), 1);

    keys("ctrl-\\", cx);
    keys("ctrl-\\", cx);

    let kept = results(&workspace, cx);
    assert_eq!(kept.len(), 3);
    assert_eq!(kept[0], first[0]);
    let titles: Vec<&str> = kept.iter().map(|(_, title)| title.as_str()).collect();
    assert_eq!(titles, ["Result 1", "Result 2", "Result 3"]);
    let released = commands(&sent)
        .iter()
        .any(|command| matches!(command, Command::ReleaseResult { .. }));
    assert!(!released);
    let shown = workspace.read_with(cx, |workspace, cx| {
        let panel = workspace.result_panel(kept[2].0, cx).expect("a panel");
        panel.read(cx).is_shown()
    });
    assert!(shown, "the new result is in front");

    keys("ctrl-enter", cx);
    let replaced = results(&workspace, cx);
    // Only the result of the first plain run gave way.
    assert_eq!(replaced.len(), 3);
    assert_eq!(replaced[..2], kept[1..]);
    assert_eq!(replaced[2].1, "Result 4");
}

#[gpui::test]
fn ctrl_s_saves_without_asking_and_then_to_the_same_file(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_saving(FakeCore::new(), cx);

    keys("ctrl-s", cx);

    assert!(!dialog_open(cx));
    let new = QueryTarget::New {
        folder: folder(),
        name: "Query 1".to_string(),
    };
    assert_eq!(saves(&sent), [(new, "select 1".to_string())]);
    assert_eq!(title(&workspace, cx), "Query 1");

    write(&workspace, "select 2", cx);
    keys("ctrl-s", cx);
    let file = QueryTarget::File {
        file: folder().join("Query 1.sql"),
        expected: Some(FileStamp::of(b"select 1")),
    };
    assert_eq!(saves(&sent)[1], (file, "select 2".to_string()));
}

#[gpui::test]
fn ctrl_s_saves_from_the_results_too(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_saving(FakeCore::new(), cx);
    keys("ctrl-enter", cx);
    keys("ctrl-2", cx);

    keys("ctrl-s", cx);

    assert_eq!(saves(&sent).len(), 1);
    assert_eq!(tab_count(&workspace, cx), 1);
}

#[gpui::test]
fn a_save_asked_for_during_a_write_is_made_after_it(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_saving(FakeCore::new(), cx);
    let tab = active_tab(&workspace, cx);
    let target = QueryTarget::New {
        folder: folder(),
        name: "Query 1".to_string(),
    };
    let state = workspace.read_with(cx, |workspace, _| workspace.state().clone());

    let (first, second) = state.update(cx, |state, _| {
        let text = QueryText("select 1".into());
        let first = state.save_query(tab, target.clone(), text.clone());
        (first, state.save_query(tab, target.clone(), text))
    });
    assert!(second.is_none(), "one write at a time");
    let Some(Command::SaveQuery { request, .. }) = first else {
        panic!("a save");
    };
    state.update(cx, |state, cx| {
        let file = folder().join("Query 1.sql");
        state.apply(dbased_commands::Event::QuerySaved {
            request,
            file,
            stamp: None,
        });
        cx.notify();
    });
    settle(cx);

    let file = QueryTarget::File {
        file: folder().join("Query 1.sql"),
        expected: None,
    };
    assert_eq!(saves(&sent), [(file, "select 1".to_string())]);
}

#[gpui::test]
fn asking_for_a_name_waits_for_the_dialog(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_saving(FakeCore::new(), cx);
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.change_setting(Setting::AskQueryName(true), window, cx);
    });
    write(&workspace, "select 1", cx);

    keys("ctrl-s", cx);
    assert!(saves(&sent).is_empty());
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|directory| Some(directory.join("monthly")));
    settle(cx);

    let file = QueryTarget::File {
        file: folder().join("monthly.sql"),
        expected: None,
    };
    assert_eq!(saves(&sent), [(file, "select 1".to_string())]);
    assert_eq!(title(&workspace, cx), "monthly");
}

#[gpui::test]
fn a_write_that_fails_is_told_and_keeps_the_text(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_saving(FakeCore::with_failing_query_files(), cx);

    keys("ctrl-s", cx);

    let message = notice(&workspace, cx).expect("a notice");
    assert!(message.contains("could not be written"), "{message}");
    assert_eq!(text(&workspace, cx), "select 1");
    // The tab still has no file, so the next save asks for a new one again.
    keys("ctrl-s", cx);
    assert!(matches!(saves(&sent)[1].0, QueryTarget::New { .. }));
}

fn rename_to(name: &str, workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let focused = active_editor(workspace, cx);
    focused.update_in(cx, |editor, window, cx| editor.focus(window, cx));
    cx.run_until_parked();
    cx.dispatch_action(crate::actions::RenameQuery);
    settle(cx);
    assert!(dialog_open(cx));
    cx.simulate_input(name);
    keys("enter", cx);
}

#[gpui::test]
fn rename_names_the_tab_and_its_file_and_refuses_an_existing_one(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_saving(FakeCore::new(), cx);
    let renames = |sent: &Sent| {
        let renames = commands(sent)
            .into_iter()
            .filter(|command| matches!(command, Command::RenameQueryFile { .. }));
        renames.count()
    };

    rename_to("first", &workspace, cx);
    assert_eq!(title(&workspace, cx), "first");
    assert_eq!(renames(&sent), 0, "there is no file yet");
    keys("ctrl-s", cx);
    let new = QueryTarget::New {
        folder: folder(),
        name: "first".to_string(),
    };
    assert_eq!(saves(&sent)[0].0, new);

    keys("ctrl-t", cx);
    write(&workspace, "select 2", cx);
    keys("ctrl-s", cx);
    let second = title(&workspace, cx);

    rename_to("first", &workspace, cx);
    assert!(dialog_open(cx), "the refusal is told in the dialog");
    assert!(cx.debug_bounds("rename-query-error").is_some());
    assert_eq!(notice(&workspace, cx), None);
    assert_eq!(title(&workspace, cx), second);

    // The name is still selected for another try.
    keys("ctrl-a", cx);
    cx.simulate_input("other");
    keys("enter", cx);
    assert!(!dialog_open(cx));
    assert_eq!(title(&workspace, cx), "other");
    keys("ctrl-s", cx);
    let file = QueryTarget::File {
        file: folder().join("other.sql"),
        expected: Some(FileStamp::of(b"select 2")),
    };
    assert_eq!(saves(&sent).last().map(|save| &save.0), Some(&file));
}
