//! The split tab area comes back (docs/PROJECT.md 33.7).

use std::time::Duration;

use dbased_commands::{
    Command, SavedPane, SavedSide, SavedTab, SavedText, SessionLayout, SplitDirection,
};
use gpui::{Entity, TestAppContext, VisualTestContext, px};
use gpui_component::{
    Placement,
    dock::{DockPlacement, PaneNode, PanelId},
};

use super::{
    Recorded, browse_session, core_holding, editor_tab, editor_text, postgres, session_of, start,
    wait,
};
use crate::{
    tests::{active_editor, settle, tab_count},
    workspace::Workspace,
};

const TEXTS: [&str; 4] = ["one", "two", "three", "four"];

fn group(tabs: &[usize], active: usize) -> SavedPane {
    SavedPane::Group {
        tabs: tabs.to_vec(),
        active,
    }
}

fn split(direction: SplitDirection, sides: Vec<(f32, SavedPane)>) -> SavedPane {
    SavedPane::Split {
        direction,
        sides: sides
            .into_iter()
            .map(|(share, pane)| SavedSide { share, pane })
            .collect(),
    }
}

fn layout_of(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> SessionLayout {
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.session_layout(window, cx))
    })
}

fn center_panels(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<PanelId> {
    workspace.read_with(cx, |workspace, cx| {
        let dock = workspace.dock().read(cx);
        let tree = dock.layout(DockPlacement::Center).expect("a center");
        tree.panels().collect()
    })
}

/// Moves `panel` into a new group on one side of the group holding `beside`.
fn split_off(
    workspace: &Entity<Workspace>,
    panel: PanelId,
    beside: PanelId,
    placement: Placement,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| {
        let dock = workspace.read(cx).dock().clone();
        dock.update(cx, |dock, cx| {
            let tree = dock.layout(DockPlacement::Center).expect("a center");
            let node = tree.find_panel_node(beside).expect("the group");
            dock.split_at(node, panel, placement, window, cx);
        });
    });
    settle(cx);
}

/// Sets the sizes of the outermost split, as a finished drag of its divider would.
fn resize_outer_split(workspace: &Entity<Workspace>, sizes: [f32; 2], cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let dock = workspace.read(cx).dock().clone();
        dock.update(cx, |dock, cx| {
            let tree = dock.layout(DockPlacement::Center).expect("a center");
            let node = outer_split(tree.root());
            dock.set_split_sizes(node.id(), sizes.map(px).to_vec(), window, cx);
        });
    });
    settle(cx);
}

/// The dock keeps a split at the root even around a single child.
fn outer_split(node: &PaneNode) -> &PaneNode {
    match node.kind() {
        gpui_component::dock::PaneRef::Split { children, .. } if children.len() == 1 => {
            outer_split(&children[0])
        }
        _ => node,
    }
}

/// The same arrangement, with sizes no further apart than a few pixels.
fn assert_same_panes(found: Option<&SavedPane>, wanted: Option<&SavedPane>) {
    match (found, wanted) {
        (
            Some(SavedPane::Split { direction, sides }),
            Some(SavedPane::Split {
                direction: wanted_direction,
                sides: wanted_sides,
            }),
        ) => {
            assert_eq!(direction, wanted_direction);
            assert_eq!(sides.len(), wanted_sides.len(), "{found:?}");
            for (side, wanted_side) in sides.iter().zip(wanted_sides) {
                let difference = (side.share - wanted_side.share).abs();
                assert!(difference < 0.02, "{found:?} is not {wanted:?}");
                assert_same_panes(Some(&side.pane), Some(&wanted_side.pane));
            }
        }
        _ => assert_eq!(found, wanted),
    }
}

fn texts_by_tab(core: &Recorded) -> Vec<String> {
    let session = core.next_start();
    session
        .layout
        .editors()
        .map(|editor| core.saved_text_of(editor.id).unwrap_or_default())
        .collect()
}

