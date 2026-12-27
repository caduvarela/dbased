//! The value viewer (docs/PROJECT.md 23.10) over `FakeCore` and its samples table.

use std::sync::{Arc, Mutex};

use dbased_commands::{
    COMMAND_CAPACITY, Command, ConnectionId, EVENT_CAPACITY, Event, SaveTarget, TableName, bridge,
    fake::{FakeCore, LARGE_ROW},
};
use gpui::{Entity, Focusable as _, TestAppContext, VisualTestContext, px, size};

use super::{
    Sent, browse_ids, commands, grid_rows, launch_on, launch_over, open_public, panel, settle,
};
use crate::{
    browse_panel::BrowsePanel,
    state::ValueNotice,
    value_panel::{CopyWhat, ValuePanel},
    value_view::present::ViewAs,
    workspace::Workspace,
};

const TEXT: usize = 2;
const PAYLOAD: usize = 3;
const DATA: usize = 5;

pub(super) struct Viewer<'a> {
    pub(super) workspace: Entity<Workspace>,
    pub(super) tab: Entity<BrowsePanel>,
    pub(super) sent: Sent,
    pub(super) cx: &'a mut VisualTestContext,
}

/// Opens `name` of `public` and puts the keyboard on its grid.
pub(super) fn open<'a>(name: &str, cx: &'a mut TestAppContext) -> Viewer<'a> {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    let table = TableName {
        schema: "public".to_string(),
        name: name.to_string(),
    };
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.open_table(ConnectionId(1), table, window, cx);
    });
    settle(cx);
    let id = browse_ids(&workspace, cx)[0];
    let tab = panel(&workspace, id, cx);
    let mut viewer = Viewer {
        workspace,
        tab,
        sent,
        cx,
    };
    viewer.select(0, 0);
    viewer
}

impl Viewer<'_> {
    pub(super) fn select(&mut self, row: usize, column: usize) {
        let grid = self
            .tab
            .read_with(self.cx, |tab, _| tab.table().expect("a grid").clone());
        grid.update_in(self.cx, |grid, window, cx| {
            grid.focus_handle(cx).focus(window, cx);
            grid.set_selected_cell(row, column, cx);
        });
        settle(self.cx);
    }

    pub(super) fn selected(&mut self) -> Option<(usize, usize)> {
        let tab = self.tab.clone();
        tab.read_with(self.cx, |tab, cx| {
            tab.table().expect("a grid").read(cx).selected_cell(cx)
        })
    }

    pub(super) fn press(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        settle(self.cx);
    }

    pub(super) fn show(&mut self, row: usize, column: usize) -> Entity<ValuePanel> {
        self.select(row, column);
        if self.value_panel().is_none() {
            self.press("f7");
        }
        self.value_panel().expect("the panel is open")
    }

    pub(super) fn value_panel(&mut self) -> Option<Entity<ValuePanel>> {
        let tab = self.tab.clone();
        tab.read_with(self.cx, |tab, _| tab.value_panel().cloned())
    }

    pub(super) fn fetched(&self) -> usize {
        let sent = commands(&self.sent);
        let fetches = sent
            .iter()
            .filter(|command| matches!(command, Command::FetchValue { .. }));
        fetches.count()
    }

    fn told(&mut self, panel: &Entity<ValuePanel>) -> String {
        panel.read_with(self.cx, |panel, cx| panel.told(cx))
    }

    fn text(&mut self, panel: &Entity<ValuePanel>) -> String {
        panel.read_with(self.cx, |panel, cx| panel.text(cx).to_string())
    }

    fn shown(&mut self, selector: &'static str) -> bool {
        self.cx.debug_bounds(selector).is_some()
    }

    fn copied(&mut self, panel: &Entity<ValuePanel>, what: CopyWhat) -> Option<String> {
        panel.read_with(self.cx, |panel, _| panel.copied_text(what))
    }

    /// Saves through the prompt and returns what the fake was asked to write.
    fn save(&mut self) -> Vec<Command> {
        let panel = self.value_panel().expect("the panel is open");
        panel.update_in(self.cx, |panel, window, cx| panel.save_as(window, cx));
        self.cx.run_until_parked();
        self.cx
            .simulate_new_path_selection(|directory| Some(directory.join("saved.bin")));
        settle(self.cx);
        commands(&self.sent)
            .into_iter()
            .filter(|command| matches!(command, Command::SaveValue { .. }))
            .collect()
    }
}

