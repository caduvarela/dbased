//! The `[appearance]` table of `<config dir>/dbased/config.toml`. The file is shared with the
//! Core's connection list and edited by hand, so only the changed key is rewritten and
//! everything else, comments included, is kept.

use std::{
    io,
    path::{Path, PathBuf},
};

use etcetera::BaseStrategy as _;
use toml_edit::{DocumentMut, Item, Table, Value, value};

use super::{InterfaceSize, Language, Setting, Settings, clamp_editor_font_size};
use crate::theme::ThemeChoice;

const FILE_NAME: &str = "config.toml";
/// Where earlier versions kept the theme choice.
const LEGACY_THEME_FILE: &str = "theme";
const APPEARANCE: &str = "appearance";
const GENERAL: &str = "general";
const LANGUAGE: &str = "language";
const THEME: &str = "theme";
const EDITOR_FONT_SIZE: &str = "editor_font_size";
const INTERFACE_SIZE: &str = "interface_size";

#[derive(Debug)]
pub enum SettingsError {
    /// The file is not valid TOML, so it is left exactly as it is.
    Invalid(String),
    Io(io::Error),
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(reason) => {
                formatter.write_str(&tr!("settings.invalid_file", reason = reason))
            }
            Self::Io(error) => write!(formatter, "{error}"),
        }
    }
}

/// What was read, and why it may be incomplete.
pub struct Loaded {
    pub settings: Settings,
    pub problem: Option<SettingsError>,
}

/// The config directory is injected, so tests never touch the user's.
#[derive(Debug, Clone)]
pub struct SettingsStore {
    directory: PathBuf,
}

impl SettingsStore {
    pub fn in_config_dir() -> Option<Self> {
        let strategy = etcetera::choose_base_strategy().ok()?;
        Some(Self::at(&strategy.config_dir().join("dbased")))
    }

    pub fn at(directory: &Path) -> Self {
        Self {
            directory: directory.to_path_buf(),
        }
    }

    /// Never fails: a missing, unreadable or unknown value is its default.
    pub fn load(&self) -> Loaded {
        // @NOTE: read first: the Core moves it into the config at startup, and reading it
        // second could find it gone and the config not yet read.
        let legacy = self.legacy_theme();
        let (document, problem) = match self.read() {
            Ok(document) => (document, None),
            Err(error) => (DocumentMut::new(), Some(error)),
        };
        let mut settings = settings_in(&document);
        let has_theme = appearance(&document, THEME).is_some();
        if let Some(theme) = legacy.filter(|_| !has_theme) {
            settings.theme = theme;
            if problem.is_none() {
                self.migrate(theme);
            }
        }
        Loaded { settings, problem }
    }

    pub fn save(&self, setting: Setting) -> Result<(), SettingsError> {
        let mut document = self.read()?;
        let (section, key, new_value) = entry(setting);
        let table = document
            .entry(section)
            .or_insert_with(|| Item::Table(Table::new()))
            .as_table_like_mut()
            .ok_or_else(|| {
                SettingsError::Invalid(tr!("settings.not_a_table", section = section))
            })?;
        match table.get_mut(key).and_then(Item::as_value_mut) {
            Some(old) => {
                let decor = old.decor().clone();
                *old = new_value;
                *old.decor_mut() = decor;
            }
            None => {
                table.insert(key, value(new_value));
            }
        }
        self.write(&document.to_string())
    }

    fn path(&self) -> PathBuf {
        self.directory.join(FILE_NAME)
    }

    fn read(&self) -> Result<DocumentMut, SettingsError> {
        let text = match std::fs::read_to_string(self.path()) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(SettingsError::Io(error)),
        };
        text.parse::<DocumentMut>()
            .map_err(|error| SettingsError::Invalid(error.to_string().trim().to_string()))
    }

    // @NOTE: its own temporary name, so it never collides with the Core writing the same file.
    fn write(&self, text: &str) -> Result<(), SettingsError> {
        std::fs::create_dir_all(&self.directory).map_err(SettingsError::Io)?;
        let temporary = self.directory.join(format!("{FILE_NAME}.settings-tmp"));
        std::fs::write(&temporary, text).map_err(SettingsError::Io)?;
        std::fs::rename(&temporary, self.path()).map_err(|error| {
            std::fs::remove_file(&temporary).ok();
            SettingsError::Io(error)
        })
    }

    fn legacy_theme(&self) -> Option<ThemeChoice> {
        let saved = std::fs::read_to_string(self.directory.join(LEGACY_THEME_FILE)).ok()?;
        ThemeChoice::from_name(saved.trim())
    }

    // @NOTE: the old file goes only once the choice is safe in the new one.
    fn migrate(&self, theme: ThemeChoice) {
        if self.save(Setting::Theme(theme)).is_ok() {
            std::fs::remove_file(self.directory.join(LEGACY_THEME_FILE)).ok();
        }
    }
}

/// The table, key and value a setting is written as.
fn entry(setting: Setting) -> (&'static str, &'static str, Value) {
    match setting {
        Setting::Language(language) => (GENERAL, LANGUAGE, language.name().into()),
        Setting::Theme(theme) => (APPEARANCE, THEME, theme.name().into()),
        Setting::EditorFontSize(size) => (APPEARANCE, EDITOR_FONT_SIZE, i64::from(size).into()),
        Setting::InterfaceSize(size) => (APPEARANCE, INTERFACE_SIZE, size.name().into()),
    }
}

