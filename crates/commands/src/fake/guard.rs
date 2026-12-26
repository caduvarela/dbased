//! The same checks the real Core makes before it runs anything (docs/PROJECT.md 16.5).

use dbased_sql::needs_write_confirmation;

use super::script::dialect_of;
use super::{FakeCore, failed};
use crate::{ConnectionSettings, Environment, ErrorKind, Event, RequestId};

pub(super) struct Refusal;

impl Refusal {
    pub(super) const UNCONFIRMED: Self = Self;

    pub(super) fn into_event(self, request: RequestId) -> Event {
        let message = "the statement may write and was not confirmed";
        failed(request, ErrorKind::WriteNotConfirmed, message)
    }
}

/// Why these statements may not run on this connection, if they may not.
pub(super) fn refusal<'a>(
    settings: &ConnectionSettings,
    confirmed: bool,
    mut statements: impl Iterator<Item = &'a str>,
) -> Option<Refusal> {
    let dialect = dialect_of(settings.kind());
    let refused = !confirmed
        && settings.confirm_writes
        && statements.any(|statement| needs_write_confirmation(statement, dialect));
    refused.then_some(Refusal::UNCONFIRMED)
}

pub(super) fn checked_environment(
    mut settings: ConnectionSettings,
) -> Result<ConnectionSettings, &'static str> {
    settings.environment = settings.environment.map(Environment::checked).transpose()?;
    Ok(settings)
}

impl FakeCore {
    /// The first connection is Production, which confirms writes, and the second is Staging.
    pub fn with_production() -> Self {
        Self::new().marked_production()
    }

    /// The same marks on whatever connections there are.
    pub fn marked_production(mut self) -> Self {
        let environments = [Environment::Production, Environment::Staging];
        for (connection, environment) in self.connections.iter_mut().zip(environments) {
            connection.settings.confirm_writes = environment.confirms_writes_by_default();
            connection.settings.environment = Some(environment);
        }
        self
    }
}