#[gpui::test]
fn closed_the_viewer_asks_for_nothing_and_open_it_follows(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);
    for _ in 0..10 {
        viewer.press("down");
    }
    assert_eq!(viewer.fetched(), 0);
    assert!(viewer.value_panel().is_none());

    viewer.press("f7");

    assert_eq!(viewer.fetched(), 1);
    assert!(viewer.shown("value-panel"));
    viewer.press("down");
    assert_eq!(viewer.selected(), Some((11, 0)));
    assert_eq!(viewer.fetched(), 2);

    viewer.press("f7");
    assert!(viewer.value_panel().is_none());
    assert!(!viewer.shown("value-panel"));
}

#[gpui::test]
fn holding_down_asks_once_for_where_it_stops(cx: &mut TestAppContext) {
    let mut viewer = open("users", cx);
    let panel = viewer.show(0, 1);
    let before = viewer.fetched();

    for _ in 0..50 {
        viewer.cx.simulate_keystrokes("down");
    }
    settle(viewer.cx);

    assert!(viewer.fetched() - before <= 2);
    assert_eq!(viewer.text(&panel), "user51@example.com");
    let row = panel.read_with(viewer.cx, |panel, _| panel.row_shown());
    assert_eq!(row, Some(50));
}

#[gpui::test]
fn json_is_formatted_as_typed_and_each_copy_takes_its_own_text(cx: &mut TestAppContext) {
    const STORED: &str = r#"{"a":9007199254740993,"a":1.0}"#;
    let mut viewer = open("samples", cx);
    let panel = viewer.show(1, TEXT);

    let formatted = viewer.text(&panel);
    assert_eq!(formatted, "{\n  \"a\": 9007199254740993,\n  \"a\": 1.0\n}");
    assert!(viewer.told(&panel).starts_with("JSON, formatted"));
    assert_eq!(viewer.copied(&panel, CopyWhat::Shown), Some(formatted));
    assert_eq!(
        viewer.copied(&panel, CopyWhat::Stored).as_deref(),
        Some(STORED)
    );

    super::click("value-stored", viewer.cx);
    assert_eq!(viewer.text(&panel), STORED);

    viewer.select(1, TEXT);
    viewer.press("ctrl-c");
    let clipboard = viewer.cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(clipboard.as_deref(), Some(STORED));
}

#[gpui::test]
fn a_base64_picture_is_drawn_and_saved_as_the_file_it_is(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);
    let panel = viewer.show(5, TEXT);

    let told = viewer.told(&panel);
    assert!(told.starts_with("PNG image"), "{told}");
    assert!(told.contains("decoded from Base64"), "{told}");
    assert!(viewer.shown("value-image"));

    let saves = viewer.save();
    let Some(Command::SaveValue { source, target, .. }) = saves.last() else {
        panic!("nothing was saved");
    };
    let SaveTarget::File(path) = target else {
        panic!("not saved to a file");
    };
    assert!(path.ends_with("saved.bin"));
    let dbased_commands::SaveSource::Bytes(bytes) = source else {
        panic!("the decoded file is sent");
    };
    assert!(bytes.starts_with(b"\x89PNG"));

    super::click("value-stored", viewer.cx);
    let saves = viewer.save();
    let is_cell = matches!(
        saves.last(),
        Some(Command::SaveValue {
            source: dbased_commands::SaveSource::Cell { .. },
            ..
        })
    );
    assert!(is_cell, "Stored saves the Base64 text of the cell");
    let notice = viewer.workspace.read_with(viewer.cx, |workspace, cx| {
        workspace.state().read(cx).viewer.notice.clone()
    });
    assert!(matches!(notice, Some(ValueNotice::Saved { .. })));
    assert!(viewer.shown("value-notice"));
}

#[gpui::test]
fn the_chosen_view_stays_with_its_column(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);
    let panel = viewer.show(0, TEXT);
    panel.update_in(viewer.cx, |panel, window, cx| {
        panel.choose_view(ViewAs::Hex, window, cx);
    });
    settle(viewer.cx);
    assert!(viewer.shown("value-hex-rows"));

    viewer.press("down");
    assert!(viewer.shown("value-hex-rows"));
    assert_eq!(
        panel.read_with(viewer.cx, |panel, _| panel.view()),
        ViewAs::Hex
    );

    viewer.press("right");
    assert_eq!(
        panel.read_with(viewer.cx, |panel, _| panel.view()),
        ViewAs::Auto
    );
    assert!(viewer.shown("value-text"));
}