fn appearance<'a>(document: &'a DocumentMut, key: &str) -> Option<&'a Item> {
    document.get(APPEARANCE)?.as_table_like()?.get(key)
}

fn settings_in(document: &DocumentMut) -> Settings {
    let defaults = Settings::default();
    let theme = appearance(document, THEME)
        .and_then(Item::as_str)
        .and_then(ThemeChoice::from_name);
    let editor_font_size = appearance(document, EDITOR_FONT_SIZE)
        .and_then(Item::as_integer)
        .and_then(|size| u16::try_from(size).ok())
        .map(clamp_editor_font_size);
    let interface_size = appearance(document, INTERFACE_SIZE)
        .and_then(Item::as_str)
        .and_then(|name| {
            InterfaceSize::ALL
                .into_iter()
                .find(|size| size.name() == name)
        });
    let language = document
        .get(GENERAL)
        .and_then(Item::as_table_like)
        .and_then(|general| general.get(LANGUAGE))
        .and_then(Item::as_str)
        .and_then(|name| {
            Language::ALL
                .into_iter()
                .find(|language| language.name() == name)
        });
    Settings {
        language: language.unwrap_or(defaults.language),
        theme: theme.unwrap_or(defaults.theme),
        editor_font_size: editor_font_size.unwrap_or(defaults.editor_font_size),
        interface_size: interface_size.unwrap_or(defaults.interface_size),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn store_with(config: &str) -> (tempfile::TempDir, SettingsStore) {
        let directory = tempfile::tempdir().unwrap();
        let store = SettingsStore::at(directory.path());
        std::fs::write(store.path(), config).unwrap();
        (directory, store)
    }

    fn text(store: &SettingsStore) -> String {
        std::fs::read_to_string(store.path()).unwrap()
    }

    #[test]
    fn a_missing_file_gives_the_defaults_and_is_not_created() {
        let directory = tempfile::tempdir().unwrap();
        let store = SettingsStore::at(directory.path());

        let loaded = store.load();

        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.problem.is_none());
        assert!(!store.path().exists());
    }

    #[test]
    fn every_setting_survives_a_reload() {
        let (_directory, store) = store_with("");
        let changes = [
            Setting::Theme(ThemeChoice::System),
            Setting::EditorFontSize(18),
            Setting::InterfaceSize(InterfaceSize::Large),
        ];
        let mut expected = Settings::default();
        for change in changes {
            store.save(change).unwrap();
            expected.apply(change);
        }

        assert_eq!(store.load().settings, expected);
    }

    #[test]
    fn a_save_keeps_comments_unknown_keys_and_the_connections() {
        let (_directory, store) = store_with(
            "# mine\n[appearance]\ntheme = \"dark\" # night\nfuture = 1\n\n\
             [[connections]]\nid = 1\n",
        );

        store.save(Setting::Theme(ThemeChoice::Light)).unwrap();

        assert_eq!(
            text(&store),
            "# mine\n[appearance]\ntheme = \"light\" # night\nfuture = 1\n\n\
             [[connections]]\nid = 1\n"
        );
    }

    // @NOTE: older Windows editors save both.
    #[test]
    fn a_byte_order_mark_and_windows_line_breaks_are_read_and_saved_over() {
        let (_directory, store) = store_with("\u{feff}[appearance]\r\ntheme = \"light\"\r\n");

        assert!(store.load().problem.is_none());
        assert_eq!(store.load().settings.theme, ThemeChoice::Light);
        store.save(Setting::Theme(ThemeChoice::System)).unwrap();

        assert_eq!(store.load().settings.theme, ThemeChoice::System);
    }

    #[test]
    fn an_unknown_value_is_the_default_and_stays_in_the_file() {
        let config = "[appearance]\ntheme = \"solarized\"\neditor_font_size = 900\n";
        let (_directory, store) = store_with(config);

        let loaded = store.load();

        assert_eq!(loaded.settings.theme, ThemeChoice::Dark);
        assert_eq!(loaded.settings.editor_font_size, 24);
        assert!(loaded.problem.is_none());
        assert_eq!(text(&store), config);
    }

    #[test]
    fn an_invalid_file_is_reported_and_never_overwritten() {
        let config = "[appearance\ntheme = ";
        let (_directory, store) = store_with(config);

        assert!(matches!(
            store.load().problem,
            Some(SettingsError::Invalid(_))
        ));
        assert!(store.save(Setting::Theme(ThemeChoice::Light)).is_err());
        assert_eq!(text(&store), config);
    }

    #[test]
    fn the_old_theme_file_moves_into_the_config() {
        let (directory, store) = store_with("# kept\n");
        let legacy = directory.path().join(LEGACY_THEME_FILE);
        std::fs::write(&legacy, "light").unwrap();

        assert_eq!(store.load().settings.theme, ThemeChoice::Light);

        assert!(!legacy.exists());
        assert!(text(&store).contains("theme = \"light\""));
    }

    #[test]
    fn the_old_theme_file_stays_while_the_config_is_invalid() {
        let (directory, store) = store_with("[");
        let legacy = directory.path().join(LEGACY_THEME_FILE);
        std::fs::write(&legacy, "system").unwrap();

        assert_eq!(store.load().settings.theme, ThemeChoice::System);
        assert!(legacy.exists());
    }
}
