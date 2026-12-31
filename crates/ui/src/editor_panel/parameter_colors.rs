//! The color of the `:name` parameters in the text (docs/PROJECT.md Part 29).

use std::time::Duration;

use dbased_sql::{Dialect, named_markers};
use gpui::{App, Context, HighlightStyle, Task};
use gpui_base::input::HighlightStyleResolver as _;
use gpui_component::{
    ActiveTheme as _,
    input::{TextDecoration, TextDecorationCollection},
};

use super::EditorPanel;

/// Longer texts are looked at once the typing pauses.
const AT_ONCE_BYTES: usize = 256 * 1024;
const PAUSE: Duration = Duration::from_millis(150);

#[derive(Default)]
pub(super) struct ParameterColors {
    marks: Option<TextDecorationCollection>,
    /// What the marks are made with, once any wait is over.
    made_for: Option<(Dialect, HighlightStyle)>,
    waiting: Option<Task<()>>,
}

impl EditorPanel {
    /// To be called when the text changed.
    // @NOTE: marks rather than rules of the grammar, which knows no `:name`: a rule about what
    // follows a colon makes every draw walk all the statements of the text.
    pub(super) fn color_parameters(&mut self, cx: &mut Context<Self>) {
        self.parameter_colors.waiting = None;
        self.parameter_colors.made_for = Some(self.parameter_look(cx));
        if self.editor.read(cx).text().len() <= AT_ONCE_BYTES {
            self.mark_parameters(cx);
            return;
        }
        self.parameter_colors.waiting = Some(cx.spawn(async move |panel, cx| {
            cx.background_executor().timer(PAUSE).await;
            panel.update(cx, |panel, cx| panel.mark_parameters(cx)).ok();
        }));
    }

    /// To be called when the connection or the theme may have changed.
    pub(super) fn recolor_parameters(&mut self, cx: &mut Context<Self>) {
        if self.parameter_colors.made_for != Some(self.parameter_look(cx)) {
            self.color_parameters(cx);
        }
    }

    fn parameter_look(&self, cx: &App) -> (Dialect, HighlightStyle) {
        let dialect = self.state.read(cx).tab_dialect(self.tab);
        let style = cx.theme().highlight_theme.style("constant");
        (
            dialect.unwrap_or(Dialect::Postgres),
            style.unwrap_or_default(),
        )
    }

    fn mark_parameters(&mut self, cx: &mut Context<Self>) {
        let (dialect, style) = self.parameter_look(cx);
        let text = self.editor.read(cx).text();
        // @NOTE: most scripts have none, and this spares them a copy of the text.
        let may_have = text.chunks().any(|chunk| chunk.contains([':', '@', '$']));
        let marks: Vec<TextDecoration> = if may_have {
            named_markers(&text.to_string(), dialect)
                .into_iter()
                .map(|span| TextDecoration::new(span.start..span.end, style))
                .collect()
        } else {
            Vec::new()
        };
        match &self.parameter_colors.marks {
            Some(shown) => shown.set(marks, cx),
            None if marks.is_empty() => {}
            None => {
                let shown = self.editor.update(cx, |editor, cx| {
                    editor.create_decorations_collection(marks, cx)
                });
                self.parameter_colors.marks = Some(shown);
            }
        }
    }

    #[cfg(test)]
    pub fn colored_parameters(&self, cx: &App) -> Vec<String> {
        let script = self.editor.read(cx).value();
        let marks = self.parameter_colors.marks.as_ref();
        let ranges = marks.map_or_else(Vec::new, |marks| marks.get_ranges(cx));
        ranges
            .into_iter()
            .map(|range| script[range].to_string())
            .collect()
    }
}
