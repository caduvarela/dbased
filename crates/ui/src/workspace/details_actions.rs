//! What the workspace does for the structure views (docs/PROJECT.md Part 19).

use gpui::{App, Context, Entity, InteractiveElement, Window};

use super::Workspace;
use crate::{
    actions::{
        CopyDefinition, ShowStructure, ViewColumns, ViewData, ViewDdl, ViewIndexes, ViewKeys,
        ViewTriggers,
    },
    browse_panel::{BrowsePanel, DetailsEvent},
    registry::ActionId,
    state::DetailView,
};

impl Workspace {
    pub(super) fn register_detail_actions<E: InteractiveElement>(
        element: E,
        cx: &mut Context<Self>,
    ) -> E {
        element
            .on_action(cx.listener(|workspace, _: &ViewData, window, cx| {
                workspace.show_view(DetailView::Data, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ViewColumns, window, cx| {
                workspace.show_view(DetailView::Columns, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ViewIndexes, window, cx| {
                workspace.show_view(DetailView::Indexes, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ViewKeys, window, cx| {
                workspace.show_view(DetailView::Keys, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ViewTriggers, window, cx| {
                workspace.show_view(DetailView::Triggers, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ViewDdl, window, cx| {
                workspace.show_view(DetailView::Ddl, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ShowStructure, window, cx| {
                let table = workspace.explorer.read(cx).selected_table(cx);
                let Some((connection, table)) = table else {
                    cx.propagate();
                    return;
                };
                workspace.open_table_on(connection, table, DetailView::Columns, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &CopyDefinition, _, cx| {
                if let Some(panel) = workspace.active_browse(cx) {
                    let details = panel.read(cx).details().clone();
                    details.update(cx, |details, cx| details.copy_definition(cx));
                }
            }))
    }

    fn show_view(&mut self, view: DetailView, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.active_browse(cx) {
            panel.update(cx, |panel, cx| panel.show_view(view, window, cx));
        }
    }

    /// The browse tab on screen, while it shows its rows.
    pub(super) fn browse_on_data(&self, cx: &App) -> Option<Entity<BrowsePanel>> {
        self.active_browse(cx)
            .filter(|panel| panel.read(cx).view(cx) == DetailView::Data)
    }

    /// Whether the View menu ticks the entry `id`.
    pub(super) fn shown_view_is(&self, id: ActionId, cx: &App) -> bool {
        let view = match id {
            ActionId::ViewData => DetailView::Data,
            ActionId::ViewColumns => DetailView::Columns,
            ActionId::ViewIndexes => DetailView::Indexes,
            ActionId::ViewKeys => DetailView::Keys,
            ActionId::ViewTriggers => DetailView::Triggers,
            ActionId::ViewDdl => DetailView::Ddl,
            _ => return false,
        };
        self.active_browse(cx)
            .is_some_and(|panel| panel.read(cx).view(cx) == view)
    }

    /// Opens the other table of a foreign key the user followed in `panel`.
    pub(super) fn follow_references(
        &mut self,
        panel: &Entity<BrowsePanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let details = panel.read(cx).details().clone();
        let browse = panel.read(cx).browse();
        cx.subscribe_in(
            &details,
            window,
            move |workspace, _, event: &DetailsEvent, window, cx| {
                let DetailsEvent::Follow(table) = event;
                let state = workspace.state.read(cx);
                let Some(connection) = state.browse(browse).map(|model| model.connection) else {
                    return;
                };
                let table = table.clone();
                workspace.open_table_on(connection, table, DetailView::Keys, window, cx);
            },
        )
        .detach();
    }
}
