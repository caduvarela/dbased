use dbased_commands::CoreSentence;
use std::path::Path;

use sqlx::error::DatabaseError;

use crate::{CoreError, DatabaseErrorInfo};

// @NOTE: primary result codes; an extended code carries its primary code in the low byte.
const GENERIC: i32 = 1;
const BUSY: i32 = 5;
const READ_ONLY: i32 = 8;
const INTERRUPT: i32 = 9;
const IO_ERROR: i32 = 10;
const CORRUPT: i32 = 11;
const CANNOT_OPEN: i32 = 14;
const NOT_A_DATABASE: i32 = 26;

const BUSY_HINT: &str = "another connection holds a lock on the database: another DBased tab, \
                         the explorer or another program";
const READ_ONLY_HINT: &str =
    "the connection is read-only, or the file or its folder is not writable";

/// SQLite has no SQLSTATE; the field carries the extended result code as decimal text.
pub(super) fn primary_code(error: &DatabaseErrorInfo) -> Option<i32> {
    let extended = error.sqlstate.parse::<i32>().ok()?;
    Some(extended & 0xff)
}

pub(super) fn is_generic_error(error: &DatabaseErrorInfo) -> bool {
    primary_code(error) == Some(GENERIC)
}

pub(super) fn is_refused_write(error: &DatabaseErrorInfo) -> bool {
    primary_code(error) == Some(READ_ONLY)
}

pub(super) fn is_io_error(error: &DatabaseErrorInfo) -> bool {
    primary_code(error) == Some(IO_ERROR)
}

pub(super) fn is_interruption(error: &sqlx::Error) -> bool {
    let sqlx::Error::Database(error) = error else {
        return false;
    };
    primary_code(&database_error_info(error.as_ref())) == Some(INTERRUPT)
}

/// Errors after which the connection may be unusable, so it must prove it is alive.
pub(super) fn needs_health_check(error: &DatabaseErrorInfo) -> bool {
    matches!(
        primary_code(error),
        Some(IO_ERROR | CORRUPT | NOT_A_DATABASE)
    )
}

pub(super) fn database_error_info(error: &dyn DatabaseError) -> DatabaseErrorInfo {
    let mut info = DatabaseErrorInfo {
        sqlstate: error
            .code()
            .map(|code| code.into_owned())
            .unwrap_or_default(),
        message: error.message().to_owned(),
        detail: None,
        hint: None,
        position: None,
    };
    info.hint = hint_for(&info).map(str::to_owned);
    info
}

fn hint_for(error: &DatabaseErrorInfo) -> Option<&'static str> {
    match primary_code(error)? {
        BUSY => Some(BUSY_HINT),
        READ_ONLY => Some(READ_ONLY_HINT),
        _ => None,
    }
}

/// The only place sqlx errors become `CoreError` (docs/PROJECT.md 3.4).
pub(super) fn map_sqlx_error(error: sqlx::Error) -> CoreError {
    match error {
        sqlx::Error::Database(database_error) => {
            let info = database_error_info(database_error.as_ref());
            match primary_code(&info) {
                Some(CANNOT_OPEN | NOT_A_DATABASE) => CoreError::Connection(info.message),
                _ => CoreError::Database(info),
            }
        }
        sqlx::Error::Io(error) => CoreError::Connection(error.to_string()),
        sqlx::Error::PoolTimedOut => {
            CoreError::Timeout(CoreSentence::AcquiringConnection.english())
        }
        sqlx::Error::PoolClosed => CoreError::Connection(CoreSentence::PoolClosed.english().into()),
        sqlx::Error::WorkerCrashed => {
            CoreError::Connection(CoreSentence::WorkerStopped.english().into())
        }
        sqlx::Error::Configuration(error) => CoreError::Configuration(error.to_string()),
        other => CoreError::Protocol(other.to_string()),
    }
}

/// Every failure to open a file is a connection error that names the file (12.2).
pub(super) fn open_error(path: &Path, error: sqlx::Error) -> CoreError {
    let reason = match error {
        sqlx::Error::Database(database_error) => {
            let info = database_error_info(database_error.as_ref());
            match info.hint {
                Some(hint) => format!("{} ({hint})", info.message),
                None => info.message,
            }
        }
        other => other.to_string(),
    };
    CoreError::Connection(format!(
        "{}{}: {reason}",
        CoreSentence::CannotOpen.english(),
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(code: &str) -> DatabaseErrorInfo {
        DatabaseErrorInfo {
            sqlstate: code.into(),
            message: "m".into(),
            detail: None,
            hint: None,
            position: None,
        }
    }

    #[test]
    fn extended_codes_are_classified_by_their_primary_code() {
        // SQLITE_BUSY_SNAPSHOT, SQLITE_READONLY_DBMOVED, SQLITE_IOERR_READ.
        assert_eq!(hint_for(&info("517")), Some(BUSY_HINT));
        assert_eq!(hint_for(&info("1032")), Some(READ_ONLY_HINT));
        assert!(needs_health_check(&info("266")));
        // SQLITE_CONSTRAINT_UNIQUE
        assert_eq!(hint_for(&info("2067")), None);
        assert!(!needs_health_check(&info("2067")));
    }
}
