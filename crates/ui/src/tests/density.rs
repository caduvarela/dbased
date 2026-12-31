//! The density setting changes the heights of what is on screen at once (docs/PROJECT.md 32.1).

use gpui::{Pixels, TestAppContext, VisualTestContext, px};

use super::{launch, open_public, open_with_enter, settle};
use crate::{
    look::{Density, ValueColors},
    settings::Setting,
    workspace::Workspace,
};

fn change(workspace: &gpui::Entity<Workspace>, setting: Setting, cx: &mut VisualTestContext) {
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.change_setting(setting, window, cx);
    });
    settle(cx);
}

fn height(selector: &'static str, cx: &mut VisualTestContext) -> Pixels {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"))
        .size
        .height
}

#[gpui::test]
fn the_tree_and_the_grid_follow_the_density_at_once(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    change(&workspace, Setting::ValueColors(ValueColors::Vivid), cx);

    assert_eq!(height("explorer-row-0", cx), px(24.0));
    #[cfg(not(feature = "table-grid"))]
    assert_eq!(height("column-header-0", cx), px(26.0) - px(1.0));

    change(&workspace, Setting::Density(Density::Comfortable), cx);

    assert_eq!(height("explorer-row-0", cx), px(30.0));
    #[cfg(not(feature = "table-grid"))]
    assert_eq!(height("column-header-0", cx), px(32.0) - px(1.0));
}

#[gpui::test]
fn a_column_header_shows_its_type_and_its_key(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);

    #[cfg(not(feature = "table-grid"))]
    {
        assert!(cx.debug_bounds("key-icon-0").is_some());
        assert!(cx.debug_bounds("type-icon-1").is_some());
    }
}
