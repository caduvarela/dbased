//! What the MySQL table details say to users with few rights (docs/PROJECT.md 19.7), and to a
//! table another session is altering (19.3).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::time::Duration;

use dbased_commands::{DdlGap, DetailSection, DetailUnavailable, Details};
use dbased_core::{CoreError, Driver};
use sqlx::Connection as _;
use support::mysql::TestDatabase;
use support::mysql_details::{
    create_user, ddl, details, driver_of, plain_connection, relation, routine, run, run_all,
};

async fn corpus() -> TestDatabase {
    let database = TestDatabase::create().await;
    run_all(
        &database,
        &[
            "CREATE TABLE guarded (id INT PRIMARY KEY, a INT)",
            "CREATE TRIGGER stamp BEFORE INSERT ON guarded FOR EACH ROW SET NEW.a = 1",
            "CREATE TABLE quiet (id INT PRIMARY KEY)",
            "CREATE TABLE near (id INT, FOREIGN KEY (id) REFERENCES quiet (id))",
            "CREATE TABLE far (id INT, FOREIGN KEY (id) REFERENCES quiet (id))",
            "CREATE VIEW everyone AS SELECT id FROM quiet",
            "CREATE FUNCTION twice(a INT) RETURNS INT DETERMINISTIC RETURN a * 2",
            "CREATE PROCEDURE idle() SELECT 1",
        ],
    )
    .await;
    database
}

async fn triggers(driver: &dyn Driver, database: &TestDatabase, table: &str) -> Details {
    let object = relation(database, table);
    details(driver, &object, DetailSection::Triggers)
        .await
        .unwrap()
}

fn hidden() -> Details {
    Details::Unavailable(DetailUnavailable::TriggersHidden)
}

#[tokio::test]
async fn without_the_trigger_right_the_triggers_are_hidden_not_absent() {
    let database = corpus().await;
    let user = create_user(
        &database,
        "reader",
        &["GRANT SELECT ON `{database}`.* TO {user}"],
    )
    .await;
    let driver = driver_of(&database, &user).await;

    for table in ["guarded", "quiet"] {
        assert_eq!(triggers(driver.as_ref(), &database, table).await, hidden());
    }
    let ddl = ddl(driver.as_ref(), &relation(&database, "guarded")).await;

    assert_eq!(ddl.gaps, [DdlGap::TriggersHidden]);
    let header = format!(
        "-- INCOMPLETE: this does not recreate everything `{}`.`guarded` has. Missing:\n\
         --   triggers: the database does not show them to this user\nCREATE TABLE",
        database.name
    );
    assert!(ddl.sql.starts_with(&header), "{}", ddl.sql);
    driver.close().await;
}

/// A user whose grant covers the trigger right sees an empty list as empty.
async fn assert_sees_triggers(database: &TestDatabase, suffix: &str, grants: &[&str]) {
    let user = create_user(database, suffix, grants).await;
    let driver = driver_of(database, &user).await;

    let empty = triggers(driver.as_ref(), database, "quiet").await;
    assert_eq!(empty, Details::Triggers(Vec::new()), "{suffix}");
    let ddl = ddl(driver.as_ref(), &relation(database, "quiet")).await;
    assert_eq!(ddl.gaps, [], "{suffix}");
    driver.close().await;
}

#[tokio::test]
async fn the_trigger_right_on_the_schema_or_the_table_counts() {
    let database = corpus().await;
    // @NOTE: the test database's name has underscores, so this is an escaped pattern.
    let escaped = database.name.replace('_', "\\_");
    let schema_grant = format!("GRANT SELECT, TRIGGER ON `{escaped}`.* TO {{user}}");

    assert_sees_triggers(&database, "schema", &[&schema_grant]).await;
    assert_sees_triggers(
        &database,
        "table",
        &["GRANT SELECT, TRIGGER ON `{database}`.`quiet` TO {user}"],
    )
    .await;
}

#[tokio::test]
async fn the_trigger_right_through_a_role_counts() {
    let database = corpus().await;
    let role = format!("role{}", database.name.trim_start_matches("test"));
    let create = format!("CREATE ROLE '{role}'");
    let give = format!("GRANT SELECT, TRIGGER ON `{{database}}`.* TO '{role}'");
    let join = format!("GRANT '{role}' TO {{user}}");
    let activate = format!("SET DEFAULT ROLE '{role}' TO {{user}}");

    assert_sees_triggers(&database, "member", &[&create, &give, &join, &activate]).await;
}

// @NOTE: the pattern gives the right, but cannot be told from one that does not.
#[tokio::test]
async fn a_wider_schema_pattern_does_not_count() {
    let database = corpus().await;
    let grant = format!(
        "GRANT SELECT, TRIGGER ON `{}%`.* TO {{user}}",
        database.name
    );
    let user = create_user(&database, "wide", &[&grant]).await;
    let driver = driver_of(&database, &user).await;

    assert_eq!(
        triggers(driver.as_ref(), &database, "quiet").await,
        hidden()
    );
    let listed = triggers(driver.as_ref(), &database, "guarded").await;
    assert!(matches!(listed, Details::Triggers(found) if found.len() == 1));
    driver.close().await;
}

#[tokio::test]
async fn a_view_without_the_show_view_right_answers_the_servers_refusal() {
    let database = corpus().await;
    let user = create_user(
        &database,
        "viewer",
        &["GRANT SELECT ON `{database}`.`everyone` TO {user}"],
    )
    .await;
    let driver = driver_of(&database, &user).await;

    let object = relation(&database, "everyone");
    let answer = details(driver.as_ref(), &object, DetailSection::Ddl).await;

    let Err(CoreError::Database(info)) = answer else {
        panic!("expected a refusal, got {answer:?}");
    };
    assert_eq!(info.detail.as_deref(), Some("MySQL error 1142"));
    driver.close().await;
}

