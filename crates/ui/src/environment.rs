//! The marks of a connection's environment (docs/PROJECT.md 16.2): a small filled square and
//! the name in the same color, never a color alone.

use dbased_commands::{
    ConnectionSummary, ENVIRONMENT_NAME_LIMIT, Endpoint, Environment, EnvironmentColor,
};
use gpui::{
    App, Div, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, prelude::FluentBuilder as _, px, rgb,
};
use gpui_component::{ActiveTheme as _, h_flex};

use crate::icons::with_hint;

/// Where a name is cut in a tab.
const TAB_NAME_WIDTH: f32 = 80.0;
/// Where a name is cut elsewhere: long enough for the built-in names in both languages.
const NAME_WIDTH: f32 = 140.0;

pub const COLORS: [EnvironmentColor; 8] = [
    EnvironmentColor::Red,
    EnvironmentColor::Orange,
    EnvironmentColor::Yellow,
    EnvironmentColor::Green,
    EnvironmentColor::Teal,
    EnvironmentColor::Blue,
    EnvironmentColor::Purple,
    EnvironmentColor::Gray,
];

/// The built-in names follow the language; a custom one is shown as typed.
pub fn name(environment: &Environment) -> SharedString {
    let key = match environment {
        Environment::Development => "environment.development",
        Environment::Staging => "environment.staging",
        Environment::Production => "environment.production",
        Environment::Custom { name, .. } => {
            // @NOTE: a name written into the file by hand may be of any length.
            let shown: String = name.chars().take(ENVIRONMENT_NAME_LIMIT * 2).collect();
            return shown.into();
        }
    };
    crate::i18n::text(key).into()
}

pub fn color_name(color: EnvironmentColor) -> &'static str {
    let key = match color {
        EnvironmentColor::Red => "environment.color.red",
        EnvironmentColor::Orange => "environment.color.orange",
        EnvironmentColor::Yellow => "environment.color.yellow",
        EnvironmentColor::Green => "environment.color.green",
        EnvironmentColor::Teal => "environment.color.teal",
        EnvironmentColor::Blue => "environment.color.blue",
        EnvironmentColor::Purple => "environment.color.purple",
        EnvironmentColor::Gray => "environment.color.gray",
    };
    crate::i18n::text(key)
}

fn hex(color: EnvironmentColor, dark: bool) -> u32 {
    let (dark_hex, light_hex) = match color {
        EnvironmentColor::Red => (0xF07178, 0xB3261E),
        EnvironmentColor::Orange => (0xFF8F40, 0xA04400),
        EnvironmentColor::Yellow => (0xE6B450, 0x7A5700),
        EnvironmentColor::Green => (0xAAD94C, 0x4A6A00),
        EnvironmentColor::Teal => (0x95E6CB, 0x00695C),
        EnvironmentColor::Blue => (0x59C2FF, 0x1A5FA8),
        EnvironmentColor::Purple => (0xD2A6FF, 0x7A3FB5),
        EnvironmentColor::Gray => (0x9AA3B2, 0x565D69),
    };
    if dark { dark_hex } else { light_hex }
}

pub fn color(color: EnvironmentColor, cx: &App) -> Hsla {
    rgb(hex(color, cx.theme().is_dark())).into()
}

pub fn square(color: Hsla) -> Div {
    div()
        .size(px(8.0))
        .flex_shrink_0()
        .rounded(px(2.0))
        .bg(color)
}

fn badge_of(environment: &Environment, width: f32, cx: &App) -> Div {
    let color = color(environment.color(), cx);
    h_flex()
        .gap_1()
        .items_center()
        .flex_shrink_0()
        .text_color(color)
        .child(square(color))
        .child(div().max_w(px(width)).truncate().child(name(environment)))
}

pub fn environment_badge(environment: &Environment, cx: &App) -> Div {
    badge_of(environment, NAME_WIDTH, cx)
}

/// The badge of a tab: the name is cut short, and whole in the tooltip.
pub fn tab_badge(environment: &Environment, id: u64, cx: &App) -> impl IntoElement + use<> {
    let badge =
        badge_of(environment, TAB_NAME_WIDTH, cx).debug_selector(|| "tab-environment".to_string());
    with_hint(("tab-environment", id), name(environment), badge)
}

/// The badge where it must not be missed: Production is filled, the others stay as elsewhere.
pub fn status_badge(environment: &Environment, cx: &App) -> Div {
    if *environment != Environment::Production {
        return environment_badge(environment, cx);
    }
    let fill = color(environment.color(), cx);
    div()
        .px_1p5()
        .rounded(px(3.0))
        .flex_shrink_0()
        .bg(fill)
        .text_color(cx.theme().background)
        .font_weight(FontWeight::BOLD)
        .child(name(environment))
}

/// A rule across the top of what runs against Production, so its tab cannot be taken for
/// another.
pub fn production_rule(environment: Option<&Environment>, cx: &App) -> Option<Div> {
    let environment = environment.filter(|environment| **environment == Environment::Production)?;
    Some(
        div()
            .debug_selector(|| "production-rule".to_string())
            .h(px(2.0))
            .w_full()
            .flex_shrink_0()
            .bg(color(environment.color(), cx)),
    )
}

/// The database a connection reaches, as the dialogs name it.
pub fn database_of(connection: &ConnectionSummary) -> String {
    match &connection.settings.endpoint {
        Endpoint::Server(server) => server.database.clone(),
        Endpoint::File(file) => file
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

/// Which connection a dialog is about: its environment, name and database.
pub fn connection_heading(connection: &ConnectionSummary, cx: &App) -> Div {
    let database = database_of(connection);
    h_flex()
        .debug_selector(|| "connection-heading".to_string())
        .gap_2()
        .items_center()
        .text_sm()
        .min_w_0()
        .children(
            connection
                .settings
                .environment
                .as_ref()
                .map(|environment| status_badge(environment, cx)),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::BOLD)
                .child(SharedString::from(connection.settings.name.clone())),
        )
        .when(!database.is_empty(), |line| {
            line.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(SharedString::from(database)),
            )
        })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use gpui::{Rgba, TestAppContext};
    use gpui_component::ThemeMode;

    use super::*;

    /// The relative luminance of WCAG 2.
    fn luminance(color: Rgba) -> f32 {
        let channel = |value: f32| {
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }

    fn contrast(one: Rgba, other: Rgba) -> f32 {
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    #[gpui::test]
    fn every_color_stays_readable_on_every_surface_of_both_themes(cx: &mut TestAppContext) {
        cx.update(crate::init);
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            cx.update(|cx| crate::theme::show(mode, cx));
            cx.update(|cx| {
                let theme = cx.theme();
                let page = theme.background;
                // @NOTE: a selected row is a see-through wash over the page or the sidebar.
                let surfaces = [
                    page,
                    theme.sidebar,
                    theme.tab_bar,
                    theme.popover,
                    theme.secondary,
                    theme.list_hover,
                    theme.title_bar,
                    theme.status_bar,
                    theme.sidebar.blend(theme.list_active),
                    page.blend(theme.list_active),
                ];
                for surface in surfaces {
                    for shown in COLORS {
                        let ratio = contrast(rgb(hex(shown, mode.is_dark())), surface.into());
                        assert!(ratio >= 4.5, "{shown:?} {mode:?}: {ratio}");
                    }
                }
                // Production filled, with the page color as text.
                let fill = rgb(hex(EnvironmentColor::Red, mode.is_dark()));
                assert!(contrast(fill, page.into()) >= 4.5);
            });
        }
    }
}
