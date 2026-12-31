//! The Ayu Dark and Ayu Light themes (docs/PROJECT.md 6.4), the choice between them and the
//! text sizes laid over them.

use std::time::Duration;

use gpui::{App, WindowAppearance, px};
use gpui_base::input::CursorBlink;
use gpui_component::{Theme, ThemeMode, ThemeRegistry};

use crate::{look::Look, settings::Settings};

const AYU: &str = include_str!("../themes/ayu.json");
const NAMES: [&str; 2] = ["Ayu Light", "Ayu Dark"];

// @NOTE: every blink draws a whole frame, so the caret stops after a while without typing or
// moving, as desktops do, and an idle app draws nothing.
const CARET_BLINKS_FOR: Duration = Duration::from_secs(10);

/// Registers both Ayu themes and shows the dark one.
pub fn install(cx: &mut App) {
    if let Err(error) = ThemeRegistry::global_mut(cx).load_themes_from_str(AYU) {
        eprintln!("failed to load the Ayu themes: {error}");
        return;
    }
    let configs = NAMES.map(|name| ThemeRegistry::global(cx).themes().get(name).cloned());
    Theme::update(cx, |theme| {
        for config in configs.iter().flatten() {
            theme.apply_config(config);
        }
        theme.cursor_blink = CursorBlink::default().with_idle_timeout(CARET_BLINKS_FOR);
        // @NOTE: the library's outer band leaves a dark gap inside and is cut by scroll
        // areas and dialog bodies. Off, a bordered control tints its own border.
        theme.focus_ring = false;
    });
    show(ThemeMode::Dark, cx);
}

pub fn show(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
}

/// Shows the theme and text sizes of `settings`; `system` is what the OS reports.
pub fn apply(settings: Settings, system: WindowAppearance, cx: &mut App) {
    let look = Look {
        density: settings.density,
        value_colors: settings.value_colors,
    };
    cx.set_global(look);
    show(settings.theme.mode(system), cx);
    // @NOTE: changing the mode reloads the theme file, so sizes go on top afterwards.
    Theme::update(cx, |theme| {
        let interface_size = settings.interface_size.font_size();
        theme.font_size = px(interface_size * look.density.sizes().text_scale);
        theme.mono_font_size = px(f32::from(settings.editor_font_size));
    });
    cx.refresh_windows();
}

/// Only the editor text size, without loading the theme again: a held zoom key repeats fast.
pub fn apply_editor_font(size: u16, cx: &mut App) {
    Theme::update(cx, |theme| theme.mono_font_size = px(f32::from(size)));
    cx.refresh_windows();
}

/// What the user picked. `System` follows the appearance the OS reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    Light,
    #[default]
    Dark,
    System,
}

impl ThemeChoice {
    pub const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::System];

    pub fn label(self) -> &'static str {
        match self {
            Self::Light => crate::i18n::text("settings.theme_light"),
            Self::Dark => crate::i18n::text("settings.theme_dark"),
            Self::System => crate::i18n::text("settings.theme_system"),
        }
    }

    pub fn mode(self, system: WindowAppearance) -> ThemeMode {
        match self {
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
            Self::System => system.into(),
        }
    }

    /// The value stored in the config file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.name() == name)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use gpui::TestAppContext;
    use gpui_component::ActiveTheme as _;

    use super::*;

    #[gpui::test]
    fn both_ayu_themes_are_installed_and_switch(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            install(cx);
            assert_eq!(cx.theme().theme_name(), "Ayu Dark");

            show(ThemeMode::Light, cx);

            assert_eq!(cx.theme().theme_name(), "Ayu Light");
        });
    }

    // @NOTE: the toolkit ignores a color it does not know and falls back to another in silence.
    #[test]
    fn every_color_of_the_themes_is_known_to_the_toolkit() {
        let written: serde_json::Value = serde_json::from_str(AYU).unwrap();
        let read: gpui_component::ThemeSet = serde_json::from_str(AYU).unwrap();
        let read = serde_json::to_value(read).unwrap();

        for (index, theme) in written["themes"].as_array().unwrap().iter().enumerate() {
            for (key, color) in theme["colors"].as_object().unwrap() {
                assert_eq!(&read["themes"][index]["colors"][key], color, "{key}");
            }
        }
    }

    #[test]
    fn only_the_system_choice_follows_the_os() {
        let os = WindowAppearance::Light;

        assert_eq!(ThemeChoice::System.mode(os), ThemeMode::Light);
        assert_eq!(ThemeChoice::Dark.mode(os), ThemeMode::Dark);
        assert_eq!(ThemeChoice::default(), ThemeChoice::Dark);
    }
}