#[tokio::test]
async fn a_routine_that_may_only_be_executed_has_a_hidden_source() {
    let database = corpus().await;
    let user = create_user(
        &database,
        "runner",
        &["GRANT EXECUTE ON `{database}`.* TO {user}"],
    )
    .await;
    let driver = driver_of(&database, &user).await;

    for (name, procedure) in [("twice", false), ("idle", true)] {
        let object = routine(&database, name, procedure);
        let answer = details(driver.as_ref(), &object, DetailSection::Ddl).await;
        assert_eq!(
            answer.unwrap(),
            Details::Unavailable(DetailUnavailable::SourceHidden)
        );
    }
    driver.close().await;
}

#[tokio::test]
async fn referenced_by_lists_only_the_tables_the_user_has_access_to() {
    let database = corpus().await;
    let user = create_user(
        &database,
        "partial",
        &[
            "GRANT SELECT ON `{database}`.`quiet` TO {user}",
            "GRANT SELECT ON `{database}`.`near` TO {user}",
        ],
    )
    .await;
    let driver = driver_of(&database, &user).await;

    let object = relation(&database, "quiet");
    let answer = details(driver.as_ref(), &object, DetailSection::Keys).await;

    let Ok(Details::Keys { referenced_by, .. }) = answer else {
        panic!("expected keys, got {answer:?}");
    };
    let tables: Vec<&str> = referenced_by
        .iter()
        .map(|reference| reference.table.name.as_str())
        .collect();
    assert_eq!(tables, ["near"]);
    driver.close().await;
}

/// A session variable of the one pooled connection of `user`.
async fn pooled_variable(database: &TestDatabase, user: &str, variable: &str) -> String {
    let mut admin = database.admin().await;
    let value = sqlx::query_scalar::<_, String>(
        "SELECT CAST(v.VARIABLE_VALUE AS CHAR) FROM performance_schema.variables_by_thread v \
         JOIN performance_schema.threads t ON t.THREAD_ID = v.THREAD_ID \
         WHERE t.PROCESSLIST_USER = ? AND v.VARIABLE_NAME = ?",
    )
    .bind(user)
    .bind(variable)
    .fetch_one(&mut admin)
    .await
    .expect("one pooled connection");
    admin.close().await.ok();
    value
}

async fn wait_for_a_waiting_alter(database: &TestDatabase) {
    let mut admin = database.admin().await;
    for _ in 0..600 {
        let waiting = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM information_schema.PROCESSLIST \
             WHERE DB = ? AND STATE = 'Waiting for table metadata lock'",
        )
        .bind(&database.name)
        .fetch_one(&mut admin)
        .await
        .expect("processlist");
        if waiting > 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the ALTER never waited");
}

#[tokio::test]
async fn a_waiting_alter_fails_the_request_after_the_lock_timeout() {
    let database = corpus().await;
    let user = create_user(
        &database,
        "locked",
        &["GRANT ALL ON `{database}`.* TO {user}"],
    )
    .await;
    let mut config = database.config();
    config.user = user.clone();
    config.password = secrecy::SecretString::from(support::mysql::PASSWORD);
    config.pool_max_connections = 1;
    let driver =
        <dbased_core::drivers::mysql::MysqlDriver as dbased_core::DriverFactory>::connect(config)
            .await
            .unwrap();
    let before = triggers(driver.as_ref(), &database, "quiet").await;
    assert_eq!(before, Details::Triggers(Vec::new()));
    let default_timeout = pooled_variable(&database, &user, "lock_wait_timeout").await;
    assert_ne!(default_timeout, "2");
    let expiry = pooled_variable(&database, &user, "information_schema_stats_expiry").await;
    assert_eq!(expiry, "0");

    let mut reader = plain_connection(&database).await;
    run(&mut reader, "BEGIN").await;
    run(&mut reader, "SELECT * FROM guarded").await;
    let mut alterer = plain_connection(&database).await;
    let altering = tokio::spawn(async move {
        run(&mut alterer, "ALTER TABLE guarded ADD COLUMN b INT").await;
    });
    wait_for_a_waiting_alter(&database).await;

    let object = relation(&database, "guarded");
    // @NOTE: the server reads the catalog and `SHOW CREATE TABLE` past a waiting `ALTER`;
    // only `SHOW CREATE TRIGGER` queues behind it.
    for section in [
        DetailSection::Columns,
        DetailSection::Indexes,
        DetailSection::Keys,
    ] {
        let answer = details(driver.as_ref(), &object, section).await;
        assert!(answer.is_ok(), "{section:?}: {answer:?}");
    }
    for section in [DetailSection::Triggers, DetailSection::Ddl] {
        let request = details(driver.as_ref(), &object, section);
        let answer = tokio::time::timeout(Duration::from_secs(60), request)
            .await
            .expect("the server gives up long before this");
        let Err(CoreError::Database(info)) = answer else {
            panic!("{section:?}: expected a lock timeout, got {answer:?}");
        };
        assert_eq!(info.detail.as_deref(), Some("MySQL error 1205"));
        let restored = pooled_variable(&database, &user, "lock_wait_timeout").await;
        assert_eq!(restored, default_timeout);
    }
    assert!(!altering.is_finished());

    run(&mut reader, "COMMIT").await;
    altering.await.unwrap();
    let after = triggers(driver.as_ref(), &database, "guarded").await;
    assert!(matches!(after, Details::Triggers(found) if found.len() == 1));
    reader.close().await.ok();
    driver.close().await;
}
