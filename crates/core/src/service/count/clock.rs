//! The computer's local time, which a count carries. The standard library has no time zones, so
//! an in-memory SQLite says, as it does for the history.

use dbased_commands::LocalTime;
use sqlx::sqlite::SqliteConnection;
use sqlx::{Connection as _, Row as _};

use crate::CoreError;

const NOW_SQL: &str = "\
    SELECT CAST(strftime('%Y', t) AS INTEGER), CAST(strftime('%m', t) AS INTEGER), \
        CAST(strftime('%d', t) AS INTEGER), CAST(strftime('%H', t) AS INTEGER), \
        CAST(strftime('%M', t) AS INTEGER) \
    FROM (SELECT datetime('now', 'localtime') AS t)";

pub(crate) async fn local_now() -> Result<LocalTime, CoreError> {
    read()
        .await
        .map_err(|error| CoreError::Internal(format!("could not read the local time: {error}")))
}

async fn read() -> Result<LocalTime, sqlx::Error> {
    let mut connection = SqliteConnection::connect("sqlite::memory:").await?;
    let row = sqlx::query(NOW_SQL).fetch_one(&mut connection).await?;
    connection.close().await.ok();
    let part = |index: usize| row.try_get::<i64, _>(index);
    let narrow = |value: i64| u8::try_from(value).unwrap_or_default();
    Ok(LocalTime {
        year: i32::try_from(part(0)?).unwrap_or_default(),
        month: narrow(part(1)?),
        day: narrow(part(2)?),
        hour: narrow(part(3)?),
        minute: narrow(part(4)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn gives_a_date_and_a_time() {
        let now = local_now().await.expect("local time");
        assert!(now.year >= 2026, "{now:?}");
        assert!((1..=12).contains(&now.month) && (1..=31).contains(&now.day));
        assert!(now.hour < 24 && now.minute < 60);
    }
}
