//! The Ayu Dark and Ayu Light themes (docs/PROJECT.md 6.4) and the choice between them,
//! kept across runs.

use std::path::{Path, PathBuf};

use etcetera::BaseStrategy as _;
use gpui::{App, WindowAppearance};
use gpui_component::{Theme, ThemeMode, ThemeRegistry};

const AYU: &str = include_str!("../themes/ayu.json");
const NAMES: [&str; 2] = ["Ayu Light", "Ayu Dark"];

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
    });
    show(ThemeMode::Dark, cx);
}

pub fn show(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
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
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::System => "System",
        }
    }

    pub fn mode(self, system: WindowAppearance) -> ThemeMode {
        match self {
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
            Self::System => system.into(),
        }
    }

    fn file_name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }
}

// @TODO: move into config.toml once the contract carries settings (docs/PROJECT.md 5.2).
#[derive(Debug, Clone)]
pub struct ThemeChoiceFile(PathBuf);

impl ThemeChoiceFile {
    pub fn in_config_dir() -> Option<Self> {
        let strategy = etcetera::choose_base_strategy().ok()?;
        Some(Self::at(
            &strategy.config_dir().join("dbased").join("theme"),
        ))
    }

    pub fn at(path: &Path) -> Self {
        Self(path.to_path_buf())
    }

    pub fn load(&self) -> Option<ThemeChoice> {
        let saved = std::fs::read_to_string(&self.0).ok()?;
        ThemeChoice::ALL
            .into_iter()
            .find(|choice| choice.file_name() == saved.trim())
    }

    pub fn save(&self, choice: ThemeChoice) -> std::io::Result<()> {
        if let Some(directory) = self.0.parent() {
            std::fs::create_dir_all(directory)?;
        }
        std::fs::write(&self.0, choice.file_name())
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

    #[test]
    fn the_choice_survives_a_reload() {
        let directory = std::env::temp_dir().join(format!("dbased-theme-{}", std::process::id()));
        let file = ThemeChoiceFile::at(&directory.join("dbased").join("theme"));
        assert_eq!(file.load(), None);

        for choice in ThemeChoice::ALL {
            file.save(choice).unwrap();
            assert_eq!(file.load(), Some(choice));
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn only_the_system_choice_follows_the_os() {
        let os = WindowAppearance::Light;

        assert_eq!(ThemeChoice::System.mode(os), ThemeMode::Light);
        assert_eq!(ThemeChoice::Dark.mode(os), ThemeMode::Dark);
        assert_eq!(ThemeChoice::default(), ThemeChoice::Dark);
    }
}
