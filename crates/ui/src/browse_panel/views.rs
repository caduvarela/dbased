//! The six views of a browse tab (docs/PROJECT.md 19.1): plain words in the toolbar, always
//! in the same place.

use dbased_commands::{DetailSection, Details};
use gpui::{Context, Div, ParentElement as _, Styled as _, Window};
use gpui_component::{Selectable as _, Sizable as _, button::Button, button::ButtonVariants as _};

use super::BrowsePanel;
use crate::{
    client,
    registry::{self, ActionId},
    state::DetailView,
    toolbar,
};

/// The word on the toolbar, the name tests find it by and the action behind it.
const VIEWS: [(DetailView, &str, &str, ActionId); 6] = [
    (
        DetailView::Data,
        "detail.data",
        "view-data",
        ActionId::ViewData,
    ),
    (
        DetailView::Columns,
        "detail.columns",
        "view-columns",
        ActionId::ViewColumns,
    ),
    (
        DetailView::Indexes,
        "detail.indexes",
        "view-indexes",
        ActionId::ViewIndexes,
    ),
    (
        DetailView::Keys,
        "detail.keys",
        "view-keys",
        ActionId::ViewKeys,
    ),
    (
        DetailView::Triggers,
        "detail.triggers",
        "view-triggers",
        ActionId::ViewTriggers,
    ),
    (DetailView::Ddl, "detail.ddl", "view-ddl", ActionId::ViewDdl),
];

impl BrowsePanel {
    pub fn view(&self, cx: &gpui::App) -> DetailView {
        let browse = self.state.read(cx).browse(self.browse);
        browse.map_or(DetailView::Data, |browse| browse.details.shown)
    }

    /// Switches the view and gives it the keyboard. Data keeps its place and changes.
    pub fn show_view(&mut self, view: DetailView, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        self.context_menu = None;
        let browse = self.browse;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.show_view(browse, view)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
        self.details
            .update(cx, |details, cx| details.sync(window, cx));
        self.focus(window, cx);
        cx.notify();
    }

    fn has_incomplete_ddl(&self, cx: &gpui::App) -> bool {
        let Some(browse) = self.state.read(cx).browse(self.browse) else {
            return false;
        };
        let ddl = browse
            .details
            .section(DetailSection::Ddl)
            .content
            .as_deref();
        matches!(ddl, Some(Details::Ddl(ddl)) if !ddl.gaps.is_empty())
    }

    pub(super) fn render_view_words(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        let shown = self.view(cx);
        let pending = self.state.read(cx).staged_change_count(self.browse);
        let incomplete = self.has_incomplete_ddl(cx);
        let words = VIEWS.map(|(view, key, selector, action)| {
            let label = match view {
                DetailView::Data if pending > 0 => tr!("detail.data_count", count = pending),
                DetailView::Ddl if incomplete => tr!("detail.ddl_incomplete"),
                _ => tr!(key),
            };
            let tooltip = match view {
                DetailView::Keys => format!(
                    "{}. {}",
                    crate::i18n::text("detail.keys_hint"),
                    registry::tooltip(action)
                ),
                _ => registry::tooltip(action),
            };
            let button = Button::new(selector)
                .label(label)
                .small()
                .ghost()
                .selected(view == shown)
                .tooltip(tooltip)
                .on_click(cx.listener(move |panel, _, window, cx| {
                    panel.show_view(view, window, cx);
                }));
            toolbar::tagged(selector, button).flex_shrink_0()
        });
        bar.children(words)
    }
}
