//! What a run would write on a connection that asks first (docs/PROJECT.md 16.3, 16.5). It
//! chooses the statements with the same functions as the Core, which refuses the rest.

use dbased_commands::{ConnectionId, ExecuteTarget, TabId};
use dbased_sql::{RunScope, needs_write_confirmation, statements_in};

use super::UiState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteStatement {
    /// The line of the script it starts on, from 1.
    pub line: usize,
    /// Exactly the text that would be sent.
    pub text: String,
}

/// What the user is asked before a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteQuestion {
    pub connection: ConnectionId,
    /// The statements that may write, in the order they would run.
    pub writes: Vec<WriteStatement>,
    /// How many statements the run has, writing or not.
    pub total: usize,
    /// The waiting statements the run would also save by itself (MySQL, Part 27), said here
    /// so that the user is asked once.
    pub also_saves: Option<u32>,
}

impl UiState {
    /// Whether writes on `connection` wait for the user's agreement, and for this statement.
    pub fn write_needs_confirmation(&self, connection: ConnectionId, statement: &str) -> bool {
        let asks = self
            .connections
            .get(connection)
            .is_some_and(|known| known.settings.confirm_writes);
        let Some(dialect) = self.connection_dialect(connection) else {
            return false;
        };
        asks && needs_write_confirmation(statement, dialect)
    }

    /// `None` when the run may start at once, also when it would not start at all.
    pub fn write_question(
        &self,
        tab: TabId,
        script: &str,
        target: ExecuteTarget,
    ) -> Option<WriteQuestion> {
        let model = self.tabs.get(tab).filter(|tab| !tab.activity.is_busy())?;
        let connection = model.connection;
        if !self.connections.get(connection)?.settings.confirm_writes {
            return None;
        }
        let dialect = self.connection_dialect(connection)?;
        let scope = match target {
            ExecuteTarget::All => RunScope::All,
            ExecuteTarget::Current { cursor } => RunScope::Current { cursor },
            ExecuteTarget::Selection { start, end } => RunScope::Selection { start, end },
        };
        let spans = statements_in(script, scope, dialect)?;
        let total = spans.len();
        let writes: Vec<WriteStatement> = spans
            .into_iter()
            .filter(|span| needs_write_confirmation(span.text(script), dialect))
            .map(|span| WriteStatement {
                line: script[..span.start].matches('\n').count() + 1,
                text: span.text(script).to_string(),
            })
            .collect();
        (!writes.is_empty()).then_some(WriteQuestion {
            connection,
            writes,
            total,
            also_saves: self.implicit_commit_count(tab, script, target),
        })
    }
}
