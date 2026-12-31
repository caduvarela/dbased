//! Copying the grid's selection from a browse, and what the strip says about it
//! (docs/PROJECT.md 22.3, 22.4).

use dbased_commands::{BrowseEnd, CopyFormat};
use gpui::{App, Context, Window};

use super::BrowsePanel;
use crate::grid_copy::{self, StripTexts};

impl BrowsePanel {
    pub fn copy_as(&mut self, format: CopyFormat, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, table)) = &self.table {
            self.copy
                .copy_as(table, format, &self.sink, &self.state, cx);
        }
    }

    pub fn open_copy_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing() {
            return;
        }
        let Some((_, table)) = &self.table else {
            return;
        };
        let close = |panel: &mut Self, cx: &mut Context<Self>| {
            panel.context_menu = None;
            cx.notify();
        };
        self.context_menu = grid_copy::open_copy_menu(table, &self.state, close, window, cx);
        cx.notify();
    }

    /// What the strip says about the selection of the grid.
    pub fn strip_texts(&self, cx: &App) -> StripTexts {
        let Some((_, table)) = &self.table else {
            return StripTexts::default();
        };
        let model = self.state.read(cx).browse(self.browse);
        let loaded = model.and_then(|model| model.loaded);
        let has_more = loaded.is_some_and(|loaded| loaded.end != BrowseEnd::EndOfTable);
        grid_copy::strip_texts(table, has_more, true, cx)
    }
}
