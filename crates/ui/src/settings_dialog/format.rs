//! The two choices of "Format SQL" and what they give (docs/PROJECT.md 33.6).

use dbased_sql::{Dialect, Indentation, format_sql_with};
use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _,
    div,
};
use gpui_component::{ActiveTheme as _, v_flex};

use super::{SettingsDialog, row};
use crate::settings::{
    Setting, Settings,
    format::{FormatPreference, KEYWORD_CASES, LAYOUTS, keywords_label, layout_label},
};

// @NOTE: short enough to leave the dialog calm, with a join and a condition that show where
// the two styles differ.
const EXAMPLE: &str = "select id, total from orders as o \
                       left join customers as c on c.id = o.customer_id \
                       where total > 100 and active order by total desc";
// @NOTE: the lines of the longest example, so the rows below do not move with the choice.
const EXAMPLE_LINES: f32 = 6.0;
const LINE_HEIGHT_REMS: f32 = 1.125;

impl SettingsDialog {
    pub(super) fn format_rows(
        &self,
        settings: Settings,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let layouts = LAYOUTS.map(|layout| (layout, layout_label(layout)));
        let style = self.choices(
            "settings-format-style",
            &layouts,
            settings.format.layout,
            Setting::FormatStyle,
            cx,
        );
        let cases = KEYWORD_CASES.map(|case| (case, keywords_label(case)));
        let keywords = self.choices(
            "settings-format-keywords",
            &cases,
            settings.format.keywords,
            Setting::FormatKeywords,
            cx,
        );
        let lines = example(settings.format, settings.tab_size);
        let preview = v_flex()
            .debug_selector(|| "settings-format-example".to_string())
            .px_3()
            .py_2()
            .h(gpui::rems(EXAMPLE_LINES * LINE_HEIGHT_REMS + 1.0))
            .overflow_hidden()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .font_family(cx.theme().mono_font_family.clone())
            .text_xs()
            .line_height(gpui::rems(LINE_HEIGHT_REMS))
            .text_color(cx.theme().muted_foreground)
            .children(lines.lines().map(|line| {
                div()
                    .whitespace_nowrap()
                    .child(SharedString::from(line.to_string()))
            }));
        v_flex()
            .gap_3()
            .child(row(crate::i18n::text("settings.format_style"), style))
            .child(row(crate::i18n::text("settings.format_keywords"), keywords))
            .child(preview)
    }
}

fn example(preference: FormatPreference, tab_size: u8) -> String {
    let style = preference.style(Indentation::Spaces(tab_size));
    // @NOTE: the sample is fixed and understood; were it not, it shows as written.
    format_sql_with(EXAMPLE, Dialect::Postgres, style).unwrap_or_else(|_| EXAMPLE.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::format::{KEYWORD_CASES, LAYOUTS};

    #[test]
    fn every_choice_gives_an_example_that_fits_its_box() {
        for layout in LAYOUTS {
            for keywords in KEYWORD_CASES {
                let text = example(FormatPreference { layout, keywords }, 8);
                let lines = text.lines().count();
                assert!(
                    lines > 1 && lines as f32 <= EXAMPLE_LINES,
                    "{layout:?} {keywords:?}\n{text}"
                );
            }
        }
    }
}