#[gpui::test]
fn three_groups_return_with_their_tabs_and_sizes(cx: &mut TestAppContext) {
    let tabs = (1..=4)
        .map(|id| (editor_tab(id, Some(postgres())), TEXTS[id as usize - 1]))
        .collect();
    let plain = session_of(tabs, 0);
    let (workspace, core, cx) = start(core_holding(&plain), plain, cx);
    settle(cx);

    let panels = center_panels(&workspace, cx);
    split_off(&workspace, panels[2], panels[0], Placement::Right, cx);
    split_off(&workspace, panels[3], panels[2], Placement::Bottom, cx);
    resize_outer_split(&workspace, [700.0, 300.0], cx);
    wait(Duration::from_secs(10), cx);

    let session = core.next_start();
    let saved = session.layout.panes.clone().expect("the splits are saved");
    assert!(saved.fits(4), "{saved:?}");
    let SavedPane::Split { direction, sides } = &saved else {
        panic!("{saved:?}");
    };
    assert_eq!(*direction, SplitDirection::Row);
    assert!((sides[0].share - 0.7).abs() < 0.02, "{saved:?}");

    let (restarted, core, cx) = start(core_holding(&session), session.clone(), cx);
    settle(cx);

    let shown = layout_of(&restarted, cx);
    assert_same_panes(shown.panes.as_ref(), Some(&saved));
    assert_eq!(shown.tabs, session.layout.tabs);
    assert_eq!(shown.active, session.layout.active);
    let filled = restarted.read_with(cx, |workspace, cx| workspace.filled_editors(cx));
    assert_eq!(filled, 3);
    let active = session.layout.active.expect("an active tab");
    let SavedTab::Editor(editor) = &session.layout.tabs[active] else {
        panic!("an editor was active");
    };
    let text = core.saved_text_of(editor.id).expect("its text");
    assert_eq!(editor_text(&restarted, cx), text);
    let focused = active_editor(&restarted, cx);
    assert!(cx.update(|window, cx| focused.read(cx).is_focused(window, cx)));
    wait(Duration::from_secs(10), cx);
    assert_eq!(texts_by_tab(&core).len(), 4);
    let connecting = core.sent(|command| {
        matches!(
            command,
            Command::Connect { .. } | Command::Execute { .. } | Command::OpenBrowse { .. }
        )
    });
    assert_eq!(connecting, 0);

    // @NOTE: closing the only tab of a group removes the group; reopening brings the tab back.
    cx.simulate_keystrokes("ctrl-w");
    wait(Duration::from_secs(10), cx);
    let closed = core.next_start().layout;
    assert_eq!(closed.tabs.len(), 3);
    assert!(closed.panes.expect("still split").fits(3));
    cx.simulate_keystrokes("ctrl-shift-t");
    wait(Duration::from_secs(10), cx);
    let reopened = core.next_start().layout;
    assert_eq!(reopened.tabs.len(), 4);
    assert!(reopened.panes.expect("still split").fits(4));
}

#[gpui::test]
fn the_tab_that_was_active_in_a_later_group_is_active_again(cx: &mut TestAppContext) {
    for (active, text) in TEXTS.iter().enumerate().take(3) {
        let tabs = (1..=3)
            .map(|id| (editor_tab(id, Some(postgres())), TEXTS[id as usize - 1]))
            .collect();
        let mut session = session_of(tabs, active);
        session.layout.panes = Some(split(
            SplitDirection::Column,
            vec![
                (0.3, group(&[0], 0)),
                (0.3, group(&[1], 0)),
                (0.4, group(&[2], 0)),
            ],
        ));

        let (workspace, _, cx) = start(core_holding(&session), session, cx);
        settle(cx);

        assert_eq!(editor_text(&workspace, cx), *text);
        assert_eq!(layout_of(&workspace, cx).active, Some(active));
    }
}

#[gpui::test]
fn a_damaged_arrangement_keeps_every_tab_and_its_text(cx: &mut TestAppContext) {
    let tabs = (1..=3)
        .map(|id| (editor_tab(id, Some(postgres())), TEXTS[id as usize - 1]))
        .collect();
    let mut session = session_of(tabs, 2);
    session.layout.panes = Some(split(
        SplitDirection::Row,
        vec![(0.5, group(&[0, 1], 0)), (0.5, group(&[1], 0))],
    ));

    let (workspace, core, cx) = start(core_holding(&session), session, cx);
    settle(cx);

    assert_eq!(tab_count(&workspace, cx), 3);
    assert_eq!(layout_of(&workspace, cx).panes, None);
    assert_eq!(editor_text(&workspace, cx), "three");
    cx.simulate_input("!");
    wait(Duration::from_secs(10), cx);
    assert_eq!(texts_by_tab(&core), ["one", "two", "!three"]);
}

#[gpui::test]
fn a_table_beside_an_editor_returns_without_connecting(cx: &mut TestAppContext) {
    let mut session = browse_session();
    let editor = editor_tab(1, Some(postgres()));
    session.texts.push(SavedText {
        tab: editor.id,
        text: TEXTS[0].into(),
    });
    session.layout.tabs.push(SavedTab::Editor(editor));
    session.layout.active = Some(1);
    session.layout.panes = Some(split(
        SplitDirection::Row,
        vec![(0.5, group(&[0], 0)), (0.5, group(&[1], 0))],
    ));
    let wanted = session.layout.clone();

    let (workspace, core, cx) = start(core_holding(&session), session, cx);
    settle(cx);

    let shown = layout_of(&workspace, cx);
    assert_same_panes(shown.panes.as_ref(), wanted.panes.as_ref());
    assert_eq!(shown.active, wanted.active);
    let connecting = core.sent(|command| {
        matches!(
            command,
            Command::Connect { .. } | Command::OpenBrowse { .. }
        )
    });
    assert_eq!(connecting, 0);
}
