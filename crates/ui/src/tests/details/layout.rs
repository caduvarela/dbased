//! The toolbar of a narrow tab (docs/PROJECT.md 19.1).

use gpui::{Entity, TestAppContext, VisualTestContext, px, size};

use super::{has, keys, users};
use crate::{tests::settle, workspace::Workspace};

const WORDS: [&str; 6] = [
    "view-data",
    "view-columns",
    "view-indexes",
    "view-keys",
    "view-triggers",
    "view-ddl",
];

/// Makes the tab `width` wide: the window less the explorer beside it.
fn narrow_to(width: f32, workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let explorer = workspace.read_with(cx, |workspace, _| workspace.explorer_width());
    cx.simulate_resize(size(px(width + explorer), px(700.0)));
    // The width is seen while drawing and counts in the frame after.
    for _ in 0..3 {
        workspace.update(cx, |_, cx| cx.notify());
        settle(cx);
    }
}

fn assert_words_within(width: f32, workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let explorer = workspace.read_with(cx, |workspace, _| workspace.explorer_width());
    for word in WORDS {
        let bounds = cx.debug_bounds(word).unwrap_or_else(|| panic!("no {word}"));
        assert!(
            f32::from(bounds.right()) <= width + explorer + 2.0,
            "{word} at {width}: {bounds:?}"
        );
    }
}

#[gpui::test]
fn the_words_stay_and_the_buttons_give_way(cx: &mut TestAppContext) {
    let (workspace, _, cx) = users(cx);

    narrow_to(1100.0, &workspace, cx);
    assert!(has("browse-apply", cx));
    assert!(!has("toolbar-more", cx));

    for width in [700.0, 520.0, 420.0] {
        narrow_to(width, &workspace, cx);
        assert_words_within(width, &workspace, cx);
    }
    assert!(has("toolbar-more", cx));
    assert!(!has("browse-apply", cx));

    keys("alt-6", cx);
    narrow_to(1100.0, &workspace, cx);
    let labelled = cx.debug_bounds("ddl-open").expect("open").size.width;
    narrow_to(520.0, &workspace, cx);
    let icon = cx.debug_bounds("ddl-open").expect("open").size.width;
    assert!(icon < labelled, "{icon:?} {labelled:?}");
    assert_words_within(520.0, &workspace, cx);
}

#[gpui::test]
fn the_menu_of_a_narrow_toolbar_does_what_the_buttons_did(cx: &mut TestAppContext) {
    let (workspace, _, cx) = users(cx);
    keys("alt-6", cx);
    narrow_to(420.0, &workspace, cx);

    crate::tests::click("toolbar-more", cx);
    // Reload, then Copy.
    keys("down down enter", cx);

    let statement = cx.read_from_clipboard().and_then(|item| item.text());
    assert!(statement.expect("the DDL").starts_with("CREATE TABLE"));
}
