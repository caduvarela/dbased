//! What the workspace does for the structure views (docs/PROJECT.md Part 19).

use dbased_commands::{BrowseId, ConnectionId};
use gpui::{App, Context, Entity, InteractiveElement, Window};

use super::Workspace;
use crate::{
    actions::{
        CopyDdl, CopyDefinition, OpenDdlInQuery, ShowStructure, ViewColumns, ViewData, ViewDdl,
        ViewIndexes, ViewKeys, ViewTriggers,
    },
    browse_panel::{BrowsePanel, DetailsEvent, DetailsPane},
    registry::ActionId,
    state::{DetailView, SourceObject},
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
                    if !workspace.open_selected_routine(window, cx) {
                        cx.propagate();
                    }
                    return;
                };
                workspace.open_table_on(connection, table, DetailView::Columns, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &CopyDefinition, _, cx| {
                if let Some(details) = workspace.active_details(cx) {
                    details.update(cx, |details, cx| details.copy_definition(cx));
                }
            }))
            .on_action(cx.listener(|workspace, _: &CopyDdl, _, cx| {
                if let Some(details) = workspace.active_details(cx) {
                    details.update(cx, |details, cx| details.copy_ddl(cx));
                }
            }))
            .on_action(cx.listener(|workspace, _: &OpenDdlInQuery, _, cx| {
                if let Some(details) = workspace.active_details(cx) {
                    details.update(cx, |details, cx| details.open_ddl_in_query(cx));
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

    /// Carries out what the views of the tab `id` ask for.
    pub(super) fn follow_details(
        &mut self,
        details: &Entity<DetailsPane>,
        id: BrowseId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(
            details,
            window,
            move |workspace, _, event: &DetailsEvent, window, cx| match event {
                DetailsEvent::Follow(table) => {
                    let state = workspace.state.read(cx);
                    let Some((connection, _)) = state.details(id) else {
                        return;
                    };
                    let table = table.clone();
                    workspace.open_table_on(connection, table, DetailView::Keys, window, cx);
                }
                DetailsEvent::OpenInQuery(connection, sql) => {
                    workspace.open_in_query(*connection, sql, window, cx);
                }
            },
        )
        .detach();
    }

    /// A new query tab holding `sql`. Nothing runs.
    fn open_in_query(
        &mut self,
        connection: ConnectionId,
        sql: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = self.state.update(cx, |state, cx| {
            cx.notify();
            state.open_tab(connection)
        });
        let Some((tab, commands)) = opened else {
            return;
        };
        self.sync_panels(window, cx);
        self.dispatch(commands, cx);
        if let Some(editor) = self.editor_for(tab, cx) {
            editor.update(cx, |editor, cx| {
                editor.set_text(sql, window, cx);
                editor.focus(window, cx);
            });
        }
    }

    pub fn open_routine(
        &mut self,
        connection: ConnectionId,
        routine: SourceObject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let already_open = self.routines.len();
        let opened = self.state.update(cx, |state, cx| {
            cx.notify();
            state.open_routine(connection, routine)
        });
        let Some((id, commands)) = opened else {
            return;
        };
        self.sync_panels(window, cx);
        self.dispatch(commands, cx);
        // @NOTE: a new tab is already on top; adding it to the dock again would double it.
        if self.routines.len() == already_open {
            self.show_object_tab(id, window, cx);
        }
    }

    /// Opens the DDL of the routine or other object selected in the explorer; false when the row is something else.
    pub(super) fn open_selected_routine(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let selected = self.explorer.read(cx).selected_source(cx);
        let Some((connection, routine)) = selected else {
            return false;
        };
        self.open_routine(connection, routine, window, cx);
        true
    }
}
