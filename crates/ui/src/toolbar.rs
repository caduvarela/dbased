//! The pieces every toolbar is made of, so they share one height, spacing and tooltip.

use crate::{
    look,
    registry::{self, ActionId},
};
use gpui::{
    App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    div, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
};

pub fn bar(cx: &App) -> Div {
    h_flex()
        .h(look::sizes(cx).toolbar)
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
pub fn icon_button(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    action: ActionId,
    cx: &App,
) -> Button {
    crate::focus::button(id, cx)
        .icon(icon.into())
        .small()
        .ghost()
        .tooltip(registry::tooltip(action))
}

/// The line of small text that says how a panel's content stands.
pub fn strip(cx: &App) -> Div {
    h_flex()
        .h(look::sizes(cx).strip)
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