#[gpui::test]
fn a_staged_value_shows_as_edited_until_discarded(cx: &mut TestAppContext) {
    let mut viewer = open("users", cx);
    let panel = viewer.show(0, 1);
    let original = viewer.text(&panel);
    let before = viewer.fetched();

    viewer.press("f2");
    viewer.press("ctrl-a");
    viewer.cx.simulate_input("changed@example.com");
    viewer.press("enter");
    viewer.select(0, 1);

    assert_eq!(viewer.text(&panel), "changed@example.com");
    assert!(viewer.shown("value-edited"));
    assert_eq!(viewer.fetched(), before, "a staged value needs no request");

    let id = browse_ids(&viewer.workspace, viewer.cx)[0];
    let state = viewer
        .workspace
        .read_with(viewer.cx, |workspace, _| workspace.state().clone());
    state.update(viewer.cx, |state, cx| {
        state.discard_browse_changes(id);
        cx.notify();
    });
    settle(viewer.cx);

    assert_eq!(viewer.text(&panel), original);
    assert!(!viewer.shown("value-edited"));
}

#[gpui::test]
fn the_keyboard_goes_to_the_value_and_back_to_the_same_cell(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);
    viewer.select(3, TEXT);

    viewer.press("shift-f7");
    let panel = viewer.value_panel().expect("the panel is open");
    let inside = panel.update_in(viewer.cx, |panel, window, cx| {
        panel.contains_focus(window, cx)
    });
    assert!(inside);

    viewer.press("escape");

    assert_eq!(viewer.selected(), Some((3, TEXT)));
    assert!(
        viewer
            .tab
            .update_in(viewer.cx, |tab, window, cx| tab.is_focused(window, cx))
    );
    viewer.press("down");
    assert_eq!(viewer.selected(), Some((4, TEXT)));
}

#[gpui::test]
fn a_large_value_is_loaded_in_part_until_asked_for(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);
    let row = LARGE_ROW as usize;
    let panel = viewer.show(row, DATA);
    let column = panel.read_with(viewer.cx, |panel, _| {
        panel.column_shown().map(str::to_string)
    });
    assert_eq!(column.as_deref(), Some("data"));

    let told = viewer.told(&panel);
    assert!(told.contains("first 8.0 MiB loaded"), "{told}");
    assert_eq!(viewer.copied(&panel, CopyWhat::Shown), None);

    super::click("value-load-all", viewer.cx);

    let told = viewer.told(&panel);
    assert!(!told.contains("loaded"), "{told}");
    assert!(!viewer.shown("value-load-all"));
}

#[gpui::test]
fn leaving_a_picture_frees_it(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);
    let panel = viewer.show(0, DATA);
    let image = panel
        .read_with(viewer.cx, |panel, _| panel.image())
        .expect("a picture");
    viewer.cx.update(|window, _| window.refresh());
    settle(viewer.cx);
    let drawn = viewer
        .cx
        .update(|window, _| window.has_image_atlas_entry(&image));
    assert!(drawn);

    viewer.press("f7");

    let kept = viewer
        .cx
        .update(|window, _| window.has_image_atlas_entry(&image));
    assert!(!kept);
}

#[gpui::test]
fn only_harmless_types_are_offered_to_be_opened(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);
    viewer.show(9, DATA);
    assert!(!viewer.shown("value-open"), "ZIP");
    viewer.select(10, DATA);
    assert!(!viewer.shown("value-open"), "a program");
    viewer.select(0, DATA);
    assert!(viewer.shown("value-open"), "a picture");
    viewer.select(0, PAYLOAD);

    // @NOTE: not clicked: the answer would be handed to the system's application.
    let offered = viewer.value_panel().expect("the panel is open");
    let kind = offered.update(viewer.cx, |panel, cx| panel.open_as(cx));
    assert_eq!(kind.map(|kind| kind.extension()), Some("txt"));
}

