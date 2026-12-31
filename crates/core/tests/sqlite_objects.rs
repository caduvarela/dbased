//! The triggers of the tree and their DDL on SQLite (docs/PROJECT.md 33.2). No container is
//! needed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_commands::{DdlOrigin, DetailSection, ListLimit, MetadataItemKind, MetadataNode};
use dbased_core::Driver;
use dbased_sql::{Dialect, split_statements};
use support::objects::{ddl, events, list, measure, names, sequences, trigger, triggers};
use support::sqlite::{Database, succeed};

const TABLES: [&str; 2] = [
    "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT)",
    "CREATE VIEW recent AS SELECT body FROM notes",
];

async fn database_with(statements: &[&str]) -> (Database, Box<dyn Driver>) {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    for statement in statements {
        succeed(&mut session, statement).await;
    }
    session.close().await;
    (database, driver)
}

#[tokio::test]
async fn the_triggers_are_listed_and_created_again_from_their_text() {
    let touch = "CREATE TRIGGER \"Touch\" AFTER UPDATE ON notes -- as typed\n\
                 BEGIN SELECT 1; END";
    let through = "create trigger through instead of insert on recent begin select 2; end";
    let (_database, driver) = database_with(&[TABLES[0], TABLES[1], touch, through]).await;
    let (_copy, copy_driver) = database_with(&TABLES).await;

    let found = list(driver.as_ref(), &triggers("main")).await;
    assert_eq!(names(&found), ["Touch", "through"]);
    let kind = MetadataItemKind::Trigger {
        table: "recent".to_owned(),
    };
    assert_eq!(found.items[1].kind, kind);
    assert_eq!(found.limits, []);
    for node in [sequences("main"), events("main"), MetadataNode::Roles] {
        assert_eq!(list(driver.as_ref(), &node).await.items, []);
    }
    let cut = driver.list_objects(&triggers("main"), 1).await.unwrap();
    assert_eq!(cut.limits, [ListLimit::Cut { shown: 1 }]);

    for (table, name) in [("notes", "Touch"), ("recent", "through")] {
        let object = trigger("main", table, name);
        let original = ddl(driver.as_ref(), &object).await;
        assert_eq!(original.origin, DdlOrigin::AsTyped);
        let mut session = copy_driver.open_session().await.unwrap();
        for statement in split_statements(&original.sql, Dialect::Sqlite) {
            let text = &original.sql[statement.span.start..statement.span.end];
            succeed(&mut session, text).await;
        }
        session.close().await;
        assert_eq!(ddl(copy_driver.as_ref(), &object).await, original);
    }
    let gone = trigger("main", "notes", "nothing");
    assert!(driver.details(&gone, DetailSection::Ddl).await.is_err());
    driver.close().await;
    copy_driver.close().await;
}

#[tokio::test]
#[ignore = "a measurement"]
async fn the_triggers_of_a_file_with_ten_thousand() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    succeed(&mut session, TABLES[0]).await;
    succeed(&mut session, "BEGIN").await;
    for number in 0..10_000 {
        let statement =
            format!("CREATE TRIGGER g{number} AFTER INSERT ON notes BEGIN SELECT 1; END");
        succeed(&mut session, &statement).await;
    }
    succeed(&mut session, "COMMIT").await;
    session.close().await;

    measure(driver.as_ref(), "sqlite triggers", &triggers("main")).await;
    driver.close().await;
}
