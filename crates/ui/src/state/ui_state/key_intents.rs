//! Following foreign keys (docs/PROJECT.md 33.1): when the keys are asked for, the steps of a
//! tab, and the columns of results.

use std::collections::HashMap;
use std::sync::Arc;

use dbased_commands::{
    BrowseId, ColumnOrigin, Command, ConnectionId, DetailObject, DetailSection, Details, ErrorInfo,
    LimitKey, RequestId, ResultId, TableName,
};

use super::UiState;
use crate::state::Filtered;
use crate::state::browse::BrowseModel;
use crate::state::details::SectionState;

/// Where the columns of one result come from, asked once.
#[derive(Debug, Default)]
struct Origins {
    request: Option<RequestId>,
    columns: Option<Arc<Vec<Option<ColumnOrigin>>>>,
}

#[derive(Debug, Default)]
pub(super) struct ResultKeys {
    origins: HashMap<ResultId, Origins>,
    /// The keys of the source tables of results, once per table and connection.
    tables: HashMap<(ConnectionId, TableName), SectionState>,
}

impl UiState {
    /// Asks for the keys of a table that has its rows, unless they are here or on their way.
    pub(super) fn wanted_keys(&mut self, id: BrowseId) -> Vec<Command> {
        if !self.details_connected(id) {
            return Vec::new();
        }
        let wanted = self.browses.get(id).is_some_and(|browse| {
            browse.info.is_some() && browse.details.section(DetailSection::Keys).wanted()
        });
        if !wanted {
            return Vec::new();
        }
        self.request_section(id, DetailSection::Keys)
    }

    /// The keys of the table of a browse, while they are not older than the database.
    pub fn browse_keys(&self, id: BrowseId) -> Option<&Arc<Details>> {
        let keys = self.browses.get(id)?.details.section(DetailSection::Keys);
        keys.content.as_ref().filter(|_| !keys.stale)
    }

    /// Goes from the browse `from` to the rows `filtered` picks of `table`: in the same tab,
    /// unless asked otherwise or `from` has changes waiting.
    pub fn follow_from_browse(
        &mut self,
        from: BrowseId,
        table: TableName,
        filtered: Option<Filtered>,
        new_tab: bool,
    ) -> Option<(BrowseId, Vec<Command>)> {
        let connection = self.browses.get(from)?.connection;
        let in_new_tab = new_tab || self.staged_change_count(from) > 0;
        if in_new_tab {
            return self.open_filtered(connection, table, filtered);
        }
        if !self.connections.answers_clicks(Some(connection)) {
            self.raise_notice(tr!("browse.connect_first"));
            return None;
        }
        let id = self.ids.browse();
        let (browse, open) = self.filtered_browse(id, connection, table, filtered);
        let back_steps = self.limits.count(LimitKey::BackSteps);
        let dropped = self.browses.push_step(from, browse, back_steps);
        let mut commands: Vec<Command> = dropped
            .into_iter()
            .flat_map(|step| self.drop_step(step))
            .collect();
        commands.push(open);
        Some((id, commands))
    }

    /// A new tab on the rows `filtered` picks of `table`.
    pub fn open_filtered(
        &mut self,
        connection: ConnectionId,
        table: TableName,
        filtered: Option<Filtered>,
    ) -> Option<(BrowseId, Vec<Command>)> {
        if !self.connections.answers_clicks(Some(connection)) {
            self.raise_notice(tr!("browse.connect_first"));
            return None;
        }
        let id = self.ids.browse();
        let (browse, open) = self.filtered_browse(id, connection, table, filtered);
        self.browses.insert(browse);
        Some((id, vec![open]))
    }

    fn filtered_browse(
        &mut self,
        id: BrowseId,
        connection: ConnectionId,
        table: TableName,
        filtered: Option<Filtered>,
    ) -> (BrowseModel, Command) {
        let request = self.ids.request();
        let mut browse = BrowseModel::new(id, connection, table.clone(), request);
        let filter = filtered.as_ref().map(|filtered| filtered.filter.clone());
        browse.filtered = filtered;
        let command = Command::OpenBrowse {
            request,
            browse: id,
            connection,
            table,
            filter,
        };
        (browse, command)
    }

    /// Frees one browse of a tab that stays.
    pub(super) fn drop_step(&mut self, id: BrowseId) -> Vec<Command> {
        let mut commands = self.drop_table_count(id);
        if self.browses.close(id).is_some() {
            commands.push(Command::CloseBrowse { browse: id });
        }
        commands
    }

