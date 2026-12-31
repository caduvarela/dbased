use gpui::{Hsla, TestAppContext};
use gpui_component::ThemeMode;

use super::*;
use crate::contrast::{AA, ratio};

const KINDS: [ValueKind; 3] = [ValueKind::Number, ValueKind::DateTime, ValueKind::Boolean];

/// Every text and background that meet, under the theme in effect.
fn pairs(cx: &App) -> Vec<(String, Hsla, Hsla)> {
    let theme = cx.theme();
    let palette = Palette::of(cx);
    let mut pairs = Vec::new();
    let mut add = |name: String, text: Hsla, surfaces: &[(&str, Hsla)]| {
        for (surface_name, surface) in surfaces {
            pairs.push((format!("{name} on {surface_name}"), text, *surface));
        }
    };

    // @NOTE: a selected cell or row is a see-through wash over the color of its stripe.
    let cells = [
        ("a row", theme.table),
        ("a striped row", theme.table_even),
        ("a hovered row", theme.table_hover),
        ("a selected row", theme.table.blend(theme.table_active)),
        (
            "a selected striped row",
            theme.table_even.blend(theme.table_active),
        ),
    ];
    add("text".into(), theme.foreground, &cells);
    add("NULL".into(), theme.muted_foreground, &cells);
    for kind in KINDS {
        for colors in [ValueColors::Soft, ValueColors::Vivid] {
            if let Some(color) = palette.value(kind, colors) {
                add(format!("{kind:?} {colors:?}"), color, &cells);
            }
        }
    }

    let head = [
        ("the header", theme.table_head),
        (
            "a selected header",
            theme.table_head.blend(theme.table_active),
        ),
    ];
    add("header name".into(), theme.table_head_foreground, &head);
    add("header icon".into(), theme.muted_foreground, &head);
    add("key icon".into(), palette.key(), &head);

    let tree = [
        ("the tree", theme.sidebar),
        ("a hovered tree row", theme.list_hover),
        (
            "a selected tree row",
            theme.sidebar.blend(theme.list_active),
        ),
    ];
    add("tree text".into(), theme.foreground, &tree);
    add("tree detail".into(), theme.muted_foreground, &tree);
    add("folder icon".into(), palette.folder(), &tree);
    add("table icon".into(), palette.table(), &tree);
    add("view icon".into(), palette.view(), &tree);

    add(
        "run icon".into(),
        palette.run(),
        &[("the toolbar", theme.title_bar)],
    );
    pairs
}

#[gpui::test]
fn every_text_passes_wcag_aa_on_its_background_in_both_themes(cx: &mut TestAppContext) {
    cx.update(crate::init);
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        cx.update(|cx| crate::theme::show(mode, cx));
        let failures: Vec<String> = cx.update(|cx| {
            pairs(cx)
                .into_iter()
                .map(|(name, text, surface)| (name, ratio(text, surface)))
                .filter(|(_, ratio)| *ratio < AA)
                .map(|(name, ratio)| format!("{name}: {ratio:.2}"))
                .collect()
        });
        assert!(failures.is_empty(), "{mode:?}: {failures:#?}");
    }
}

#[gpui::test]
fn a_soft_value_sits_between_its_type_color_and_the_text(cx: &mut TestAppContext) {
    cx.update(crate::init);
    cx.update(|cx| {
        let palette = Palette::of(cx);
        let of = |colors| palette.value(ValueKind::Number, colors);

        assert_eq!(of(ValueColors::Off), None);
        assert_eq!(of(ValueColors::Vivid), Some(palette.yellow));
        let soft = of(ValueColors::Soft).map(|soft| soft.to_rgb().r);
        let (vivid, text) = (palette.yellow.to_rgb().r, palette.text.to_rgb().r);
        assert!(soft.is_some_and(|soft| soft > vivid.min(text) && soft < vivid.max(text)));
        assert_eq!(palette.value(ValueKind::Text, ValueColors::Vivid), None);
    });
}

#[gpui::test]
fn a_light_theme_keeps_more_of_the_type_color_when_soft(cx: &mut TestAppContext) {
    cx.update(crate::init);
    for (mode, share) in [(ThemeMode::Dark, 0.5), (ThemeMode::Light, 0.75)] {
        cx.update(|cx| crate::theme::show(mode, cx));
        cx.update(|cx| {
            let palette = Palette::of(cx);
            for kind in KINDS {
                let channels = |colors| {
                    let color = palette.value(kind, colors).map(|color| color.to_rgb());
                    color.map(|color| [color.r, color.g, color.b])
                };
                let (soft, vivid) = (channels(ValueColors::Soft), channels(ValueColors::Vivid));
                let (soft, vivid) = (soft.expect("colored"), vivid.expect("colored"));
                let text = palette.text.to_rgb();
                for (index, text) in [text.r, text.g, text.b].into_iter().enumerate() {
                    let expected = vivid[index] * share + text * (1.0 - share);
                    let off = (soft[index] - expected).abs();
                    assert!(off < 0.01, "{kind:?} {mode:?}: {soft:?}");
                }
            }
        });
    }
}
