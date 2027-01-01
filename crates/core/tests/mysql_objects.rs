//! The triggers, events and accounts of the tree and their DDL over a real MySQL
//! (docs/PROJECT.md 33.2).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_commands::{
    DdlNote, DetailSection, DetailUnavailable, Details, ListLimit, MetadataItemKind, MetadataNode,
    ServerKind,
};
use dbased_core::Driver;
use dbased_sql::{Dialect, split_statements};
use sqlx::Connection as _;
use support::mysql::{PASSWORD, TestDatabase};
use support::mysql_details::{create_user, driver, driver_of, plain_connection, run, run_all};
use support::objects::{
    can_log_in, ddl, event, events, events_of, list, measure, names, role, sequences, trigger,
    triggers,
};
use support::portions::server_settings;

const TABLES: [&str; 2] = [
    "CREATE TABLE items (id INT PRIMARY KEY, note VARCHAR(20))",
    "CREATE TABLE other (id INT PRIMARY KEY)",
];

const OBJECTS: [&str; 5] = [
    "CREATE TRIGGER stamp BEFORE INSERT ON items FOR EACH ROW SET NEW.note = 'a;b'",
    "CREATE TRIGGER count_it AFTER INSERT ON other FOR EACH ROW BEGIN SET @seen = 1; END",
    "CREATE EVENT cleanup ON SCHEDULE EVERY 1 DAY STARTS '2040-01-01 00:00:00' \
         DO DELETE FROM items",
    "SET SESSION sql_mode = 'ANSI_QUOTES'",
    "CREATE EVENT quoted ON SCHEDULE AT '2041-01-01 00:00:00' ON COMPLETION PRESERVE \
         DISABLE DO DELETE FROM \"items\"",
];

async fn database_with(statements: &[&str]) -> TestDatabase {
    let database = TestDatabase::create().await;
    run_all(&database, statements).await;
    database
}

async fn corpus() -> TestDatabase {
    let database = database_with(&TABLES).await;
    run_all(&database, &OBJECTS).await;
    database
}

#[tokio::test]
async fn the_lists_hold_what_the_database_has() {
    let database = corpus().await;
    let driver = driver(&database).await;

    let found = list(driver.as_ref(), &triggers(&database.name)).await;
    assert_eq!(names(&found), ["count_it", "stamp"]);
    let kind = MetadataItemKind::Trigger {
        table: "items".to_owned(),
    };
    assert_eq!(found.items[1].kind, kind);
    assert_eq!(found.limits, []);

    let found = list(driver.as_ref(), &events(&database.name)).await;
    assert_eq!(names(&found), ["cleanup", "quoted"]);
    assert_eq!(found.limits, []);

    assert_eq!(
        list(driver.as_ref(), &sequences(&database.name))
            .await
            .items,
        []
    );
    let cut = driver
        .list_objects(&events(&database.name), 1)
        .await
        .unwrap();
    assert_eq!(cut.limits, [ListLimit::Cut { shown: 1 }]);
    driver.close().await;
}

#[tokio::test]
async fn the_text_of_a_trigger_and_an_event_creates_them_again() {
    let database = corpus().await;
    let copy = database_with(&TABLES).await;
    let driver = driver(&database).await;
    let copy_driver = support::mysql_details::driver(&copy).await;
    let mut admin = plain_connection(&copy).await;

    let objects = |schema: &str| {
        [
            trigger(schema, "items", "stamp"),
            trigger(schema, "other", "count_it"),
            event(schema, "cleanup"),
            event(schema, "quoted"),
        ]
    };
    for (original_object, copy_object) in objects(&database.name).iter().zip(objects(&copy.name)) {
        let original = ddl(driver.as_ref(), original_object).await;
        let noted = original.notes.iter().find_map(|note| match note {
            DdlNote::SqlMode { mode, .. } => Some(mode.clone()),
            _ => None,
        });
        let mode = noted.clone().map_or_else(
            || "SET SESSION sql_mode = @@GLOBAL.sql_mode".to_owned(),
            |mode| format!("SET SESSION sql_mode = '{mode}'"),
        );
        run(&mut admin, &mode).await;
        for statement in split_statements(&original.sql, Dialect::MySql) {
            run(
                &mut admin,
                &original.sql[statement.span.start..statement.span.end],
            )
            .await;
        }
        let again = ddl(copy_driver.as_ref(), &copy_object).await;
        assert_eq!(again.sql, original.sql, "{original_object:?}");
    }
    let quoted = ddl(driver.as_ref(), &event(&database.name, "quoted")).await;
    assert!(
        matches!(quoted.notes[..], [DdlNote::SqlMode { .. }]),
        "{:?}",
        quoted.notes
    );
    admin.close().await.unwrap();
    driver.close().await;
    copy_driver.close().await;
}

