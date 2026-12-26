//! Revealing in the tree and inserting a name, for the search box (docs/PROJECT.md 14.5).

use dbased_commands::{Command, ConnectionState, TabId};
use dbased_sql::{Dialect, quote_if_needed};

use super::{Pending, Resume, UiState};
use crate::state::{
    explorer::{RevealEnd, RevealTarget},
    search::Target,
};

/// SQLite's main schema is left out of an inserted name.
const SQLITE_MAIN_SCHEMA: &str = "main";

impl UiState {
    pub fn reveal(&mut self, target: RevealTarget) -> Vec<Command> {
        let commands = self
            .explorer
            .reveal(target, &self.connections, &mut self.ids);
        // @NOTE: tracked like an expansion, so that a missing password opens the prompt.
        for command in &commands {
            if let Command::Connect { request, id, .. } = command {
                self.flow.track(
                    *request,
                    Pending::Connect {
                        connection: *id,
                        resume: Some(Resume::Expand),
                    },
                );
            }
        }
        commands
    }

    /// The row to select, once the tree is open down to it.
    pub fn take_revealed_row(&mut self) -> Option<String> {
        match self.explorer.take_reveal_end()? {
            RevealEnd::Found(id) => Some(id),
            RevealEnd::Missing { connection, name } => {
                self.show_notice(tr!("search.missing", name = name));
                self.names.mark_stale(connection);
                None
            }
        }
    }

    /// The editor tab a row's name can be written into, and the text: offered only for the
    /// connection of the editor on screen, a name from another database being a silent
    /// mistake.
    pub fn insertion(&self, target: &Target) -> Option<(TabId, String)> {
        let (connection, schema, name) = match target {
            Target::Schema { connection, schema } => (*connection, schema, None),
            Target::Object {
                connection,
                schema,
                name,
                ..
            } => (*connection, schema, Some(name)),
            _ => return None,
        };
        if self.browses.active().is_some() {
            return None;
        }
        let tab = self
            .tabs
            .active()
            .filter(|tab| tab.connection == connection)?;
        let connected =
            self.connections.state_of(Some(connection)) == Some(ConnectionState::Connected);
        let dialect = self.tab_dialect(tab.id).filter(|_| connected)?;
        let quoted = |name: &str| quote_if_needed(name, dialect);
        let text = match name {
            None => quoted(schema),
            Some(name) if dialect == Dialect::Sqlite && schema == SQLITE_MAIN_SCHEMA => {
                quoted(name)
            }
            Some(name) => format!("{}.{}", quoted(schema), quoted(name)),
        };
        Some((tab.id, text))
    }
}
