//! Opening the search box and doing what a chosen row stands for (docs/PROJECT.md 14.5).

use dbased_commands::{ConnectionId, ConnectionState, ObjectKind, TabId, TableName};
use gpui::{Context, Window};
use gpui_component::dock::PanelId;

use super::Workspace;
use crate::{
    registry::{self, ACTIONS},
    search_box,
    state::{CommandSource, RecentObject, Target},
};

impl Workspace {
    /// Opens the box with `text` typed.
    pub(super) fn open_search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let commands = ACTIONS
            .iter()
            .filter(|spec| spec.listed_in_search())
            .map(|spec| CommandSource {
                id: spec.id,
                title: spec.title(),
                english_title: spec.english_title(),
                enabled: self.is_available(spec.id, cx),
            })
            .collect();
        let opened = search_box::open(
            self.state.clone(),
            self.sink.clone(),
            cx.weak_entity(),
            commands,
            text,
            window,
            cx,
        );
        self.search_box = opened.downgrade();
    }

    pub fn open_search_target(
        &mut self,
        target: &Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            Target::Command(id) => {
                if let Some(spec) = registry::find(*id) {
                    let (target, action) = (self.focus_handle.clone(), spec.action());
                    // @NOTE: deferred, because the action's listener updates the workspace.
                    window.defer(cx, move |window, cx| {
                        target.dispatch_action(action.as_ref(), window, cx);
                    });
                }
            }
            Target::EditorTab(tab) => self.show_editor(*tab, window, cx),
            Target::BrowseTab(browse) => {
                if let Some(panel) = self.browse_panel(*browse, cx) {
                    self.show_browse(&panel, window, cx);
                }
            }
            Target::Connection(connection) => self.pick_connection(*connection, cx),
            Target::Object {
                connection,
                schema,
                name,
                kind: ObjectKind::Table | ObjectKind::View,
            } => {
                let table = TableName {
                    schema: schema.clone(),
                    name: name.clone(),
                };
                self.open_table(*connection, table, window, cx);
            }
            Target::Object {
                connection,
                schema,
                name,
                ..
            } => self.remember_routine(*connection, schema, name, cx),
            Target::Schema { .. } => {}
        }
    }

    fn show_editor(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.editor_for(tab, cx) else {
            return;
        };
        let id = PanelId::from(panel.entity_id());
        self.dock
            .update(cx, |dock, cx| dock.select_panel(id, window, cx));
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    fn pick_connection(&mut self, connection: ConnectionId, cx: &mut Context<Self>) {
        let state = self.state.read(cx).connections.state_of(Some(connection));
        if state == Some(ConnectionState::Disconnected) {
            self.connect(connection, cx);
        }
    }

    fn remember_routine(
        &mut self,
        connection: ConnectionId,
        schema: &str,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        let object = RecentObject {
            connection,
            schema: schema.to_string(),
            name: name.to_string(),
            routine: true,
        };
        self.state.update(cx, |state, cx| {
            state.remember_recent(object);
            cx.notify();
        });
    }
}
