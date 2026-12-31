//! What tests read of the panel: it draws text no test can read off the screen.

use std::sync::Arc;

use gpui::{App, RenderImage, SharedString};

use super::{ValuePanel, actions::CopyWhat};
use crate::value_view::present::ViewAs;

impl ValuePanel {
    pub fn told(&self, cx: &App) -> String {
        self.line_two(cx)
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    pub fn column_shown(&self) -> Option<&str> {
        self.header.as_ref().map(|header| header.column.as_str())
    }

    pub fn row_shown(&self) -> Option<u64> {
        let shown = self.shown.as_ref().filter(|_| self.is_current())?;
        shown.key.row.loaded_index()
    }

    pub fn text(&self, cx: &App) -> SharedString {
        self.editor.read(cx).value()
    }

    pub fn image(&self) -> Option<Arc<RenderImage>> {
        self.image.clone()
    }

    pub fn view(&self) -> ViewAs {
        let column = self.shown.as_ref().map(|shown| shown.key.column);
        column.map_or(ViewAs::Auto, |column| self.view_of(column))
    }

    pub fn copied_text(&self, what: CopyWhat) -> Option<String> {
        self.copy_text(what)
    }
}
