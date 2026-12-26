//! The write guard (docs/PROJECT.md 16.5). The UI asks; the Core refuses what was not confirmed,
//! so a path that forgets to ask fails safely.

use dbased_commands::ConnectionSettings;
use dbased_sql::needs_write_confirmation;

use super::tab::dialect_of;
use crate::CoreError;

/// Refuses the whole run when one of its statements needs the confirmation.
pub(super) fn require_confirmation<'a>(
    settings: &ConnectionSettings,
    confirmed: bool,
    statements: impl IntoIterator<Item = &'a str>,
) -> Result<(), CoreError> {
    if confirmed || !settings.confirm_writes {
        return Ok(());
    }
    let dialect = dialect_of(settings.kind());
    let writes = statements
        .into_iter()
        .any(|statement| needs_write_confirmation(statement, dialect));
    if writes {
        return Err(CoreError::WriteNotConfirmed);
    }
    Ok(())
}
