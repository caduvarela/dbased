use dbased_commands::{
    BrowseId, BrowseInfo, Command, ConnectionId, ConnectionState, ErrorInfo, ErrorKind, LoadedRows,
    RequestId, TableName,
};

use super::UiState;
use crate::state::browse::{BrowseModel, BrowseRequest, Stale};
use crate::state::details::DetailView;
use crate::state::search::RecentObject;

/// User intents and Core answers of the table browse (docs/PROJECT.md 13.1).
impl UiState {
    pub fn browse(&self, id: BrowseId) -> Option<&BrowseModel> {
        self.browses.get(id)
    }

    pub fn browse_connected(&self, id: BrowseId) -> bool {
        let Some(browse) = self.browses.get(id) else {
            return false;
        };
        self.connections.state_of(Some(browse.connection)) == Some(ConnectionState::Connected)
    }

    /// Whether a click may ask for something of the browse, which connects again after a drop.
    pub fn browse_answers_clicks(&self, id: BrowseId) -> bool {
        let connection = self.browses.get(id).map(|browse| browse.connection);
        self.connections.answers_clicks(connection)
    }

    /// Whether the grid should ask for the next portion now.
    pub fn browse_wants_more(&self, id: BrowseId) -> bool {
        let connected = self.browse_connected(id);
        self.browses
            .get(id)
            .is_some_and(|browse| browse.wants_more(connected))
    }

    /// Opens `table` in a browse tab, or focuses the one already open for it. A browse
    /// that failed to open is asked for again.
    #[cfg(test)]
    pub fn open_browse(
        &mut self,
        connection: ConnectionId,
        table: TableName,
    ) -> Option<(BrowseId, Vec<Command>)> {
        self.open_table_on(connection, table, DetailView::Data)
    }

    /// The same on a given view; only Data asks for the rows.
    pub fn open_table_on(
        &mut self,
        connection: ConnectionId,
        table: TableName,
        view: DetailView,
    ) -> Option<(BrowseId, Vec<Command>)> {
        let recent = RecentObject {
            connection,
            schema: table.schema.clone(),
            name: table.name.clone(),
            routine: false,
        };
        if let Some(existing) = self.browses.find(connection, &table) {
            self.remember_recent(recent);
            self.browses.set_active(existing);
            if view != DetailView::Data {
                return Some((existing, self.show_view(existing, view)));
            }
            if let Some(browse) = self.browses.get_mut(existing) {
                browse.details.shown = DetailView::Data;
            }
            let has_no_rows = self.browses.get(existing).is_some_and(|browse| {
                browse.not_loaded.is_some() || (browse.failure.is_some() && browse.info.is_none())
            });
            if !has_no_rows {
                return Some((existing, self.load_shown_view(existing)));
            }
            return Some((existing, self.reopen(existing)));
        }
        if !self.connections.answers_clicks(Some(connection)) {
            self.raise_notice(tr!("browse.connect_first"));
            return None;
        }
        self.remember_recent(recent);
        let id = self.ids.browse();
        if view != DetailView::Data {
            self.browses
                .insert(BrowseModel::structure(id, connection, table, view));
            return Some((id, self.load_shown_view(id)));
        }
        let request = self.ids.request();
        self.browses
            .insert(BrowseModel::new(id, connection, table.clone(), request));
        let command = Command::OpenBrowse {
            request,
            browse: id,
            connection,
            table,
            filter: None,
        };
        Some((id, vec![command]))
    }

    /// Loads the browse again from the start. The Core replaces the browse that has this id.
    pub fn refresh_browse(&mut self, id: BrowseId) -> Vec<Command> {
        let busy = self.browses.get(id).is_none_or(BrowseModel::is_busy);
        if busy || !self.browse_answers_clicks(id) {
            return Vec::new();
        }
        self.reopen(id)
    }

    pub(super) fn reopen(&mut self, id: BrowseId) -> Vec<Command> {
        let request = self.ids.request();
        let mut commands = self.drop_table_count(id);
        let Some(browse) = self.browses.get_mut(id) else {
            return commands;
        };
        browse.restart(request);
        commands.push(Command::OpenBrowse {
            request,
            browse: id,
            connection: browse.connection,
            table: browse.table.clone(),
            filter: browse.filtered.as_ref().map(|f| f.filter.clone()),
        });
        commands
    }

