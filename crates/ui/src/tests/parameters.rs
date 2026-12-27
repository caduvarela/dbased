//! Running with `:name` parameters (docs/PROJECT.md 29.3, 29.8), with the real keymap.

use dbased_commands::{Command, Parameters, SavedParameter, SavedValue, fake::FakeCore};
use gpui::{Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};

use super::{Sent, active_editor, click, commands, dialog_open, launch_on, run_script, settle};
use crate::{state::ShownValue, workspace::Workspace};

const READ: &str = "select 40 from orders where customer_id = :customer_id";
const DELETE: &str = "delete from orders where id = :id";

/// What each `Execute` sent with values held, leaving out the probes, which hold none.
fn runs(sent: &Sent) -> Vec<Option<Vec<SavedParameter>>> {
    let executes = commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Execute { parameters, .. } => Some(parameters),
            _ => None,
        });
    executes
        .filter_map(|parameters| match parameters {
            Parameters::AsWritten => Some(None),
            Parameters::Values(values) if values.is_empty() => None,
            Parameters::Values(values) => {
                Some(Some(values.iter().map(|value| value.saved()).collect()))
            }
        })
        .collect()
}

/// `name=value` of each parameter of the last run.
fn last_values(sent: &Sent) -> Vec<String> {
    let last = runs(sent).pop().flatten().unwrap_or_default();
    last.iter()
        .map(|parameter| {
            let value = match &parameter.value {
                None => "secret".to_string(),
                Some(SavedValue::Null) => "NULL".to_string(),
                Some(SavedValue::One(value)) => value.text.clone(),
                Some(SavedValue::Many(values)) => {
                    let texts: Vec<_> = values.iter().map(|value| value.text.as_str()).collect();
                    format!("[{}]", texts.join("|"))
                }
            };
            format!("{}={value}", parameter.name)
        })
        .collect()
}

fn press(keystrokes: &'static str, cx: &mut VisualTestContext) {
    for typed in keystrokes.split(' ') {
        let keystroke = Keystroke::parse(typed).unwrap_or_else(|error| panic!("{error}"));
        cx.simulate_keystrokes(typed);
        cx.simulate_event(KeyUpEvent { keystroke });
        settle(cx);
    }
}

fn type_text(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_input(text);
    settle(cx);
}

fn focused_row(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<usize> {
    let dialog = workspace
        .read_with(cx, |workspace, _| workspace.parameters_dialog())
        .expect("the values dialog");
    dialog.update_in(cx, |dialog, window, cx| dialog.focused_row(window, cx))
}

fn field(workspace: &Entity<Workspace>, index: usize, cx: &mut VisualTestContext) -> String {
    let dialog = workspace
        .read_with(cx, |workspace, _| workspace.parameters_dialog())
        .expect("the values dialog");
    dialog.read_with(cx, |dialog, cx| dialog.field_text(index, cx))
}

fn strip(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(String, ShownValue)> {
    workspace.read_with(cx, |workspace, cx| {
        let tab = workspace.state().read(cx).tabs.active().expect("a tab");
        let entries = tab.parameters.strip.entries.iter();
        entries
            .map(|entry| (entry.name.clone(), entry.shown.clone()))
            .collect()
    })
}

fn result_count(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    workspace.read_with(cx, |workspace, cx| {
        let tab = workspace.state().read(cx).tabs.active();
        tab.map_or(0, |tab| tab.results.len())
    })
}

#[gpui::test]
fn run_type_enter_and_the_next_run_does_not_ask(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);

    run_script(&workspace, READ, cx);
    assert!(dialog_open(cx));
    assert_eq!(focused_row(&workspace, cx), Some(0));
    assert!(runs(&sent).is_empty(), "only the probe was sent");
    type_text("42", cx);
    press("enter", cx);

    assert!(!dialog_open(cx));
    assert_eq!(last_values(&sent), [":customer_id=42"]);
    assert_eq!(
        strip(&workspace, cx),
        [(
            "customer_id".to_string(),
            ShownValue::Text("42".to_string())
        )]
    );

    press("ctrl-shift-enter", cx);

    assert!(!dialog_open(cx));
    assert_eq!(runs(&sent).len(), 2);
    assert_eq!(last_values(&sent), [":customer_id=42"]);
}

#[gpui::test]
fn enter_goes_to_the_next_empty_field_and_an_empty_one_is_not_a_value(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "select :a, :b", cx);

    press("enter", cx);
    assert_eq!(focused_row(&workspace, cx), Some(1));
    type_text("2", cx);
    press("enter", cx);
    assert_eq!(focused_row(&workspace, cx), Some(0), "the empty one");
    press("enter", cx);

    assert!(dialog_open(cx));
    assert!(runs(&sent).is_empty());
    click("parameters-null", cx);
    press("enter", cx);
    assert!(!dialog_open(cx));
    assert_eq!(last_values(&sent), [":a=NULL", ":b=2"]);
}

#[gpui::test]
fn a_write_asks_each_time_with_its_values_filled_in(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, DELETE, cx);
    type_text("7", cx);
    press("enter", cx);

    press("ctrl-shift-enter", cx);

    assert!(dialog_open(cx));
    assert_eq!(field(&workspace, 0, cx), "7");
    assert_eq!(runs(&sent).len(), 1);
    press("enter", cx);
    assert_eq!(runs(&sent).len(), 2);
}

#[gpui::test]
fn run_with_other_values_asks_and_escape_changes_nothing(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, READ, cx);
    type_text("1", cx);
    press("enter", cx);
    let results = result_count(&workspace, cx);

    press("ctrl-alt-enter", cx);
    assert!(dialog_open(cx));
    // The field is selected, so typing replaces it.
    type_text("2", cx);
    assert_eq!(field(&workspace, 0, cx), "2");
    press("escape", cx);

    assert!(!dialog_open(cx));
    assert_eq!(runs(&sent).len(), 1);
    assert_eq!(result_count(&workspace, cx), results);
    press("ctrl-shift-enter", cx);
    assert_eq!(last_values(&sent), [":customer_id=1"]);
}

