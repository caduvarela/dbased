use dbased_commands::CoreSentence;
use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::path::Path;

use crate::CoreError;

/// Creates an empty database: SQLite reads a file without content as one. This is the only
/// place DBased creates a database, and it blocks (docs/PROJECT.md 12.2).
pub(crate) fn create_database_file(path: &Path) -> Result<(), CoreError> {
    // @NOTE: `create_new` is atomic, so an existing file is never opened, let alone truncated.
    let created = OpenOptions::new().write(true).create_new(true).open(path);
    let Err(error) = created else {
        return Ok(());
    };
    let reason = match error.kind() {
        ErrorKind::AlreadyExists => "a file already exists there; it was left untouched".to_owned(),
        _ => error.to_string(),
    };
    Err(CoreError::Storage(format!(
        "{}{}: {reason}",
        CoreSentence::CannotCreate.english(),
        path.display()
    )))
}