    /// Shows the step before or after `id` in its tab. Asks the server nothing for the rows.
    pub fn step_browse(&mut self, id: BrowseId, forward: bool) -> Option<(BrowseId, Vec<Command>)> {
        self.browses.neighbor(id, forward)?;
        // @NOTE: the step left behind can be dropped, and staged changes never are.
        if self.staged_change_count(id) > 0 {
            self.raise_notice(tr!("keys.apply_first"));
            return None;
        }
        let target = self.browses.step(id, forward)?;
        let commands = self.load_shown_view(target);
        Some((target, commands))
    }

    /// Stops the filtered read of a browse.
    pub fn cancel_browse_read(&mut self, id: BrowseId) -> Vec<Command> {
        let read = self.browses.get(id).and_then(BrowseModel::filtered_read);
        read.map(|request| Command::CancelBrowse { request })
            .into_iter()
            .collect()
    }

    /// Asks once where the columns of a result come from.
    pub fn want_origins(&mut self, result: ResultId) -> Vec<Command> {
        if self.result(result).is_none() || self.keys.origins.contains_key(&result) {
            return Vec::new();
        }
        let request = self.ids.request();
        let asked = Origins {
            request: Some(request),
            columns: None,
        };
        self.keys.origins.insert(result, asked);
        vec![Command::LoadColumnOrigins { request, result }]
    }

    pub fn result_origins(&self, result: ResultId) -> Option<&Arc<Vec<Option<ColumnOrigin>>>> {
        self.keys.origins.get(&result)?.columns.as_ref()
    }

    pub(super) fn origins_loaded(
        &mut self,
        request: RequestId,
        columns: Vec<Option<ColumnOrigin>>,
    ) {
        let mut asked = self.keys.origins.values_mut();
        if let Some(origins) = asked.find(|origins| origins.request == Some(request)) {
            origins.request = None;
            origins.columns = Some(Arc::new(columns));
        }
    }

    /// The connection a result was read on.
    pub fn result_connection(&self, result: ResultId) -> Option<ConnectionId> {
        let model = self.result(result)?;
        match &model.origin {
            Some(origin) => Some(origin.connection),
            None => Some(self.tabs.get(model.tab)?.connection),
        }
    }

    /// Asks once per table and connection for the keys of a source table of a result.
    pub fn want_table_keys(&mut self, connection: ConnectionId, table: &TableName) -> Vec<Command> {
        if !self.connections.answers_clicks(Some(connection)) {
            return Vec::new();
        }
        let key = (connection, table.clone());
        if !self.keys.tables.get(&key).is_none_or(SectionState::wanted) {
            return Vec::new();
        }
        let request = self.ids.request();
        self.keys.tables.entry(key).or_default().sent(request);
        vec![Command::LoadDetails {
            request,
            connection,
            object: DetailObject::Relation(table.clone()),
            section: DetailSection::Keys,
        }]
    }

    pub fn table_keys(&self, connection: ConnectionId, table: &TableName) -> Option<&Arc<Details>> {
        let keys = self.keys.tables.get(&(connection, table.clone()))?;
        keys.content.as_ref().filter(|_| !keys.stale)
    }

    /// True when `request` asked for the keys of a source table.
    pub(super) fn table_keys_loaded(&mut self, request: RequestId, details: &Details) -> bool {
        let mut asked = self.keys.tables.values_mut();
        let Some(state) = asked.find(|state| state.request == Some(request)) else {
            return false;
        };
        state.loaded(request, details.clone())
    }

    /// True when `request` was one of the two questions about results.
    pub(super) fn key_request_failed(&mut self, request: RequestId, error: &ErrorInfo) -> bool {
        let mut origins = self.keys.origins.values_mut();
        if let Some(asked) = origins.find(|asked| asked.request == Some(request)) {
            asked.request = None;
            return true;
        }
        let mut tables = self.keys.tables.values_mut();
        let Some(state) = tables.find(|state| state.request == Some(request)) else {
            return false;
        };
        state.failed(request, crate::i18n::error_message(error))
    }

    /// The database may have changed: the keys of its tables are asked for again.
    pub(super) fn forget_table_keys(&mut self, connection: ConnectionId) {
        self.keys
            .tables
            .retain(|(known, _), _| *known != connection);
    }

    pub(super) fn forget_origins(&mut self, results: &[ResultId]) {
        self.keys
            .origins
            .retain(|result, _| !results.contains(result));
    }
}