#[gpui::test]
fn a_narrow_window_puts_the_panel_below(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);
    viewer.show(1, TEXT);
    let beside = viewer.cx.debug_bounds("value-panel").expect("the panel");
    let window = viewer.cx.update(|window, _| window.viewport_size());

    viewer.cx.simulate_resize(size(px(500.0), px(800.0)));
    settle(viewer.cx);
    let below = viewer.cx.debug_bounds("value-panel").expect("the panel");
    assert!(below.origin.y > beside.origin.y);

    viewer.cx.simulate_resize(window);
    settle(viewer.cx);
    let again = viewer.cx.debug_bounds("value-panel").expect("the panel");
    assert_eq!(again.origin.y, beside.origin.y);
}

#[gpui::test]
fn an_answer_for_a_cell_already_left_changes_nothing(cx: &mut TestAppContext) {
    let (ui_link, core_link) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
    let held: Arc<Mutex<Vec<Event>>> = Arc::default();
    let holding = held.clone();
    let events = core_link.events.clone();
    cx.executor()
        .spawn(async move {
            let mut core = FakeCore::new();
            for event in core.initial_events() {
                core_link.events.send(event).await.ok();
            }
            while let Ok(command) = core_link.commands.recv().await {
                for event in core.handle(command) {
                    if matches!(event, Event::ValueLoaded { .. }) {
                        if let Ok(mut held) = holding.lock() {
                            held.push(event);
                        }
                    } else {
                        core_link.events.send(event).await.ok();
                    }
                }
            }
        })
        .detach();
    let (workspace, cx) = launch_over(ui_link, cx);
    open_public(&workspace, cx);
    let table = TableName {
        schema: "public".to_string(),
        name: "users".to_string(),
    };
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.open_table(ConnectionId(1), table, window, cx);
    });
    settle(cx);
    let tab = panel(&workspace, browse_ids(&workspace, cx)[0], cx);
    assert!(grid_rows(&tab, cx) > 1);
    let grid = tab.read_with(cx, |tab, _| tab.table().expect("a grid").clone());
    grid.update_in(cx, |grid, window, cx| {
        grid.focus_handle(cx).focus(window, cx);
        grid.set_selected_cell(0, 1, cx);
    });
    cx.simulate_keystrokes("f7");
    settle(cx);
    let value = tab
        .read_with(cx, |tab, _| tab.value_panel().cloned())
        .expect("the panel is open");

    cx.simulate_keystrokes("down");
    settle(cx);
    let first = held.lock().expect("held").remove(0);
    events.try_send(first).expect("room for an event");
    settle(cx);

    assert_eq!(value.read_with(cx, |panel, cx| panel.text(cx)).as_ref(), "");
    let second = held.lock().expect("held").remove(0);
    events.try_send(second).expect("room for an event");
    settle(cx);
    let text = value.read_with(cx, |panel, cx| panel.text(cx));
    assert_eq!(text.as_ref(), "user2@example.com");
}

#[gpui::test]
fn the_button_opens_it_and_the_width_returns_after_a_restart(cx: &mut TestAppContext) {
    let mut viewer = open("samples", cx);

    super::click("browse-show-value", viewer.cx);

    assert!(viewer.shown("value-panel"));
    let layout = viewer
        .workspace
        .update_in(viewer.cx, |workspace, window, cx| {
            workspace.session_layout(window, cx)
        });
    assert!(layout.viewer.open);
    assert_eq!(layout.viewer.size, crate::state::VIEWER_WIDTH);

    super::click("value-close", viewer.cx);
    assert!(!viewer.shown("value-panel"));
}

#[gpui::test]
fn a_query_result_has_the_viewer_too(cx: &mut TestAppContext) {
    let (workspace, cx) = super::launch(cx);
    super::run_script(&workspace, "select 3", cx);

    super::click("show-value", cx);

    assert!(cx.debug_bounds("value-panel").is_some());
    let told = workspace.read_with(cx, |workspace, cx| {
        let tab = workspace.state().read(cx).tabs.active()?;
        let result = tab.results.last().copied()?;
        let panel = workspace.result_panel(result, cx)?;
        let value = panel.read(cx).value_panel()?.clone();
        value.read(cx).column_shown().map(str::to_string)
    });
    assert_eq!(told, None, "no cell is selected yet");
}
