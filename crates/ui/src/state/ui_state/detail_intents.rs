//! User intents and Core answers of the structure views (docs/PROJECT.md 19.3).

use dbased_commands::{
    BrowseId, Command, ConnectionId, DetailObject, DetailSection, Details, ErrorInfo, RequestId,
};

use super::UiState;
use crate::state::details::{DetailView, DetailViews, RoutineModel, SourceObject};
use crate::state::table_is_locked;

impl UiState {
    /// The connection and views of a browse or routine tab.
    pub fn details(&self, id: BrowseId) -> Option<(ConnectionId, &DetailViews)> {
        if let Some(browse) = self.browses.get(id) {
            return Some((browse.connection, &browse.details));
        }
        let routine = self.browses.routine(id)?;
        Some((routine.connection, &routine.details))
    }

    fn details_mut(&mut self, id: BrowseId) -> Option<&mut DetailViews> {
        if self.browses.get(id).is_some() {
            return self.browses.get_mut(id).map(|browse| &mut browse.details);
        }
        let routine = self.browses.routine_mut(id)?;
        Some(&mut routine.details)
    }

    fn detail_object(&self, id: BrowseId) -> Option<DetailObject> {
        if let Some(browse) = self.browses.get(id) {
            return Some(DetailObject::Relation(browse.table.clone()));
        }
        Some(self.browses.routine(id)?.routine.object())
    }

    pub fn details_connected(&self, id: BrowseId) -> bool {
        let connection = self.details(id).map(|(connection, _)| connection);
        self.connections.answers_clicks(connection)
    }

    /// Switches the view of a tab and asks for what it has never shown.
    pub fn show_view(&mut self, id: BrowseId, view: DetailView) -> Vec<Command> {
        let Some(views) = self.details_mut(id) else {
            return Vec::new();
        };
        views.shown = view;
        self.load_shown_view(id)
    }

    /// Asks for the view on screen, unless it is loaded, loading, failed or cannot be asked.
    pub fn load_shown_view(&mut self, id: BrowseId) -> Vec<Command> {
        if !self.details_connected(id) {
            return Vec::new();
        }
        let Some((_, views)) = self.details(id) else {
            return Vec::new();
        };
        if views.shown == DetailView::Data {
            let deferred = self
                .browses
                .get(id)
                .is_some_and(|browse| browse.data_deferred);
            return if deferred {
                self.reopen(id)
            } else {
                self.wanted_keys(id)
            };
        }
        if !views.current().is_some_and(|state| state.wanted()) {
            return Vec::new();
        }
        self.request_view(id)
    }

    /// Reload: asks for the view on screen again, whatever it holds.
    pub fn reload_view(&mut self, id: BrowseId) -> Vec<Command> {
        if !self.details_connected(id) {
            return Vec::new();
        }
        self.request_view(id)
    }

    fn request_view(&mut self, id: BrowseId) -> Vec<Command> {
        let section = self
            .details(id)
            .and_then(|(_, views)| views.shown.section());
        match section {
            Some(section) => self.request_section(id, section),
            None => Vec::new(),
        }
    }

    pub(super) fn request_section(&mut self, id: BrowseId, section: DetailSection) -> Vec<Command> {
        let Some(object) = self.detail_object(id) else {
            return Vec::new();
        };
        let request = self.ids.request();
        let Some((connection, _)) = self.details(id) else {
            return Vec::new();
        };
        let Some(views) = self.details_mut(id) else {
            return Vec::new();
        };
        let superseded = views.section_mut(section).sent(request);
        self.browses.abandon(superseded);
        vec![Command::LoadDetails {
            request,
            connection,
            object,
            section,
        }]
    }

    /// Marks every view of the connection's tabs stale; the one on screen reloads.
    pub fn invalidate_details(&mut self, connection: ConnectionId) -> Vec<Command> {
        self.mark_details_stale(connection);
        self.reload_active(connection)
    }

    pub(super) fn reload_active(&mut self, connection: ConnectionId) -> Vec<Command> {
        let active = self.browses.active();
        let of_connection = self.browses.active_connection() == Some(connection);
        match active.filter(|_| of_connection) {
            Some(id) => self.load_shown_view(id),
            None => Vec::new(),
        }
    }

    pub(super) fn mark_details_stale(&mut self, connection: ConnectionId) {
        self.forget_table_keys(connection);
        let tabs: Vec<BrowseId> = self.browses.detail_tabs().collect();
        for id in tabs {
            let of_connection = self
                .details(id)
                .is_some_and(|(known, _)| known == connection);
            if let Some(views) = self.details_mut(id).filter(|_| of_connection) {
                let dropped = views.invalidate();
                self.browses.abandon(dropped);
            }
        }
    }

    pub(super) fn details_loaded(&mut self, request: RequestId, details: Details) {
        // @NOTE: an answer to a superseded request or a closed tab is dropped.
        if self.browses.take_abandoned(request) || self.table_keys_loaded(request, &details) {
            return;
        }
        let Some(views) = self.browses.by_detail_request_mut(request) else {
            return;
        };
        if let Some(state) = views.by_request_mut(request) {
            state.loaded(request, details);
        }
    }

    /// True when `request` was a `LoadDetails`.
    pub(super) fn detail_request_failed(&mut self, request: RequestId, error: &ErrorInfo) -> bool {
        let Some(views) = self.browses.by_detail_request_mut(request) else {
            return false;
        };
        let message = failure_text(error);
        if let Some(state) = views.by_request_mut(request) {
            state.failed(request, message);
        }
        true
    }

    /// Opens the DDL tab of an object, or focuses the one already open for it.
    pub fn open_routine(
        &mut self,
        connection: ConnectionId,
        routine: SourceObject,
    ) -> Option<(BrowseId, Vec<Command>)> {
        let existing = self
            .browses
            .routines()
            .find(|open| open.connection == connection && open.routine.object() == routine.object())
            .map(|open| open.id);
        if let Some(id) = existing {
            self.browses.set_active(id);
            return Some((id, self.load_shown_view(id)));
        }
        if !self.connections.answers_clicks(Some(connection)) {
            self.raise_notice(tr!("browse.connect_first"));
            return None;
        }
        let id = self.ids.browse();
        self.browses.insert_routine(RoutineModel {
            id,
            connection,
            routine,
            details: DetailViews::showing(DetailView::Ddl),
        });
        Some((id, self.load_shown_view(id)))
    }
}

fn failure_text(error: &ErrorInfo) -> String {
    if table_is_locked(error) {
        return crate::i18n::text("detail.table_locked").to_string();
    }
    crate::i18n::error_message(error)
}
