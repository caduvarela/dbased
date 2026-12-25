//! Every mark without text says what it is on hover.

use std::time::Duration;

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use super::{launch, open_public, open_with_enter};

fn hovering_shows_a_hint(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.debug_bounds("hint").is_some()
}

#[gpui::test]
fn explorer_icons_say_what_they_are(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);

    for icon in ["node-icon-0", "node-icon-1", "node-icon-2"] {
        assert!(hovering_shows_a_hint(icon, cx), "{icon}");
    }
}

#[gpui::test]
fn a_key_column_header_names_the_key(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);

    assert!(hovering_shows_a_hint("key-column-0", cx));
}
