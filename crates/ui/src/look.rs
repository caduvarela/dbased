//! How dense the interface is and how strongly values are colored (docs/PROJECT.md 32.1,
//! 32.2): the one table of sizes every view reads.

use gpui::{App, Global, Pixels, Rems, px, rems};

/// The room a row keeps around its text, whatever the font size.
const ROOM_AROUND_TEXT: Pixels = px(6.0);
/// Table and interface text, as a share of the root font size.
const SMALL_TEXT: f32 = 0.875;
/// What every tree row, the pinned ones too, leaves free at its right: clear of the scrollbar.
pub const TREE_END_MARGIN: Pixels = px(16.0);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Density {
    #[default]
    Compact,
    Comfortable,
}

impl Density {
    pub const ALL: [Self; 2] = [Self::Compact, Self::Comfortable];

    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => crate::i18n::text("settings.density_compact"),
            Self::Comfortable => crate::i18n::text("settings.density_comfortable"),
        }
    }

    /// The value stored in the config file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Comfortable => "comfortable",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|density| density.name() == name)
    }

    pub const fn sizes(self) -> Sizes {
        match self {
            Self::Compact => COMPACT,
            Self::Comfortable => COMFORTABLE,
        }
    }
}

/// How strongly grid values take the color of their type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ValueColors {
    Off,
    #[default]
    Soft,
    Vivid,
}

impl ValueColors {
    pub const ALL: [Self; 3] = [Self::Off, Self::Soft, Self::Vivid];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => crate::i18n::text("settings.value_colors_off"),
            Self::Soft => crate::i18n::text("settings.value_colors_soft"),
            Self::Vivid => crate::i18n::text("settings.value_colors_vivid"),
        }
    }

    /// The value stored in the config file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Soft => "soft",
            Self::Vivid => "vivid",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|colors| colors.name() == name)
    }
}

/// The heights of one density. Tab bars are not here: the dock draws them two root font
/// sizes high, which `text_scale` makes 30 px when compact and 32 px when comfortable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sizes {
    /// Laid over the interface size: 14 px text becomes 13 px when compact.
    pub text_scale: f32,
    grid_row: Pixels,
    pub grid_header: Pixels,
    tree_row: Pixels,
    /// The tree's text, as a share of the root font size.
    pub tree_text: Rems,
    pub history_row: Pixels,
    pub suggestion_row: Pixels,
    pub toolbar: Pixels,
    /// A panel's line of small text.
    pub strip: Pixels,
    pub status_bar: Pixels,
}

const COMPACT: Sizes = Sizes {
    text_scale: 13.0 / 14.0,
    grid_row: px(24.0),
    grid_header: px(26.0),
    tree_row: px(24.0),
    tree_text: rems(SMALL_TEXT),
    history_row: px(24.0),
    suggestion_row: px(24.0),
    toolbar: px(32.0),
    strip: px(24.0),
    status_bar: px(24.0),
};

const COMFORTABLE: Sizes = Sizes {
    text_scale: 1.0,
    grid_row: px(32.0),
    grid_header: px(32.0),
    tree_row: px(30.0),
    tree_text: rems(1.0),
    history_row: px(28.0),
    suggestion_row: px(24.0),
    toolbar: px(36.0),
    strip: px(26.0),
    status_bar: px(24.0),
};

impl Sizes {
    /// A grid row for a root font of `rem`.
    pub fn grid_row(&self, rem: Pixels) -> Pixels {
        self.grid_row.max(rem * SMALL_TEXT + ROOM_AROUND_TEXT)
    }

    /// A tree row for a root font of `rem`.
    pub fn tree_row(&self, rem: Pixels) -> Pixels {
        self.tree_row
            .max(self.tree_text.to_pixels(rem) + ROOM_AROUND_TEXT)
    }
}

/// What the settings say about the look, as the views need it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Look {
    pub density: Density,
    pub value_colors: ValueColors,
}

// @NOTE: kept by the toolkit like its theme, so that every view reads it while drawing.
impl Global for Look {}

pub fn current(cx: &App) -> Look {
    cx.try_global::<Look>().copied().unwrap_or_default()
}

pub fn sizes(cx: &App) -> Sizes {
    current(cx).density.sizes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_never_shorter_than_its_text_and_six_pixels() {
        let sizes = Density::Compact.sizes();

        assert_eq!(sizes.grid_row(px(16.0)), px(24.0));
        assert_eq!(sizes.grid_row(px(40.0)), px(41.0));
        assert_eq!(sizes.tree_row(px(40.0)), px(41.0));
    }

    #[test]
    fn each_choice_is_found_by_the_name_it_is_saved_as() {
        for density in Density::ALL {
            assert_eq!(Density::from_name(density.name()), Some(density));
        }
        for colors in ValueColors::ALL {
            assert_eq!(ValueColors::from_name(colors.name()), Some(colors));
        }
    }
}
