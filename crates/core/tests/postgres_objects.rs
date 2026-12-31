//! The triggers, sequences and roles of the tree and their DDL over a real Postgres
//! (docs/PROJECT.md 33.2).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_commands::{DdlNote, ListLimit, MetadataItemKind, MetadataNode, ServerKind};
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{Driver, DriverFactory};
use dbased_sql::{Dialect, split_statements};
use secrecy::SecretString;
use sqlx::{AssertSqlSafe, Connection as _, PgConnection};
use support::objects::{
    can_log_in, ddl, events, events_of, list, measure, names, role, sequence, sequences, trigger,
    triggers,
};
use support::portions::server_settings;
use support::{PASSWORD, TestDatabase};

async fn run(connection: &mut PgConnection, sql: &str) {
    sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
        .execute(connection)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

async fn run_script(connection: &mut PgConnection, script: &str) {
    for statement in split_statements(script, Dialect::Postgres) {
        let text = &script[statement.span.start..statement.span.end];
        run(connection, text).await;
    }
}

const BASE: &str = "\
    CREATE SCHEMA shop; \
    CREATE FUNCTION shop.touch() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END'; \
    CREATE TABLE shop.items (id int, note text); \
    CREATE TABLE shop.parted (id int) PARTITION BY RANGE (id); \
    CREATE TABLE shop.parted_1 PARTITION OF shop.parted FOR VALUES FROM (0) TO (10); \
    CREATE VIEW shop.open_items AS SELECT * FROM shop.items;";

const OBJECTS: &str = "\
    CREATE TRIGGER \"Stamp it\" BEFORE UPDATE OF note ON shop.items FOR EACH ROW \
        WHEN (old.note IS DISTINCT FROM new.note) EXECUTE FUNCTION shop.touch(); \
    COMMENT ON TRIGGER \"Stamp it\" ON shop.items IS 'it''s a \\ comment'; \
    CREATE TRIGGER off_duty AFTER INSERT ON shop.items FOR EACH ROW \
        EXECUTE FUNCTION shop.touch(); \
    ALTER TABLE shop.items DISABLE TRIGGER off_duty; \
    CREATE TRIGGER through INSTEAD OF INSERT ON shop.open_items FOR EACH ROW \
        EXECUTE FUNCTION shop.touch(); \
    CREATE TRIGGER every_part AFTER INSERT ON shop.parted FOR EACH ROW \
        EXECUTE FUNCTION shop.touch(); \
    CREATE SEQUENCE shop.down AS smallint INCREMENT BY -5 MINVALUE -100 MAXVALUE 100 \
        START WITH 50 CACHE 3 CYCLE; \
    COMMENT ON SEQUENCE shop.down IS 'counts down'; \
    CREATE UNLOGGED SEQUENCE shop.\"Scratch\"; \
    CREATE SEQUENCE shop.items_numbers; \
    ALTER SEQUENCE shop.items_numbers OWNED BY shop.items.id; \
    CREATE TABLE shop.counted (id serial, other int GENERATED ALWAYS AS IDENTITY);";

async fn database_with(scripts: &[&str]) -> (TestDatabase, PgConnection) {
    let database = TestDatabase::create().await;
    let mut connection = database.connection().await;
    for script in scripts {
        run_script(&mut connection, script).await;
    }
    (database, connection)
}

async fn driver_of(database: &TestDatabase) -> Box<dyn Driver> {
    PostgresDriver::connect(database.config()).await.unwrap()
}

#[tokio::test]
async fn the_lists_hold_what_the_schema_has() {
    let (database, admin) = database_with(&[BASE, OBJECTS]).await;
    let driver = driver_of(&database).await;

    let found = list(driver.as_ref(), &triggers("shop")).await;
    assert_eq!(
        names(&found),
        ["Stamp it", "every_part", "off_duty", "through"]
    );
    let table = |table: &str| MetadataItemKind::Trigger {
        table: table.to_owned(),
    };
    assert_eq!(found.items[1].kind, table("parted"));
    assert_eq!(found.limits, []);

    let found = list(driver.as_ref(), &sequences("shop")).await;
    assert_eq!(
        names(&found),
        [
            "Scratch",
            "counted_id_seq",
            "counted_other_seq",
            "down",
            "items_numbers"
        ]
    );
    let owners: Vec<_> = found
        .items
        .iter()
        .map(|item| match &item.kind {
            MetadataItemKind::Sequence { owned_by } => owned_by.as_deref(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        owners,
        [
            None,
            Some("counted.id"),
            Some("counted.other"),
            None,
            Some("items.id")
        ]
    );

    assert_eq!(list(driver.as_ref(), &events("shop")).await.items, []);
    assert_eq!(list(driver.as_ref(), &triggers("nowhere")).await.items, []);

    let cut = driver.list_objects(&sequences("shop"), 2).await.unwrap();
    assert_eq!(cut.items.len(), 2);
    assert_eq!(cut.limits, [ListLimit::Cut { shown: 2 }]);
    let exact = driver.list_objects(&sequences("shop"), 5).await.unwrap();
    assert_eq!(exact.limits, []);

    driver.close().await;
    admin.close().await.unwrap();
}

#[tokio::test]
async fn the_text_of_a_trigger_and_a_sequence_creates_them_again() {
    let (database, admin) = database_with(&[BASE, OBJECTS]).await;
    let (copy, mut copy_admin) = database_with(&[BASE]).await;
    run(
        &mut copy_admin,
        "CREATE TABLE shop.counted (id int, other int)",
    )
    .await;
    let driver = driver_of(&database).await;
    let copy_driver = driver_of(&copy).await;

    let objects = [
        trigger("shop", "items", "Stamp it"),
        trigger("shop", "items", "off_duty"),
        trigger("shop", "open_items", "through"),
        trigger("shop", "parted", "every_part"),
        sequence("shop", "down"),
        sequence("shop", "Scratch"),
        sequence("shop", "items_numbers"),
    ];
    for object in &objects {
        let original = ddl(driver.as_ref(), object).await;
        assert_eq!(original.gaps, [], "{object:?}");
        run_script(&mut copy_admin, &original.sql).await;
        let again = ddl(copy_driver.as_ref(), object).await;
        assert_eq!(again.sql, original.sql, "{object:?}");
    }

    let disabled = ddl(driver.as_ref(), &objects[1]).await.sql;
    assert!(disabled.contains("DISABLE TRIGGER off_duty"), "{disabled}");
    let down = ddl(driver.as_ref(), &objects[4]).await.sql;
    for part in [
        "AS smallint",
        "START WITH 50 INCREMENT BY -5 MINVALUE -100 MAXVALUE 100 CACHE 3 CYCLE",
        "COMMENT ON SEQUENCE shop.down IS 'counts down';",
        "-- Last value: none, it was not used yet",
    ] {
        assert!(down.contains(part), "{down}");
    }
    let identity = ddl(driver.as_ref(), &sequence("shop", "counted_other_seq")).await;
    assert!(
        identity
            .sql
            .starts_with("-- The sequence of the identity column other of shop.counted"),
        "{}",
        identity.sql
    );
    assert!(!identity.sql.contains("OWNED BY"), "{}", identity.sql);

    for gone in [
        trigger("shop", "items", "nothing"),
        sequence("shop", "nothing"),
        role("nobody_here", None),
    ] {
        let failed = driver
            .details(&gone, dbased_commands::DetailSection::Ddl)
            .await;
        assert!(failed.is_err(), "{gone:?}");
    }
    driver.close().await;
    copy_driver.close().await;
    admin.close().await.unwrap();
    copy_admin.close().await.unwrap();
}

/// A role name no other test of the shared server uses.
fn unique(database: &TestDatabase, prefix: &str) -> String {
    format!("{prefix}_{}", database.name)
}

#[tokio::test]
async fn a_user_without_rights_gets_the_lists_and_is_told_what_is_hidden() {
    let (database, mut admin) = database_with(&[BASE, OBJECTS]).await;
    let weak = unique(&database, "weak");
    run(
        &mut admin,
        &format!("CREATE ROLE {weak} LOGIN PASSWORD '{PASSWORD}'"),
    )
    .await;
    run(&mut admin, "SELECT nextval('shop.items_numbers')").await;
    let mut config = database.config();
    config.user = weak.clone();
    config.password = SecretString::from(PASSWORD);
    let driver = PostgresDriver::connect(config).await.unwrap();

    assert_eq!(
        list(driver.as_ref(), &triggers("shop")).await.items.len(),
        4
    );
    assert_eq!(
        list(driver.as_ref(), &sequences("shop")).await.items.len(),
        5
    );
    let roles = list(driver.as_ref(), &MetadataNode::Roles).await;
    assert!(names(&roles).contains(&weak.as_str()));
    assert!(!names(&roles).iter().any(|name| name.starts_with("pg_")));
    let hidden = ddl(driver.as_ref(), &sequence("shop", "items_numbers")).await;
    assert_eq!(hidden.notes, [DdlNote::LastValueHidden]);
    assert!(hidden.sql.contains("-- Last value: not available"));
    ddl(driver.as_ref(), &trigger("shop", "items", "Stamp it")).await;
    ddl(driver.as_ref(), &role("postgres", None)).await;
    driver.close().await;

    let owner = driver_of(&database).await;
    let shown = ddl(owner.as_ref(), &sequence("shop", "items_numbers")).await;
    assert!(shown.sql.contains("-- Last value: 1"), "{}", shown.sql);
    assert_eq!(shown.notes, []);
    owner.close().await;
    admin.close().await.unwrap();
}

#[tokio::test]
async fn a_role_is_described_without_its_password_or_settings() {
    let (database, mut admin) = database_with(&[]).await;
    let (group, member) = (unique(&database, "group"), unique(&database, "member"));
    let secret = "s3cret-of-the-role";
    run_script(
        &mut admin,
        &format!(
            "CREATE ROLE {group}; \
             CREATE ROLE {member} LOGIN CREATEDB PASSWORD '{secret}' CONNECTION LIMIT 4 \
                 VALID UNTIL '2040-01-02 03:04:05+00'; \
             GRANT {group} TO {member} WITH ADMIN OPTION; \
             ALTER ROLE {member} SET application_name = 'setting-value-one'; \
             ALTER ROLE {member} IN DATABASE {} SET statement_timeout = 12345; \
             COMMENT ON ROLE {member} IS 'for the tests';",
            database.name
        ),
    )
    .await;
    let hash: String = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT rolpassword FROM pg_authid WHERE rolname = '{member}'"
    )))
    .fetch_one(&mut admin)
    .await
    .unwrap();
    let driver = driver_of(&database).await;

    let roles = list(driver.as_ref(), &MetadataNode::Roles).await;
    let listed = |wanted: &str| {
        let found = roles.items.iter().find(|item| item.name == wanted);
        can_log_in(found.unwrap())
    };
    assert!(listed(&member));
    assert!(!listed(&group));

    let shown = ddl(driver.as_ref(), &role(&member, None)).await;
    assert_eq!(
        shown.notes,
        [DdlNote::PasswordNotShown, DdlNote::RoleSettings(2)]
    );
    for part in [
        "LOGIN NOSUPERUSER CREATEDB NOCREATEROLE INHERIT NOREPLICATION NOBYPASSRLS \
         CONNECTION LIMIT 4 VALID UNTIL '2040-01-02",
        &format!("GRANT {group} TO {member} WITH ADMIN"),
        "-- The password is not shown",
        "-- This role has 2 settings",
        "'for the tests'",
    ] {
        assert!(shown.sql.contains(part), "{part}: {}", shown.sql);
    }

    let again = shown.sql.replace(&member, &format!("{member}_again"));
    run_script(&mut admin, &again).await;

    let settings = server_settings(
        ServerKind::Postgres,
        database.server.port,
        "postgres",
        &database.name,
    );
    let seen = events_of(settings, PASSWORD, MetadataNode::Roles, role(&member, None)).await;
    for hidden in [secret, &hash, "SCRAM-SHA-256", "setting-value-one", "12345"] {
        assert!(!seen.contains(hidden), "{hidden} in {seen}");
    }
    driver.close().await;
    admin.close().await.unwrap();
}

