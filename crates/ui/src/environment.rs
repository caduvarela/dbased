//! How a connection is marked (docs/PROJECT.md 32.3): its own icon in the color of its
//! environment, dimmed while it is not connected, and the name as small text in that color.

use dbased_commands::{
    ConnectionState, ConnectionSummary, ENVIRONMENT_NAME_LIMIT, Endpoint, Environment,
    EnvironmentColor,
};
use gpui::{
    App, Div, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
    px,
};
use gpui_component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit_assets::IconName;

use crate::{colors, icons::with_hint, state::state_label};

/// Where an environment's name is cut.
const NAME_WIDTH: f32 = 140.0;
/// How much of its color an icon keeps while its connection is not open.
const NOT_CONNECTED: f32 = 0.45;
/// Where the parts of a tab are cut: the connection's name well before the query's.
const TAB_TITLE_WIDTH: f32 = 240.0;
const TAB_CONNECTION_WIDTH: f32 = 90.0;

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

pub fn color(color: EnvironmentColor, cx: &App) -> Hsla {
    colors::environment(color, cx)
}

pub fn square(color: Hsla) -> Div {
    div()
        .size(px(8.0))
        .flex_shrink_0()
        .rounded(px(2.0))
        .bg(color)
}

/// Muted without an environment; dimmed unless connected.
pub fn icon_color(environment: Option<&Environment>, state: ConnectionState, cx: &App) -> Hsla {
    let base = environment.map_or(cx.theme().muted_foreground, |environment| {
        color(environment.color(), cx)
    });
    if state == ConnectionState::Connected {
        return base;
    }
    base.opacity(NOT_CONNECTED)
}

pub fn connection_icon(environment: Option<&Environment>, state: ConnectionState, cx: &App) -> Div {
    let tint = icon_color(environment, state, cx);
    div()
        .flex_shrink_0()
        .child(Icon::new(IconName::Database).small().text_color(tint))
}

/// What the icon says on hover: whether it is connected, and where.
fn mark_hint(environment: Option<&Environment>, state: ConnectionState) -> SharedString {
    let state = state_label(state);
    match environment {
        Some(environment) => format!("{state} · {}", name(environment)).into(),
        None => state.into(),
    }
}

/// The icon where nothing beside it tells the state in words.
pub fn marked_icon(
    selector: &'static str,
    id: u64,
    environment: Option<&Environment>,
    state: ConnectionState,
    cx: &App,
) -> impl IntoElement + use<> {
    let hint = mark_hint(environment, state);
    with_hint(
        (selector, id),
        hint.clone(),
        connection_icon(environment, state, cx),
    )
    .debug_selector(move || selector.to_string())
    .flex_shrink_0()
    .role(Role::Image)
    .aria_label(hint)
}

/// The environment's name as plain small text in its color.
pub fn environment_name(environment: &Environment, cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .max_w(px(NAME_WIDTH))
        .truncate()
        .text_xs()
        .text_color(color(environment.color(), cx))
        .child(name(environment))
}

/// Icon and name, for a list where an environment is chosen.
pub fn environment_choice(environment: &Environment, cx: &App) -> Div {
    h_flex()
        .gap_1p5()
        .items_center()
        .child(connection_icon(
            Some(environment),
            ConnectionState::Connected,
            cx,
        ))
        .child(environment_name(environment, cx))
}

/// A tab: the connection's icon, what is open in it and the connection's name.
pub fn tab_label(
    connection: Option<&ConnectionSummary>,
    connection_name: SharedString,
    title: SharedString,
    id: u64,
    cx: &App,
) -> Div {
    let environment = connection.and_then(|connection| connection.settings.environment.as_ref());
    let state = connection.map_or(ConnectionState::Disconnected, |connection| connection.state);
    let selector = if environment.is_some() {
        "tab-environment"
    } else {
        "tab-connection"
    };
    h_flex()
        .gap_1()
        .items_center()
        .child(marked_icon(selector, id, environment, state, cx))
        .child(
            div()
                .debug_selector(|| "tab-title".to_string())
                .flex_shrink_0()
                .max_w(px(TAB_TITLE_WIDTH))
                .truncate()
                .child(title),
        )
        .child(
            div()
                .debug_selector(|| "tab-connection-name".to_string())
                .min_w_0()
                .max_w(px(TAB_CONNECTION_WIDTH))
                .truncate()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(connection_name),
        )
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

/// Which connection a dialog is about: its mark, name, environment and database.
pub fn connection_heading(connection: &ConnectionSummary, cx: &App) -> Div {
    let database = database_of(connection);
    let environment = connection.settings.environment.as_ref();
    h_flex()
        .debug_selector(|| "connection-heading".to_string())
        .gap_2()
        .items_center()
        .text_sm()
        .min_w_0()
        .child(marked_icon(
            "heading-connection",
            connection.id.0,
            environment,
            connection.state,
            cx,
        ))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::BOLD)
                .child(SharedString::from(connection.settings.name.clone())),
        )
        .children(environment.map(|environment| environment_name(environment, cx)))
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

    use gpui::{TestAppContext, rgb};
    use gpui_component::ThemeMode;

    use super::*;
    use crate::contrast::{AA, ratio as contrast};

    fn color_of(color: EnvironmentColor, mode: ThemeMode) -> Hsla {
        rgb(colors::environment_hex(color, mode.is_dark())).into()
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
                    colors::pinned_background(cx),
                ];
                for surface in surfaces {
                    for shown in COLORS {
                        let ratio = contrast(color_of(shown, mode), surface);
                        assert!(ratio >= AA, "{shown:?} {mode:?}: {ratio}");
                    }
                }
            });
        }
    }

    #[gpui::test]
    fn the_icon_is_muted_without_an_environment_and_dimmed_unless_connected(
        cx: &mut TestAppContext,
    ) {
        cx.update(crate::init);
        cx.update(|cx| {
            let muted = cx.theme().muted_foreground;
            let red = color(EnvironmentColor::Red, cx);
            let production = Some(&Environment::Production);
            for (environment, base) in [(None, muted), (production, red)] {
                let connected = icon_color(environment, ConnectionState::Connected, cx);
                assert_eq!(connected, base);
                for state in [ConnectionState::Disconnected, ConnectionState::Connecting] {
                    let dimmed = icon_color(environment, state, cx);
                    assert_eq!(dimmed, base.opacity(NOT_CONNECTED));
                }
            }
        });
    }

    #[test]
    fn the_built_in_environments_have_their_names_and_colors() {
        let built_in = [
            (
                Environment::Development,
                "development",
                EnvironmentColor::Blue,
            ),
            (Environment::Staging, "staging", EnvironmentColor::Green),
            (Environment::Production, "production", EnvironmentColor::Red),
        ];
        for language in ["en", "pt-BR"] {
            for (environment, shown, color) in &built_in {
                let key = format!("environment.{shown}");
                assert_eq!(rust_i18n::t!(&key, locale = language), *shown);
                assert_eq!(environment.color(), *color);
            }
        }
    }
}