fn hidden() -> Details {
    Details::Unavailable(DetailUnavailable::SourceHidden)
}

async fn assert_ddl_hidden(driver: &dyn Driver, database: &TestDatabase) {
    for object in [
        trigger(&database.name, "items", "stamp"),
        event(&database.name, "cleanup"),
        role("root", Some("%")),
    ] {
        let answer = driver.details(&object, DetailSection::Ddl).await;
        assert_eq!(answer.unwrap(), hidden(), "{object:?}");
    }
}

#[tokio::test]
async fn a_user_without_rights_is_told_what_it_does_not_see() {
    let database = corpus().await;
    let reader = create_user(
        &database,
        "reader",
        &["GRANT SELECT ON `{database}`.* TO {user}"],
    )
    .await;
    let driver = driver_of(&database, &reader).await;

    let found = list(driver.as_ref(), &triggers(&database.name)).await;
    assert_eq!(found.items, []);
    assert_eq!(found.limits, [ListLimit::TriggersHidden]);
    let found = list(driver.as_ref(), &events(&database.name)).await;
    assert_eq!(found.items, []);
    assert_eq!(found.limits, [ListLimit::OnlyVisibleEvents]);
    let found = list(driver.as_ref(), &MetadataNode::Roles).await;
    assert_eq!(names(&found), [reader.as_str()]);
    assert_eq!(found.limits, [ListLimit::OnlyOwnUser]);
    assert_ddl_hidden(driver.as_ref(), &database).await;
    let own = ddl(driver.as_ref(), &role(&reader, Some("%"))).await;
    assert!(own.sql.contains("GRANT SELECT ON"), "{}", own.sql);
    driver.close().await;
}

#[tokio::test]
async fn a_right_on_one_table_lists_a_part_and_says_so() {
    let database = corpus().await;
    let user = create_user(
        &database,
        "part",
        &["GRANT SELECT, TRIGGER ON `{database}`.`items` TO {user}"],
    )
    .await;
    let driver = driver_of(&database, &user).await;

    let found = list(driver.as_ref(), &triggers(&database.name)).await;

    assert_eq!(names(&found), ["stamp"]);
    assert_eq!(found.limits, [ListLimit::TriggersHidden]);
    driver.close().await;
}

#[tokio::test]
async fn the_rights_on_the_database_lift_the_limits() {
    let database = corpus().await;
    let user = create_user(
        &database,
        "owner",
        &[
            "GRANT SELECT, TRIGGER, EVENT ON `{database}`.* TO {user}",
            "GRANT SELECT ON mysql.user TO {user}",
        ],
    )
    .await;
    let driver = driver_of(&database, &user).await;

    for node in [
        triggers(&database.name),
        events(&database.name),
        MetadataNode::Roles,
    ] {
        let found = list(driver.as_ref(), &node).await;
        assert_eq!(found.limits, [], "{node:?}");
        assert!(found.items.len() >= 2, "{node:?}");
    }
    driver.close().await;
}

#[tokio::test]
async fn a_right_on_some_columns_of_the_accounts_is_no_error() {
    let database = database_with(&[]).await;
    let grants = [
        "GRANT SELECT (User) ON mysql.user TO {user}",
        "GRANT SELECT ON `{database}`.* TO {user}",
    ];
    let user = create_user(&database, "column", &grants).await;
    let driver = driver_of(&database, &user).await;

    let found = list(driver.as_ref(), &MetadataNode::Roles).await;

    assert_eq!(names(&found), [user.as_str()]);
    assert_eq!(found.limits, [ListLimit::OnlyOwnUser]);
    driver.close().await;
}

// @NOTE: the server shows the other accounts to who may manage them, though not those with
// `SYSTEM_USER`, and without telling roles.
#[tokio::test]
async fn who_may_manage_accounts_sees_them() {
    let database = corpus().await;
    let grants = [
        "GRANT CREATE USER ON *.* TO {user}",
        "GRANT SELECT ON `{database}`.* TO {user}",
    ];
    let user = create_user(&database, "manager", &grants).await;
    let driver = driver_of(&database, &user).await;

    let found = list(driver.as_ref(), &MetadataNode::Roles).await;

    create_user(&database, "other", &[]).await;
    let again = list(driver.as_ref(), &MetadataNode::Roles).await;
    assert_eq!(again.items.len(), found.items.len() + 1);
    assert!(
        names(&found).contains(&user.as_str()),
        "{:?}",
        names(&found)
    );
    assert_eq!(found.limits, []);
    driver.close().await;
}

