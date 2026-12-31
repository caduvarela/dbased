//! The Columns, Indexes, Keys and Triggers of a table over a real Postgres
//! (docs/PROJECT.md 19.2 and 19.7).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::time::Duration;

use dbased_commands::{
    ColumnDetail, ColumnExtra, DetailObject, DetailSection, DetailUnavailable, Details,
    IndexCondition, IndexDetail, IndexKeyKind, IndexState, KeyDetail, KeyKind, KeyState,
    ObjectSummary, ReferentialAction, RelationKind, RowEstimate, TableName, TriggerDetail,
    TriggerEnabled, TriggerEvent, TriggerTiming,
};
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{CoreError, Driver, DriverFactory};
use secrecy::SecretString;
use sqlx::Connection as _;
use support::details_corpus::{build_base, objects, run_script};
use support::{PASSWORD, TestDatabase};

async fn prepared() -> (TestDatabase, Box<dyn Driver>) {
    let database = TestDatabase::create().await;
    let mut connection = database.connection().await;
    build_base(&mut connection).await;
    for object in objects() {
        run_script(&mut connection, object.setup).await;
    }
    connection.close().await.unwrap();
    let driver = PostgresDriver::connect(database.config()).await.unwrap();
    (database, driver)
}

fn name(schema: &str, table: &str) -> TableName {
    TableName {
        schema: schema.to_owned(),
        name: table.to_owned(),
    }
}

async fn ask(
    driver: &dyn Driver,
    schema: &str,
    table: &str,
    section: DetailSection,
) -> Result<Details, CoreError> {
    let object = DetailObject::Relation(name(schema, table));
    driver.details(&object, section).await
}

async fn columns(
    driver: &dyn Driver,
    schema: &str,
    table: &str,
) -> (ObjectSummary, Vec<ColumnDetail>) {
    match ask(driver, schema, table, DetailSection::Columns).await {
        Ok(Details::Columns { summary, columns }) => (summary, columns),
        other => panic!("columns of {table}: {other:?}"),
    }
}

async fn indexes(driver: &dyn Driver, schema: &str, table: &str) -> Vec<IndexDetail> {
    match ask(driver, schema, table, DetailSection::Indexes).await {
        Ok(Details::Indexes(indexes)) => indexes,
        other => panic!("indexes of {table}: {other:?}"),
    }
}

async fn keys(driver: &dyn Driver, schema: &str, table: &str) -> Details {
    let details = ask(driver, schema, table, DetailSection::Keys)
        .await
        .unwrap();
    assert!(matches!(details, Details::Keys { .. }), "{details:?}");
    details
}

async fn own_keys(driver: &dyn Driver, schema: &str, table: &str) -> Vec<KeyDetail> {
    match keys(driver, schema, table).await {
        Details::Keys { own, .. } => own,
        _ => unreachable!(),
    }
}

async fn triggers(driver: &dyn Driver, schema: &str, table: &str) -> Vec<TriggerDetail> {
    match ask(driver, schema, table, DetailSection::Triggers).await {
        Ok(Details::Triggers(triggers)) => triggers,
        other => panic!("triggers of {table}: {other:?}"),
    }
}

fn column<'a>(columns: &'a [ColumnDetail], wanted: &str) -> &'a ColumnDetail {
    let found = columns.iter().find(|column| column.name == wanted);
    found.unwrap_or_else(|| panic!("no column {wanted}"))
}

fn index<'a>(indexes: &'a [IndexDetail], wanted: &str) -> &'a IndexDetail {
    let found = indexes.iter().find(|index| index.name == wanted);
    found.unwrap_or_else(|| panic!("no index {wanted}"))
}

fn key<'a>(keys: &'a [KeyDetail], wanted: &str) -> &'a KeyDetail {
    let found = keys.iter().find(|key| key.name.as_deref() == Some(wanted));
    found.unwrap_or_else(|| panic!("no key {wanted}"))
}

fn expressions(index: &IndexDetail) -> Vec<(&str, bool)> {
    let columns = index.columns.iter();
    columns
        .map(|column| {
            (
                column.expression.as_deref().unwrap_or(""),
                column.descending,
            )
        })
        .collect()
}

