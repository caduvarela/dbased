//! What a failed count says: the server saw the statement inside DBased's subquery, which the
//! user did not type.

use dbased_commands::DatabaseKind;

use crate::user_sql::COUNT_PREFIX;
use crate::{CoreError, DatabaseErrorInfo};

/// MySQL error 1060, carried in `detail` (the driver has no field for the number).
const MYSQL_DUPLICATE_COLUMN: &str = "MySQL error 1060";

pub(super) fn explain(error: CoreError, kind: DatabaseKind) -> CoreError {
    let CoreError::Database(info) = error else {
        return error;
    };
    CoreError::Database(explain_database(info, kind))
}

fn explain_database(mut info: DatabaseErrorInfo, kind: DatabaseKind) -> DatabaseErrorInfo {
    let duplicate =
        kind == DatabaseKind::MySql && info.detail.as_deref() == Some(MYSQL_DUPLICATE_COLUMN);
    if duplicate {
        info.message = format!(
            "MySQL cannot count a query with two columns of one name; give one of them another \
             name with AS ({})",
            info.message
        );
    }
    // @NOTE: a position counts characters of the text that was sent, and the editor marks the
    // one the user typed.
    let prefix = u32::try_from(COUNT_PREFIX.chars().count()).unwrap_or(u32::MAX);
    info.position = info
        .position
        .and_then(|position| position.checked_sub(prefix))
        .filter(|position| *position > 0);
    info
}