#[tokio::test]
async fn an_account_shows_its_grants_and_never_its_password() {
    let database = corpus().await;
    let suffix = database.name.trim_start_matches("test");
    let (account, group) = (format!("app{suffix}"), format!("grp{suffix}"));
    let secret = "s3cret-of-the-account";
    let mut admin = database.admin().await;
    for statement in [
        format!("CREATE ROLE '{group}'"),
        format!("CREATE USER '{account}'@'%' IDENTIFIED BY '{secret}'"),
        format!("GRANT '{group}' TO '{account}'@'%'"),
        format!(
            "GRANT SELECT ON `{}`.* TO '{account}'@'%' WITH GRANT OPTION",
            database.name
        ),
    ] {
        run(&mut admin, &statement).await;
    }
    let hash: Vec<u8> =
        sqlx::query_scalar("SELECT authentication_string FROM mysql.user WHERE User = ?")
            .bind(&account)
            .fetch_one(&mut admin)
            .await
            .unwrap();
    let driver = driver(&database).await;

    let found = list(driver.as_ref(), &MetadataNode::Roles).await;
    let listed = |wanted: &str| {
        let found = found.items.iter().find(|item| item.name == wanted);
        can_log_in(found.unwrap())
    };
    assert!(listed(&account));
    assert!(!listed(&group));
    assert!(!names(&found).contains(&"mysql.sys"));

    let shown = ddl(driver.as_ref(), &role(&account, Some("%"))).await;
    assert_eq!(shown.notes, [DdlNote::PasswordNotShown]);
    assert!(
        shown
            .sql
            .starts_with("-- The password is not shown\nGRANT ")
    );
    for part in ["WITH GRANT OPTION", group.as_str()] {
        assert!(shown.sql.contains(part), "{part}: {}", shown.sql);
    }

    let settings = server_settings(
        ServerKind::MySql,
        database.server.port,
        "root",
        &database.name,
    );
    let seen = events_of(
        settings,
        PASSWORD,
        MetadataNode::Roles,
        role(&account, Some("%")),
    )
    .await;
    let hash = String::from_utf8_lossy(&hash);
    for hidden in [secret, hash.get(..7).unwrap(), "IDENTIFIED"] {
        assert!(!seen.contains(hidden), "{hidden} in {seen}");
    }
    admin.close().await.unwrap();
    driver.close().await;
}

#[tokio::test]
#[ignore = "a measurement"]
async fn the_lists_of_ten_thousand_objects() {
    let database = TestDatabase::create().await;
    let mut admin = plain_connection(&database).await;
    for table in 0..100 {
        run(&mut admin, &format!("CREATE TABLE t{table} (id INT)")).await;
    }
    for number in 0..10_000 {
        let table = number % 100;
        run(
            &mut admin,
            &format!("CREATE TRIGGER g{number} BEFORE INSERT ON t{table} FOR EACH ROW SET @a = 1"),
        )
        .await;
        run(
            &mut admin,
            &format!(
                "CREATE EVENT e{number} ON SCHEDULE EVERY 1 DAY STARTS '2040-01-01' DISABLE \
                 DO SELECT 1"
            ),
        )
        .await;
    }
    for batch in 0..100 {
        let accounts: Vec<String> = (0..100)
            .map(|number| format!("'m{batch}_{number}'@'%'"))
            .collect();
        run(&mut admin, &format!("CREATE ROLE {}", accounts.join(", "))).await;
    }
    let weak = create_user(
        &database,
        "weak",
        &["GRANT SELECT, TRIGGER, EVENT ON `{database}`.* TO {user}"],
    )
    .await;
    for (label, driver) in [
        ("root", driver(&database).await),
        ("one user", driver_of(&database, &weak).await),
    ] {
        let lists = [
            ("triggers", triggers(&database.name)),
            ("events", events(&database.name)),
            ("accounts", MetadataNode::Roles),
        ];
        for (name, node) in lists {
            measure(driver.as_ref(), &format!("mysql {name} as {label}"), &node).await;
        }
        driver.close().await;
    }
    admin.close().await.unwrap();
}
