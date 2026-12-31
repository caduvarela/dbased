//! The contrast of WCAG 2, for the tests of the colors.

use gpui::{Hsla, Rgba};

/// The least a text may have over its background at level AA.
pub const AA: f32 = 4.5;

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

pub fn ratio(one: Hsla, other: Hsla) -> f32 {
    let (one, other) = (luminance(one.to_rgb()), luminance(other.to_rgb()));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}
