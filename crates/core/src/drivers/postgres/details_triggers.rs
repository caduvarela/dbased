//! Triggers (docs/PROJECT.md 19.2). The server's own, for foreign keys, are left out.

use dbased_commands::{
    Details, TableName, TriggerDetail, TriggerEnabled, TriggerEvent, TriggerTiming,
};
use sqlx::postgres::{PgPool, PgRow};

use super::details::{Relation, begin_read, column, letter};
use super::errors::map_sqlx_error;
use crate::CoreError;

const BEFORE: i32 = 2;
const INSERT: i32 = 4;
const DELETE: i32 = 8;
const UPDATE: i32 = 16;
const TRUNCATE: i32 = 32;
const INSTEAD: i32 = 64;

// @NOTE: before Postgres 15 the clone of a partitioned table's trigger is marked internal.
const TRIGGERS_SQL: &str = "\
    SELECT t.tgname::text AS name, t.tgtype::int4 AS kind, t.tgenabled::text AS enabled, \
        ARRAY(SELECT a.attname::text FROM unnest(t.tgattr::int2[]) WITH ORDINALITY k(attnum, place) \
            JOIN pg_attribute a ON a.attrelid = t.tgrelid AND a.attnum = k.attnum \
            ORDER BY k.place) AS update_columns, \
        pg_get_triggerdef(t.oid, true) AS definition, \
        n.nspname::text AS parent_schema, c.relname::text AS parent_name \
    FROM pg_trigger t \
    LEFT JOIN pg_trigger p ON p.oid = t.tgparentid \
    LEFT JOIN pg_class c ON c.oid = p.tgrelid \
    LEFT JOIN pg_namespace n ON n.oid = c.relnamespace \
    WHERE t.tgrelid = $1 AND (NOT t.tgisinternal \
        OR (t.tgparentid <> 0 AND t.tgconstraint = 0)) \
    ORDER BY t.tgname";

pub(super) async fn load(pool: &PgPool, relation: &Relation) -> Result<Details, CoreError> {
    let mut transaction = begin_read(pool).await?;
    let rows = sqlx::query(TRIGGERS_SQL)
        .bind(relation.oid)
        .fetch_all(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
    transaction.commit().await.map_err(map_sqlx_error)?;
    let triggers = rows.iter().map(trigger_detail).collect::<Result<_, _>>()?;
    Ok(Details::Triggers(triggers))
}

fn trigger_detail(row: &PgRow) -> Result<TriggerDetail, CoreError> {
    let kind: i32 = column(row, "kind")?;
    let definition: String = column(row, "definition")?;
    let parent_schema: Option<String> = column(row, "parent_schema")?;
    let parent_name: Option<String> = column(row, "parent_name")?;
    let enabled = match letter(row, "enabled")? {
        'D' => TriggerEnabled::No,
        'R' => TriggerEnabled::ReplicaOnly,
        'A' => TriggerEnabled::Always,
        _ => TriggerEnabled::Yes,
    };
    Ok(TriggerDetail {
        name: column(row, "name")?,
        timing: Some(timing(kind)),
        events: events(kind, column(row, "update_columns")?),
        action: action_of(&definition),
        enabled,
        from_parent: parent_schema
            .zip(parent_name)
            .map(|(schema, name)| TableName { schema, name }),
        definition: Some(definition),
    })
}

fn timing(kind: i32) -> TriggerTiming {
    if kind & INSTEAD != 0 {
        TriggerTiming::InsteadOf
    } else if kind & BEFORE != 0 {
        TriggerTiming::Before
    } else {
        TriggerTiming::After
    }
}

fn events(kind: i32, update_columns: Vec<String>) -> Vec<TriggerEvent> {
    let mut events = Vec::new();
    if kind & INSERT != 0 {
        events.push(TriggerEvent::Insert);
    }
    if kind & UPDATE != 0 {
        events.push(TriggerEvent::Update {
            columns: update_columns,
        });
    }
    if kind & DELETE != 0 {
        events.push(TriggerEvent::Delete);
    }
    if kind & TRUNCATE != 0 {
        events.push(TriggerEvent::Truncate);
    }
    events
}

/// The function call of the definition, in one line.
fn action_of(definition: &str) -> Option<String> {
    let (_, call) = definition
        .split_once("EXECUTE FUNCTION ")
        .or_else(|| definition.split_once("EXECUTE PROCEDURE "))?;
    Some(call.split_whitespace().collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_bits_of_a_trigger() {
        assert_eq!(timing(BEFORE | INSERT), TriggerTiming::Before);
        assert_eq!(timing(DELETE), TriggerTiming::After);
        assert_eq!(timing(INSTEAD | UPDATE), TriggerTiming::InsteadOf);
        let both = events(INSERT | UPDATE, vec!["a".to_owned()]);
        let update = TriggerEvent::Update {
            columns: vec!["a".to_owned()],
        };
        assert_eq!(both, [TriggerEvent::Insert, update]);
    }

    #[test]
    fn the_action_is_the_call_of_the_definition() {
        let definition = "CREATE TRIGGER t BEFORE INSERT ON x FOR EACH ROW EXECUTE FUNCTION f('a')";

        assert_eq!(action_of(definition).as_deref(), Some("f('a')"));
    }
}