#[tokio::test]
async fn columns_hold_every_field() {
    let (_database, driver) = prepared().await;

    let (summary, found) = columns(driver.as_ref(), "public", "Order").await;

    assert_eq!(summary.kind, RelationKind::Table);
    assert_eq!(
        summary.comment.as_deref(),
        Some("it's the \"orders\" \\ table")
    );
    assert_eq!(summary.owner.as_deref(), Some("dt_owner"));
    assert_eq!(summary.engine, None);
    assert_eq!(summary.partitions, 0);
    assert_eq!(summary.rows, RowEstimate::NotAnalyzed);
    let size = summary.size.unwrap();
    assert!(size.exact && size.index_bytes > 0, "{size:?}");

    let positions: Vec<u32> = found.iter().map(|column| column.position).collect();
    let expected: Vec<u32> = (1..=found.len() as u32).collect();
    assert_eq!(positions, expected, "a dropped column leaves no hole");

    let id = column(&found, "id");
    assert_eq!(id.type_name, "integer");
    assert!(!id.nullable && id.primary_key && !id.foreign_key);
    assert!(id.default.as_deref().unwrap().contains("nextval"));
    let selected = column(&found, "select");
    assert!(selected.primary_key && selected.foreign_key);
    assert_eq!(selected.comment.as_deref(), Some("two\nlines"));
    let region = column(&found, "region");
    assert!(region.nullable && region.foreign_key && !region.primary_key);
    assert_eq!(
        column(&found, "always").extras,
        [ColumnExtra::IdentityAlways]
    );
    assert_eq!(
        column(&found, "countdown").extras,
        [ColumnExtra::IdentityByDefault]
    );
    let doubled = column(&found, "doubled");
    assert_eq!(doubled.default, None);
    assert_eq!(
        doubled.extras,
        [ColumnExtra::Generated {
            expression: Some("\"select\" * 2".to_owned()),
            stored: true,
        }]
    );
    assert_eq!(column(&found, "Mixed Case").collation.as_deref(), Some("C"));
    assert_eq!(
        column(&found, "natural_name").collation.as_deref(),
        Some("Natural")
    );
    assert_eq!(column(&found, "outside").collation, None);
    assert_eq!(column(&found, "code").type_name, "character varying(40)");
    driver.close().await;
}

#[tokio::test]
async fn the_summary_tells_the_kinds_apart() {
    let (database, driver) = prepared().await;
    let mut connection = database.connection().await;
    let fill = "INSERT INTO sales.events (year) SELECT 2025 FROM generate_series(1, 50)";
    run_script(&mut connection, fill).await;

    let (events, _) = columns(driver.as_ref(), "sales", "events").await;
    assert_eq!(events.kind, RelationKind::Partitioned);
    assert_eq!(events.partitions, 3);
    assert_eq!(events.rows, RowEstimate::NotAnalyzed);

    run_script(&mut connection, "ANALYZE").await;
    let (events, _) = columns(driver.as_ref(), "sales", "events").await;
    assert_eq!(events.rows, RowEstimate::About(50));
    assert!(events.size.unwrap().table_bytes > 0);

    let (partition, _) = columns(driver.as_ref(), "sales", "events_2025").await;
    assert_eq!(partition.kind, RelationKind::Partition);
    let (view, found) = columns(driver.as_ref(), "sales", "Big Orders").await;
    assert_eq!(view.kind, RelationKind::View);
    assert_eq!((view.size, view.rows), (None, RowEstimate::Unknown));
    assert_eq!(
        column(&found, "Name").comment.as_deref(),
        Some("view column")
    );
    let (materialized, _) = columns(driver.as_ref(), "sales", "totals").await;
    assert_eq!(materialized.kind, RelationKind::MaterializedView);
    assert!(materialized.size.is_some());
    connection.close().await.unwrap();
    driver.close().await;
}