#[gpui::test]
fn run_as_written_and_a_tab_that_does_not_ask_send_the_text_untouched(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, READ, cx);

    click("parameters-written", cx);

    assert!(!dialog_open(cx));
    assert_eq!(runs(&sent), [None]);
    workspace.update(cx, |workspace, cx| {
        let state = workspace.state().clone();
        state.update(cx, |state, cx| {
            let tab = state.tabs.active_id().expect("a tab");
            state.toggle_asking_parameters(tab);
            cx.notify();
        });
    });
    press("ctrl-shift-enter", cx);
    assert!(!dialog_open(cx));
    assert_eq!(runs(&sent), [None, None]);
}

#[gpui::test]
fn where_writes_are_confirmed_enter_never_runs(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::with_production(), cx);
    run_script(&workspace, DELETE, cx);

    assert!(cx.debug_bounds("connection-heading").is_some());
    assert!(cx.debug_bounds("statement-text").is_some());
    type_text("7", cx);
    press("enter ctrl-enter ctrl-shift-enter", cx);
    assert!(dialog_open(cx));
    assert!(runs(&sent).is_empty());

    click("parameters-run", cx);
    assert!(!dialog_open(cx));
    assert_eq!(last_values(&sent), [":id=7"]);

    // With every value known the focus is on Cancel, and Enter closes.
    press("ctrl-shift-enter", cx);
    assert!(dialog_open(cx));
    assert_eq!(focused_row(&workspace, cx), None);
    press("enter", cx);
    assert!(!dialog_open(cx));
    assert_eq!(runs(&sent).len(), 1);
}

#[gpui::test]
fn a_database_that_takes_no_values_says_so_without_asking(cx: &mut TestAppContext) {
    let core = FakeCore::new().refusing_postgres_values();
    let (workspace, sent, cx) = launch_on(core, cx);
    run_script(&workspace, "select 3", cx);
    let results = result_count(&workspace, cx);

    run_script(&workspace, READ, cx);

    assert!(!dialog_open(cx));
    assert!(cx.debug_bounds("notice").is_some());
    assert_eq!(result_count(&workspace, cx), results);
    assert_eq!(runs(&sent), [None]);
}

#[gpui::test]
fn a_list_takes_several_values_and_a_secret_stays_out_of_sight(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    run_script(
        &workspace,
        "select * from a where s in (:status) and t = :api_token",
        cx,
    );

    type_text("late", cx);
    press("shift-enter", cx);
    type_text("paid", cx);
    press("enter", cx);
    type_text("hunter2", cx);
    press("enter", cx);

    assert!(!dialog_open(cx));
    assert_eq!(
        last_values(&sent),
        [":status=[late|paid]", ":api_token=secret"]
    );
    assert_eq!(
        strip(&workspace, cx),
        [
            ("status".to_string(), ShownValue::Several(2)),
            ("api_token".to_string(), ShownValue::Hidden)
        ]
    );
    let saved = workspace.update_in(cx, |workspace, window, cx| {
        workspace.session_layout(window, cx)
    });
    assert!(!format!("{saved:?}").contains("hunter2"));

    // The secret is still in memory, so the read runs again at once.
    press("ctrl-shift-enter", cx);
    assert!(!dialog_open(cx));
    assert_eq!(runs(&sent).len(), 2);
}

#[gpui::test]
fn the_strip_stays_while_typing_and_a_click_asks_again(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, READ, cx);
    type_text("42", cx);
    press("enter", cx);
    let shown = cx.debug_bounds("parameter-strip").expect("the strip");

    active_editor(&workspace, cx).update_in(cx, |editor, window, cx| {
        editor.insert(" and x = :other", window, cx);
    });
    settle(cx);
    assert_eq!(cx.debug_bounds("parameter-strip"), Some(shown));
    assert_eq!(strip(&workspace, cx).len(), 1);

    click("strip-value", cx);
    assert!(dialog_open(cx));
    assert_eq!(focused_row(&workspace, cx), Some(0));
    assert_eq!(runs(&sent).len(), 1);
}

#[gpui::test]
fn the_values_of_a_run_go_with_its_results(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, READ, cx);
    type_text("1", cx);
    press("enter", cx);
    press("ctrl-alt-enter", cx);
    type_text("2", cx);

    let held = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let tab = state.tabs.active().expect("a tab");
        let result = tab.results.first().copied().expect("a result");
        let origin = state.export_origin(result).expect("an origin");
        let values = origin.values.list().unwrap_or_default();
        values.iter().map(|value| value.saved()).collect::<Vec<_>>()
    });

    assert!(
        matches!(&held[..], [SavedParameter { value: Some(SavedValue::One(value)), .. }] if value.text == "1"),
        "{held:?}"
    );
}

#[gpui::test]
fn the_word_of_a_row_is_its_menu_by_keyboard(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "select :a", cx);
    type_text("5", cx);

    press("tab space", cx);
    press("down down down enter", cx);

    assert!(dialog_open(cx), "choosing in the menu runs nothing");
    assert_eq!(focused_row(&workspace, cx), Some(0));
    press("enter", cx);
    let runs = runs(&sent);
    let value = runs
        .last()
        .cloned()
        .flatten()
        .and_then(|values| values[0].value.clone());
    assert!(
        matches!(&value, Some(SavedValue::One(value)) if value.kind == dbased_commands::ParameterKind::Number),
        "{value:?}"
    );
}
