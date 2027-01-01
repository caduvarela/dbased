//! What the views say rather than list, and the menu of their cells.

use dbased_commands::{
    DatabaseError, Ddl, DdlOrigin, Details, ErrorInfo, ErrorKind, Event, fake::FakeCore,
};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};

use super::{POSTGRES, active, answer, clipboard, has, keys, loads, open_sleeping, users};
use crate::{
    state::{Routine, SourceObject},
    tests::{launch_on, open_public, panel, settle},
    workspace::Workspace,
};

fn right_click(selector: &'static str, cx: &mut VisualTestContext) {
    let position = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"))
        .center();
    cx.simulate_mouse_down(position, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(position, MouseButton::Right, Modifiers::none());
    settle(cx);
}

fn highlighted(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<bool> {
    let browse = active(workspace, cx);
    let panel = panel(workspace, browse, cx);
    panel.read_with(cx, |panel, cx| {
        panel.details().read(cx).ddl_is_highlighted()
    })
}

fn statement(lines: usize) -> Details {
    Details::Ddl(Ddl {
        sql: "-- line\n".repeat(lines),
        origin: DdlOrigin::Rebuilt,
        gaps: Vec::new(),
        notes: Vec::new(),
    })
}

#[gpui::test]
fn the_menu_of_a_cell_copies_it_and_its_definition(cx: &mut TestAppContext) {
    let (_, _, cx) = users(cx);
    keys("alt-3", cx);

    right_click("detail-hint-0-0", cx);
    keys("down enter", cx);
    assert_eq!(clipboard(cx).as_deref(), Some("users_pkey"));

    right_click("detail-hint-0-0", cx);
    keys("down down enter", cx);
    let definition = clipboard(cx).expect("a definition");
    assert!(definition.starts_with("CREATE"), "{definition}");
}

#[gpui::test]
fn an_aggregate_shows_what_it_takes_and_returns(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    workspace.update_in(cx, |workspace, window, cx| {
        let aggregate = Routine {
            schema: "public".to_string(),
            name: "sum_all".to_string(),
            arguments: "numeric".to_string(),
            result: Some("numeric".to_string()),
            procedure: false,
        };
        workspace.open_routine(POSTGRES, SourceObject::Routine(aggregate), window, cx);
    });
    settle(cx);

    let lines = workspace.read_with(cx, |workspace, cx| {
        let routine = workspace.active_routine(cx).expect("a routine tab");
        routine.read(cx).details().read(cx).shown_lines(cx)
    });
    assert_eq!(
        lines,
        [
            "An aggregate has no source",
            "Arguments: (numeric)",
            "Returns: numeric"
        ]
    );
    assert!(!has("ddl-copy", cx));
}

#[gpui::test]
fn a_huge_statement_is_shown_without_highlighting(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    open_sleeping(&workspace, cx);
    keys("alt-6", cx);
    answer(&workspace, loads(&sent)[1].0, statement(3), cx);
    assert_eq!(highlighted(&workspace, cx), Some(true));

    keys("f5", cx);
    answer(&workspace, loads(&sent)[2].0, statement(50_001), cx);
    assert_eq!(highlighted(&workspace, cx), Some(false));
    assert!(has("ddl-text", cx));
}

#[gpui::test]
fn a_locked_table_is_said_in_words_on_screen(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    open_sleeping(&workspace, cx);
    let request = loads(&sent)[0].0;
    workspace.update_in(cx, |workspace, window, cx| {
        let error = ErrorInfo {
            kind: ErrorKind::Database,
            message: "canceling statement due to lock timeout".to_string(),
            database: Some(DatabaseError {
                sqlstate: "55P03".to_string(),
                message: "canceling statement due to lock timeout".to_string(),
                detail: None,
                hint: None,
                position: None,
            }),
            identity: None,
        };
        let failed = Event::RequestFailed { request, error };
        workspace.apply_events(vec![failed], window, cx);
    });
    settle(cx);

    assert!(has("detail-failure", cx));
    let failure = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let browse = state.browses.active()?;
        state.details(browse)?.1.current()?.failure.clone()
    });
    assert_eq!(
        failure.as_deref(),
        Some("Another session is changing this table")
    );
}
