//! The user's preferences (docs/PROJECT.md 5.2): a handful of values, each applied at once
//! and written to the config file as it changes.

mod store;

pub use store::SettingsStore;

use crate::theme::ThemeChoice;

pub const EDITOR_FONT_SIZES: std::ops::RangeInclusive<u16> = 10..=24;
const DEFAULT_EDITOR_FONT_SIZE: u16 = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub editor_font_size: u16,
    pub interface_size: InterfaceSize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            editor_font_size: DEFAULT_EDITOR_FONT_SIZE,
            interface_size: InterfaceSize::default(),
        }
    }
}

/// One changed value, the unit that is applied and saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Theme(ThemeChoice),
    EditorFontSize(u16),
    InterfaceSize(InterfaceSize),
}

impl Settings {
    pub fn apply(&mut self, setting: Setting) {
        match setting {
            Setting::Theme(theme) => self.theme = theme,
            Setting::EditorFontSize(size) => self.editor_font_size = clamp_editor_font_size(size),
            Setting::InterfaceSize(size) => self.interface_size = size,
        }
    }
}

fn clamp_editor_font_size(size: u16) -> u16 {
    size.clamp(*EDITOR_FONT_SIZES.start(), *EDITOR_FONT_SIZES.end())
}

/// The size of the interface text, which the spacing in rems follows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum InterfaceSize {
    Small,
    #[default]
    Default,
    Large,
}

impl InterfaceSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Default, Self::Large];

    pub fn font_size(self) -> f32 {
        match self {
            Self::Small => 14.0,
            Self::Default => 16.0,
            Self::Large => 18.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "Small",
            Self::Default => "Default",
            Self::Large => "Large",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Default => "default",
            Self::Large => "large",
        }
    }
}
