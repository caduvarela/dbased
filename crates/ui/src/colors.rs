//! The colors that carry a meaning (docs/PROJECT.md 32.2), in one place: what a value or an
//! object is, a key, and running. Yellow stays the accent of the theme.

use gpui::{App, Hsla, Rgba, rgb};
use gpui_component::{ActiveTheme as _, Theme};

use crate::{look::ValueColors, state::ValueKind};

/// How much of its type's color a soft value takes; the rest is the text color.
const SOFT_SHARE: f32 = 0.5;

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    yellow: Hsla,
    green: Hsla,
    teal: Hsla,
    blue: Hsla,
    purple: Hsla,
    text: Hsla,
}

/// The hues of one Ayu theme, each readable as text on all of its surfaces.
struct Hues {
    yellow: u32,
    green: u32,
    teal: u32,
    blue: u32,
    purple: u32,
}

const AYU_DARK: Hues = Hues {
    yellow: 0xE6B450,
    green: 0xAAD94C,
    teal: 0x95E6CB,
    blue: 0x59C2FF,
    purple: 0xD2A6FF,
};

const AYU_LIGHT: Hues = Hues {
    yellow: 0x7A5700,
    green: 0x4A6A00,
    teal: 0x00695C,
    blue: 0x1A5FA8,
    purple: 0x7A3FB5,
};

impl Palette {
    /// Read once for a frame or a list, not once for a cell.
    pub fn of(cx: &App) -> Self {
        let theme = cx.theme();
        match theme.theme_name().as_ref() {
            "Ayu Dark" => Self::ayu(&AYU_DARK, theme),
            "Ayu Light" => Self::ayu(&AYU_LIGHT, theme),
            _ => Self {
                yellow: theme.yellow,
                green: theme.green,
                teal: theme.cyan,
                blue: theme.blue,
                purple: theme.magenta,
                text: theme.foreground,
            },
        }
    }

    fn ayu(hues: &Hues, theme: &Theme) -> Self {
        Self {
            yellow: rgb(hues.yellow).into(),
            green: rgb(hues.green).into(),
            teal: rgb(hues.teal).into(),
            blue: rgb(hues.blue).into(),
            purple: rgb(hues.purple).into(),
            text: theme.foreground,
        }
    }

    /// The color of a value of `kind`, or none when it reads as plain text.
    pub fn value(&self, kind: ValueKind, colors: ValueColors) -> Option<Hsla> {
        let hue = match kind {
            ValueKind::Number => self.yellow,
            ValueKind::DateTime => self.teal,
            ValueKind::Boolean => self.purple,
            ValueKind::Text | ValueKind::Json | ValueKind::Other => return None,
        };
        match colors {
            ValueColors::Off => None,
            ValueColors::Soft => Some(mix(hue, self.text, SOFT_SHARE)),
            ValueColors::Vivid => Some(hue),
        }
    }

    pub fn folder(&self) -> Hsla {
        self.yellow
    }

    pub fn table(&self) -> Hsla {
        self.blue
    }

    pub fn view(&self) -> Hsla {
        self.purple
    }

    /// The icon of a column that identifies a row.
    pub fn key(&self) -> Hsla {
        self.yellow
    }

    pub fn run(&self) -> Hsla {
        self.green
    }
}

// @NOTE: mixed as sRGB; around the hue circle two colors would pass through a third one.
fn mix(color: Hsla, other: Hsla, share: f32) -> Hsla {
    let (color, other) = (color.to_rgb(), other.to_rgb());
    let channel = |one: f32, two: f32| one * share + two * (1.0 - share);
    Rgba {
        r: channel(color.r, other.r),
        g: channel(color.g, other.g),
        b: channel(color.b, other.b),
        a: 1.0,
    }
    .into()
}

#[cfg(test)]
mod tests;
