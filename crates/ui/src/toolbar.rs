//! The pieces every toolbar is made of, so they share one height, spacing and tooltip.

use gpui::{
    App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    div, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::PopupMenu,
};
use gpui_kit_assets::IconName;

use crate::registry::{self, ActionId};

const HEIGHT: f32 = 36.0;

pub fn bar(cx: &App) -> Div {
    h_flex()
        .h(px(HEIGHT))
        .px_2()
        .gap_1()
        .flex_shrink_0()
        .items_center()
        .border_b_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().title_bar)
}

pub fn divider(cx: &App) -> Div {
    div().mx_1().w(px(1.0)).h(px(16.0)).bg(cx.theme().border)
}

/// An icon-only button whose tooltip names the action and its shortcut.
pub fn icon_button(id: impl Into<ElementId>, icon: impl Into<Icon>, action: ActionId) -> Button {
    Button::new(id)
        .icon(icon.into())
        .small()
        .ghost()
        .tooltip(registry::tooltip(action))
}

/// The button that opens a toolbar's overflow menu.
pub fn overflow_button(id: impl Into<ElementId>) -> Button {
    Button::new(id)
        .icon(IconName::Ellipsis)
        .small()
        .ghost()
        .tooltip("More actions")
}

/// The line of small text that says how a panel's content stands.
pub fn strip(cx: &App) -> Div {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
}

// @NOTE: buttons take no debug selector of their own, which tests need to find them.
pub fn tagged(selector: &'static str, child: impl IntoElement) -> Div {
    div()
        .debug_selector(move || selector.to_string())
        .child(child)
}

/// The overflow menu entry of an action, with its shortcut.
pub fn menu_entry(menu: PopupMenu, action: ActionId, enabled: bool) -> PopupMenu {
    let Some(spec) = registry::find(action) else {
        return menu;
    };
    menu.menu_with_disabled(spec.title, spec.action(), !enabled)
}