#[tokio::test]
#[ignore = "a measurement"]
async fn the_lists_of_ten_thousand_objects() {
    let (database, mut admin) = database_with(&[BASE]).await;
    run(
        &mut admin,
        "DO $$ BEGIN \
         FOR i IN 1..1000 LOOP \
             EXECUTE format('CREATE TABLE shop.t%s (id int)', i); \
         END LOOP; END $$",
    )
    .await;
    run(
        &mut admin,
        "DO $$ BEGIN \
         FOR i IN 1..10000 LOOP \
             EXECUTE format('CREATE TRIGGER g%s AFTER INSERT ON shop.t%s FOR EACH ROW \
                 EXECUTE FUNCTION shop.touch()', i, 1 + i % 1000); \
         END LOOP; END $$",
    )
    .await;
    for batch in 0..10 {
        run(
            &mut admin,
            &format!(
                "DO $$ BEGIN FOR i IN 1..1000 LOOP \
                 EXECUTE format('CREATE SEQUENCE shop.s{batch}_%s', i); \
                 EXECUTE format('CREATE ROLE m_{}_{batch}_%s', i); \
                 END LOOP; END $$",
                database.name
            ),
        )
        .await;
    }
    run(&mut admin, "ANALYZE").await;
    let driver = driver_of(&database).await;

    measure(driver.as_ref(), "postgres triggers", &triggers("shop")).await;
    measure(driver.as_ref(), "postgres sequences", &sequences("shop")).await;
    measure(driver.as_ref(), "postgres roles", &MetadataNode::Roles).await;
    driver.close().await;
    admin.close().await.unwrap();
}