#[tokio::test]
async fn indexes_hold_every_field() {
    let (_database, driver) = prepared().await;

    let found = indexes(driver.as_ref(), "public", "Order").await;

    let primary = index(&found, "Order pkey");
    assert_eq!(expressions(primary), [("id", false), ("select", false)]);
    assert!(primary.unique);
    assert_eq!(primary.backs, Some(IndexKeyKind::Primary));
    assert_eq!(primary.method.as_deref(), Some("btree"));
    assert_eq!(primary.comment.as_deref(), Some("behind the key"));
    assert!(primary.size_bytes.unwrap() > 0);
    let unique = index(&found, "order_code_key");
    assert_eq!(unique.backs, Some(IndexKeyKind::Unique));
    assert_eq!(unique.included, ["price"]);
    assert_eq!(
        index(&found, "order_during_excl").backs,
        Some(IndexKeyKind::Exclusion)
    );
    let partial = index(&found, "order_partial");
    assert_eq!(
        expressions(partial),
        [("price", true), ("lower(code::text)", false)]
    );
    assert_eq!(
        partial.condition,
        Some(IndexCondition::Text("price IS NOT NULL".to_owned()))
    );
    assert_eq!(partial.backs, None);
    assert!(!partial.unique && partial.states.is_empty());
    assert!(partial.definition.as_deref().unwrap().contains("WHERE"));
    let covering = index(&found, "order_covering");
    assert_eq!(covering.included, ["code", "price"]);
    assert_eq!(index(&found, "order_body").method.as_deref(), Some("gin"));

    let broken = indexes(driver.as_ref(), "sales", "broken").await;
    assert_eq!(index(&broken, "broken_value").states, [IndexState::Invalid]);
    let partitioned = indexes(driver.as_ref(), "sales", "events").await;
    assert!(index(&partitioned, "events_pkey").size_bytes.unwrap() > 0);
    let materialized = indexes(driver.as_ref(), "sales", "totals").await;
    assert_eq!(materialized.len(), 1);
    driver.close().await;
}

#[tokio::test]
async fn keys_keep_the_order_of_their_columns() {
    let (_database, driver) = prepared().await;

    let own = own_keys(driver.as_ref(), "public", "Order").await;

    let primary = key(&own, "Order pkey");
    assert_eq!(primary.kind, KeyKind::Primary);
    assert_eq!(primary.columns, ["id", "select"]);
    assert_eq!(key(&own, "order_code_key").kind, KeyKind::Unique);
    let foreign = key(&own, "order_customer_fkey");
    assert_eq!(foreign.columns, ["select", "region"]);
    assert_eq!(
        foreign.kind,
        KeyKind::Foreign {
            target: name("base", "customer"),
            target_columns: vec!["id".to_owned(), "region".to_owned()],
            on_update: ReferentialAction::Cascade,
            on_delete: ReferentialAction::SetNull,
        }
    );
    assert_eq!(
        key(&own, "order_price_check").kind,
        KeyKind::Check {
            condition: "price >= 0::numeric".to_owned()
        }
    );
    assert!(key(&own, "order_price_check").states.is_empty());
    assert_eq!(
        key(&own, "order_counted_check").states,
        [KeyState::NotValidated]
    );
    let exclusion = &key(&own, "order_during_excl").kind;
    assert!(
        matches!(exclusion, KeyKind::Exclusion { condition } if condition.starts_with("EXCLUDE")),
        "{exclusion:?}"
    );
    driver.close().await;
}

#[tokio::test]
async fn references_leave_out_the_clones_of_partitions() {
    let (_database, driver) = prepared().await;

    let Details::Keys {
        referenced_by,
        limits,
        ..
    } = keys(driver.as_ref(), "sales", "events").await
    else {
        unreachable!()
    };
    assert!(limits.is_empty());
    assert_eq!(referenced_by.len(), 1, "{referenced_by:?}");
    let reference = &referenced_by[0];
    assert_eq!(reference.table, name("sales", "event_notes"));
    assert_eq!(reference.name.as_deref(), Some("event_notes_event_fkey"));
    assert_eq!(reference.columns, ["event", "year", "kind"]);
    assert_eq!(reference.referenced_columns, ["id", "year", "kind"]);
    assert_eq!(reference.on_delete, ReferentialAction::NoAction);

    let notes = own_keys(driver.as_ref(), "sales", "event_notes").await;
    let foreign: Vec<_> = notes
        .iter()
        .filter(|key| matches!(key.kind, KeyKind::Foreign { .. }))
        .collect();
    assert_eq!(foreign.len(), 1, "no clone per partition: {notes:?}");

    let Details::Keys { referenced_by, .. } = keys(driver.as_ref(), "sales", "events_2025").await
    else {
        unreachable!()
    };
    assert!(referenced_by.is_empty(), "{referenced_by:?}");
    let Details::Keys { referenced_by, .. } = keys(driver.as_ref(), "base", "customer").await
    else {
        unreachable!()
    };
    let tables: Vec<&str> = referenced_by
        .iter()
        .map(|reference| reference.table.name.as_str())
        .collect();
    assert_eq!(tables, ["Order", "events", "unchecked"]);
    driver.close().await;
}

