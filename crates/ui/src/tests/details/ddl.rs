//! The DDL view and the routine tabs (docs/PROJECT.md 19.10 D7).

use dbased_commands::{Command, DetailSection, fake::FakeCore};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{active, clipboard, has, keys, sections, users};
use crate::{
    tests::{Sent, commands, launch_on, open_public, select, settle},
    workspace::Workspace,
};

fn structure<'a>(
    cx: &'a mut TestAppContext,
    schema: &str,
    table: &str,
) -> (Entity<Workspace>, Sent, &'a mut VisualTestContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    if schema != "public" {
        select(&workspace, schema, cx);
        keys("right", cx);
    }
    select(&workspace, table, cx);
    keys("alt-enter", cx);
    (workspace, sent, cx)
}

fn ddl_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        let details = workspace
            .active_browse(cx)
            .map(|panel| panel.read(cx).details().clone())
            .or_else(|| {
                let routine = workspace.active_routine(cx)?;
                Some(routine.read(cx).details().clone())
            });
        details
            .and_then(|details| details.read(cx).shown_ddl(cx))
            .expect("a statement")
    })
}

fn editor_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        let editor = workspace.active_editor(cx).expect("an editor tab");
        editor.read(cx).editor().read(cx).value().to_string()
    })
}

fn executions(sent: &Sent) -> usize {
    commands(sent)
        .iter()
        .filter(|command| matches!(command, Command::Execute { .. }))
        .count()
}

#[gpui::test]
fn an_incomplete_ddl_says_so_and_keeps_saying_it_when_copied(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = structure(cx, "sales", "invoices");
    let before = cx.debug_bounds("view-ddl").expect("the word").size.width;
    keys("alt-6", cx);

    assert!(has("ddl-incomplete", cx));
    assert!(has("ddl-text", cx));
    // The word grows into "DDL (incomplete)".
    let after = cx.debug_bounds("view-ddl").expect("the word").size.width;
    assert!(after > before, "{before:?} {after:?}");

    crate::tests::click("ddl-copy", cx);
    assert!(clipboard(cx).expect("the DDL").contains("-- INCOMPLETE"));

    crate::tests::click("ddl-open", cx);
    let text = editor_text(&workspace, cx);
    assert!(text.contains("-- INCOMPLETE"), "{text}");
    assert_eq!(executions(&sent), 0);
}

#[gpui::test]
fn a_complete_ddl_shows_neither_band_nor_mark(cx: &mut TestAppContext) {
    let (workspace, _, cx) = users(cx);
    keys("alt-6", cx);

    assert!(!has("ddl-incomplete", cx));
    assert!(has("ddl-line", cx));
    assert!(!ddl_text(&workspace, cx).contains("INCOMPLETE"));
}

#[gpui::test]
fn the_ddl_cannot_be_typed_into_and_can_be_selected_and_copied(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = users(cx);
    keys("alt-6", cx);
    let statement = ddl_text(&workspace, cx);

    cx.simulate_input("drop table users");
    keys("enter backspace delete", cx);
    keys("ctrl-a", cx);
    keys("ctrl-c", cx);

    assert_eq!(clipboard(cx).as_deref(), Some(statement.as_str()));
    crate::tests::click("ddl-open", cx);
    assert_eq!(editor_text(&workspace, cx), statement);
    assert_eq!(executions(&sent), 0);
}

const FIRST: &str = "order_total(order_id bigint)";
const SECOND: &str = "order_total(order_id bigint, currency text)";

#[gpui::test]
fn each_overload_of_a_function_has_its_own_tab(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    select(&workspace, "Functions", cx);
    keys("right", cx);
    select(&workspace, FIRST, cx);
    keys("enter", cx);
    let first = active(&workspace, cx);
    let first_text = ddl_text(&workspace, cx);
    assert!(has("ddl-text", cx));

    select(&workspace, SECOND, cx);
    keys("alt-enter", cx);
    let second = active(&workspace, cx);
    assert_ne!(first, second);
    assert_ne!(first_text, ddl_text(&workspace, cx));
    assert_eq!(sections(&sent), vec![DetailSection::Ddl; 2]);

    select(&workspace, FIRST, cx);
    keys("enter", cx);
    assert_eq!(active(&workspace, cx), first);
    assert_eq!(sections(&sent).len(), 2);

    // The other views belong to tables.
    keys("alt-3", cx);
    assert_eq!(sections(&sent).len(), 2);
    keys("ctrl-w", cx);
    settle(cx);
    let open = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).browses.routines().count()
    });
    assert_eq!(open, 1);
}
