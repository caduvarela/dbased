//! Opening the search box and doing what a chosen row stands for (docs/PROJECT.md 14.5).

use dbased_commands::{ConnectionId, ObjectKind, TabId, TableName};
use gpui::{Context, Window};
use gpui_component::dock::PanelId;

use super::Workspace;
use crate::{
    registry::{self, ACTIONS},
    search_box,
    state::{CommandSource, RecentObject, RevealTarget, Target, is_routine},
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
            Target::Connection(connection) => {
                self.reveal(RevealTarget::Connection(*connection), window, cx);
            }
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
                kind,
            } => {
                self.remember(*connection, schema, name, true, cx);
                let routine = RevealTarget::Routine {
                    connection: *connection,
                    schema: schema.clone(),
                    name: name.clone(),
                    procedure: *kind == ObjectKind::Procedure,
                };
                self.reveal(routine, window, cx);
            }
            Target::Schema { connection, schema } => {
                let schema = RevealTarget::Schema {
                    connection: *connection,
                    schema: schema.clone(),
                };
                self.reveal(schema, window, cx);
            }
        }
    }

    /// Writes the row's name into the editor on screen.
    pub fn insert_search_target(
        &mut self,
        target: &Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((tab, text)) = self.state.read(cx).insertion(target) else {
            return;
        };
        let Some(panel) = self.editor_for(tab, cx) else {
            return;
        };
        if let Target::Object {
            connection,
            schema,
            name,
            kind,
        } = target
        {
            self.remember(*connection, schema, name, is_routine(*kind), cx);
        }
        panel.update(cx, |panel, cx| panel.insert(&text, window, cx));
    }

    pub(crate) fn reveal(
        &mut self,
        target: RevealTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_explorer(cx);
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.reveal(target)
        });
        self.dispatch(commands, cx);
        // @NOTE: a row that is loaded already is selected now; the others as they arrive.
        self.finish_reveal(window, cx);
    }

    /// Selects the row a reveal was waiting for, if it exists by now.
    pub(super) fn finish_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.read(cx).explorer.is_revealing() {
            return;
        }
        let row = self.state.update(cx, |state, cx| {
            let row = state.take_revealed_row();
            // @NOTE: only when it ended, or this would observe itself for ever.
            if !state.explorer.is_revealing() {
                cx.notify();
            }
            row
        });
        if let Some(row) = row {
            // @NOTE: deferred until the tree has the rows the state now describes.
            let explorer = self.explorer.clone();
            window.defer(cx, move |window, cx| {
                explorer.update(cx, |explorer, cx| explorer.select_row(&row, window, cx));
            });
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

    fn remember(
        &mut self,
        connection: ConnectionId,
        schema: &str,
        name: &str,
        routine: bool,
        cx: &mut Context<Self>,
    ) {
        let object = RecentObject {
            connection,
            schema: schema.to_string(),
            name: name.to_string(),
            routine,
        };
        self.state.update(cx, |state, cx| {
            state.remember_recent(object);
            cx.notify();
        });
    }
}
