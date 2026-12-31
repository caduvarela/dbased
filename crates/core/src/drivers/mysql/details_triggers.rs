//! The triggers of a table, and whether the user is shown them at all (docs/PROJECT.md 19.7).

use dbased_commands::{
    DetailUnavailable, Details, TriggerDetail, TriggerEnabled, TriggerEvent, TriggerTiming,
};
use sqlx::mysql::{MySql, MySqlRow};
use sqlx::{MySqlConnection, QueryBuilder};

use super::details_grants::allow_triggers;
use super::details_text::{one_line, shown_text};
use super::errors::map_sqlx_error;
use super::quote_identifier;
use crate::{CoreError, TableRef};

pub(super) struct Trigger {
    name: String,
    timing: String,
    event: String,
    body: String,
}

/// What `SHOW CREATE TRIGGER` answers.
pub(super) struct TriggerSource {
    pub(super) statement: String,
    pub(super) sql_mode: String,
}

/// In the order in which creating them again keeps their `ACTION_ORDER`. `None`: the database
/// does not show the triggers of this table to this user, which looks like having none.
pub(super) async fn visible_triggers(
    connection: &mut MySqlConnection,
    table: &TableRef,
) -> Result<Option<Vec<Trigger>>, CoreError> {
    let rows = sqlx::query_as::<_, (String, String, String, String)>(
        "SELECT CAST(TRIGGER_NAME AS CHAR), CAST(ACTION_TIMING AS CHAR), \
             CAST(EVENT_MANIPULATION AS CHAR), CAST(ACTION_STATEMENT AS CHAR) \
         FROM information_schema.TRIGGERS \
         WHERE EVENT_OBJECT_SCHEMA = ? AND EVENT_OBJECT_TABLE = ? \
         ORDER BY EVENT_MANIPULATION, ACTION_TIMING, ACTION_ORDER",
    )
    .bind(&table.schema)
    .bind(&table.name)
    .fetch_all(&mut *connection)
    .await
    .map_err(map_sqlx_error)?;
    if rows.is_empty() && !allow_triggers(&grants(connection).await?, table) {
        return Ok(None);
    }
    let triggers = rows.into_iter().map(|(name, timing, event, body)| Trigger {
        name,
        timing,
        event,
        body,
    });
    Ok(Some(triggers.collect()))
}

// @NOTE: includes what the active roles give.
pub(super) async fn grants(connection: &mut MySqlConnection) -> Result<Vec<String>, CoreError> {
    let rows: Vec<MySqlRow> = sqlx::raw_sql("SHOW GRANTS")
        .fetch_all(connection)
        .await
        .map_err(map_sqlx_error)?;
    let mut grants = Vec::with_capacity(rows.len());
    for row in &rows {
        grants.extend(shown_text(row, 0)?);
    }
    Ok(grants)
}

pub(super) async fn source(
    connection: &mut MySqlConnection,
    table: &TableRef,
    trigger: &Trigger,
) -> Result<(String, TriggerSource), CoreError> {
    let mut builder = QueryBuilder::<MySql>::new("SHOW CREATE TRIGGER ");
    builder.push(quote_identifier(&table.schema));
    builder.push(".");
    builder.push(quote_identifier(&trigger.name));
    let row = builder
        .build()
        .fetch_one(connection)
        .await
        .map_err(map_sqlx_error)?;
    let source = TriggerSource {
        sql_mode: shown_text(&row, 1)?.unwrap_or_default(),
        statement: shown_text(&row, 2)?.unwrap_or_default(),
    };
    Ok((trigger.name.clone(), source))
}

pub(super) async fn triggers(
    connection: &mut MySqlConnection,
    table: &TableRef,
) -> Result<Details, CoreError> {
    let Some(triggers) = visible_triggers(connection, table).await? else {
        return Ok(Details::Unavailable(DetailUnavailable::TriggersHidden));
    };
    let mut details = Vec::with_capacity(triggers.len());
    for trigger in triggers {
        let (_, source) = source(connection, table, &trigger).await?;
        details.push(trigger_detail(trigger, source.statement));
    }
    Ok(Details::Triggers(details))
}

fn trigger_detail(trigger: Trigger, definition: String) -> TriggerDetail {
    let timing = match trigger.timing.as_str() {
        "BEFORE" => Some(TriggerTiming::Before),
        "AFTER" => Some(TriggerTiming::After),
        _ => None,
    };
    let event = match trigger.event.as_str() {
        "INSERT" => Some(TriggerEvent::Insert),
        "UPDATE" => Some(TriggerEvent::Update {
            columns: Vec::new(),
        }),
        "DELETE" => Some(TriggerEvent::Delete),
        _ => None,
    };
    TriggerDetail {
        name: trigger.name,
        timing,
        events: event.into_iter().collect(),
        action: Some(one_line(&trigger.body)),
        enabled: TriggerEnabled::Yes,
        from_parent: None,
        definition: Some(definition),
    }
}