#[tokio::test]
async fn triggers_hold_every_field() {
    let (_database, driver) = prepared().await;

    let found = triggers(driver.as_ref(), "public", "Order").await;

    let names: Vec<&str> = found.iter().map(|trigger| trigger.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "order_always",
            "order_before",
            "order_later",
            "order_off",
            "order_replica"
        ]
    );
    let states: Vec<TriggerEnabled> = found.iter().map(|trigger| trigger.enabled).collect();
    use TriggerEnabled::{Always, No, ReplicaOnly, Yes};
    assert_eq!(states, [Always, Yes, Yes, No, ReplicaOnly]);
    let before = &found[1];
    assert_eq!(before.timing, Some(TriggerTiming::Before));
    assert_eq!(
        before.events,
        [TriggerEvent::Update {
            columns: vec!["price".to_owned(), "code".to_owned()]
        }]
    );
    assert_eq!(before.action.as_deref(), Some("base.touch()"));
    assert_eq!(before.from_parent, None);
    assert!(before.definition.as_deref().unwrap().contains("WHEN"));
    assert_eq!(found[3].action.as_deref(), Some("base.touch('a b', 'c')"));
    assert_eq!(
        found[3].events,
        [TriggerEvent::Insert, TriggerEvent::Delete]
    );

    let cloned = triggers(driver.as_ref(), "sales", "events_2025").await;
    assert_eq!(cloned.len(), 1);
    assert_eq!(cloned[0].from_parent, Some(name("sales", "events")));
    assert_eq!(cloned[0].enabled, No);
    let view = triggers(driver.as_ref(), "sales", "Big Orders").await;
    assert_eq!(view[0].timing, Some(TriggerTiming::InsteadOf));
    driver.close().await;
}

#[tokio::test]
async fn what_cannot_apply_says_so_and_what_is_gone_fails() {
    let (_database, driver) = prepared().await;
    let driver = driver.as_ref();
    let not_applicable = Details::Unavailable(DetailUnavailable::NotApplicable);

    let view_keys = ask(driver, "sales", "Big Orders", DetailSection::Keys).await;
    assert_eq!(view_keys.unwrap(), not_applicable);
    let view_indexes = ask(driver, "sales", "Big Orders", DetailSection::Indexes).await;
    assert_eq!(view_indexes.unwrap(), not_applicable);
    let triggers = ask(driver, "sales", "totals", DetailSection::Triggers).await;
    assert_eq!(triggers.unwrap(), not_applicable);
    for section in [DetailSection::Columns, DetailSection::Ddl] {
        let gone = ask(driver, "sales", "Missing", section).await;
        assert!(
            matches!(&gone, Err(CoreError::Database(info)) if info.sqlstate == "42P01"),
            "{gone:?}"
        );
    }
    driver.close().await;
}

#[tokio::test]
async fn a_user_without_rights_gets_the_same_lists() {
    let (database, driver) = prepared().await;
    let mut config = database.config();
    config.user = "dt_reader".to_owned();
    config.password = SecretString::from(PASSWORD);
    // @NOTE: `dt_reader` has no right on this table, not even `USAGE` on its schema.
    let reader = PostgresDriver::connect(config).await.unwrap();

    for section in [
        DetailSection::Columns,
        DetailSection::Indexes,
        DetailSection::Keys,
        DetailSection::Triggers,
    ] {
        let owners = ask(driver.as_ref(), "sales", "events", section).await;
        let readers = ask(reader.as_ref(), "sales", "events", section).await;
        assert_eq!(readers.unwrap(), owners.unwrap(), "{section:?}");
    }
    reader.close().await;
    driver.close().await;
}

#[tokio::test]
async fn a_locked_table_fails_after_the_timeout_and_only_the_size_is_optional() {
    let (database, driver) = prepared().await;
    let mut other = database.connection().await;
    run_script(
        &mut other,
        "BEGIN; LOCK TABLE public.\"Order\", base.log IN ACCESS EXCLUSIVE MODE",
    )
    .await;

    // @NOTE: defaults are deparsed under the lock of the table; `base.log` has none.
    let limit = Duration::from_secs(30);
    let waiting = ask(driver.as_ref(), "public", "Order", DetailSection::Columns);
    let failed = tokio::time::timeout(limit, waiting).await.unwrap();
    assert!(
        matches!(&failed, Err(CoreError::Database(info)) if info.sqlstate == "55P03"),
        "{failed:?}"
    );
    let waiting = columns(driver.as_ref(), "base", "log");
    let (summary, found) = tokio::time::timeout(limit, waiting).await.unwrap();
    assert_eq!(summary.size, None);
    assert_eq!(found.len(), 1);
    other.close().await.unwrap();
    driver.close().await;
}