    /// Asks for the next portion, unless the buffer is complete, one is on its way, or the
    /// connection is closed.
    pub fn load_more_browse(&mut self, id: BrowseId) -> Vec<Command> {
        if !self.browse_wants_more(id) {
            return Vec::new();
        }
        let request = self.ids.request();
        let Some(browse) = self.browses.get_mut(id) else {
            return Vec::new();
        };
        browse.request = Some(BrowseRequest::LoadingMore(request));
        vec![Command::BrowseMore {
            request,
            browse: id,
        }]
    }

    /// The browse tab was closed; the Core frees the buffers of all its steps.
    pub fn close_browse(&mut self, id: BrowseId) -> Vec<Command> {
        // @NOTE: the Core was never told about a routine tab.
        if self.browses.close_routine(id) {
            return self.drop_table_count(id);
        }
        let steps = self.browses.steps_of(id);
        steps
            .into_iter()
            .flat_map(|step| self.drop_step(step))
            .collect()
    }

    pub(super) fn close_browses_of(&mut self, connection: ConnectionId) -> Vec<Command> {
        let mut ids = self.browses.of_connection(connection);
        ids.extend(
            self.browses
                .routines()
                .filter(|routine| routine.connection == connection)
                .map(|routine| routine.id),
        );
        ids.into_iter()
            .flat_map(|id| self.close_browse(id))
            .collect()
    }

    pub(super) fn browse_opened(
        &mut self,
        request: RequestId,
        id: BrowseId,
        info: BrowseInfo,
        rows: LoadedRows,
    ) -> Vec<Command> {
        self.dismiss_notice_after(request);
        let Some(browse) = self.browses.get_mut(id) else {
            return Vec::new();
        };
        if browse.request != Some(BrowseRequest::Opening(request)) {
            return Vec::new();
        }
        browse.opened(info, rows);
        self.wanted_keys(id)
    }

    pub(super) fn browse_rows(&mut self, request: RequestId, id: BrowseId, rows: LoadedRows) {
        let Some(browse) = self.browses.get_mut(id) else {
            return;
        };
        if browse.request != Some(BrowseRequest::LoadingMore(request)) {
            return;
        }
        browse.rows_loaded(rows);
    }

    pub(super) fn browse_stale(&mut self, id: BrowseId) -> Vec<Command> {
        let Some(browse) = self.browses.get_mut(id) else {
            return Vec::new();
        };
        browse.stale = Some(Stale::ConnectionChanged);
        let dropped = browse.details.invalidate();
        self.browses.abandon(dropped);
        if self.browses.active() != Some(id) {
            return Vec::new();
        }
        self.load_shown_view(id)
    }

    /// True when `request` belonged to a browse and has been dealt with.
    pub(super) fn browse_request_failed(&mut self, request: RequestId, error: &ErrorInfo) -> bool {
        if self.browses.take_abandoned(request) {
            return true;
        }
        let Some(browse) = self.browses.by_request_mut(request) else {
            return false;
        };
        // @NOTE: an apply that did not answer well may still have changed the table.
        if matches!(browse.request, Some(BrowseRequest::Applying(_))) {
            browse.total = Default::default();
        }
        if error.kind == ErrorKind::BrowseCancelled {
            browse.stopped();
            return true;
        }
        if error.kind == ErrorKind::BrowseBusy {
            browse.found_busy();
            return true;
        }
        let hint = error
            .database
            .as_ref()
            .and_then(|database| database.hint.as_ref());
        match hint {
            Some(hint) => browse.failed(&format!(
                "{}. {}",
                error.message,
                tr!("common.hint", hint = crate::i18n::hint_text(hint))
            )),
            None => browse.failed(&crate::i18n::error_message(error)),
        }
        let message = format!("{}: {}", browse.title(), crate::i18n::error_message(error));
        self.raise_notice(message);
        true
    }
}
