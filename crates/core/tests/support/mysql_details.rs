//! What the MySQL table-details tests share (docs/PROJECT.md Part 19).

use dbased_commands::{Ddl, DetailObject, DetailSection, Details, TableName};
use dbased_core::drivers::mysql::MysqlDriver;
use dbased_core::{CoreError, Driver, DriverFactory};
use secrecy::SecretString;
use sqlx::{AssertSqlSafe, Connection as _, MySqlConnection};

use super::mysql::{PASSWORD, TestDatabase};

pub async fn driver(database: &TestDatabase) -> Box<dyn Driver> {
    MysqlDriver::connect(database.config())
        .await
        .expect("connect")
}

/// A driver logged in as another user, with the test's database as its default.
pub async fn driver_of(database: &TestDatabase, user: &str) -> Box<dyn Driver> {
    let mut config = database.config();
    config.user = user.to_owned();
    config.password = SecretString::from(PASSWORD);
    MysqlDriver::connect(config).await.expect("connect")
}

pub fn relation(database: &TestDatabase, name: &str) -> DetailObject {
    DetailObject::Relation(TableName {
        schema: database.name.clone(),
        name: name.to_owned(),
    })
}

pub fn routine(database: &TestDatabase, name: &str, procedure: bool) -> DetailObject {
    DetailObject::Routine {
        schema: database.name.clone(),
        name: name.to_owned(),
        arguments: String::new(),
        procedure,
    }
}

pub async fn details(
    driver: &dyn Driver,
    object: &DetailObject,
    section: DetailSection,
) -> Result<Details, CoreError> {
    driver.details(object, section).await
}

pub async fn ddl(driver: &dyn Driver, object: &DetailObject) -> Ddl {
    match details(driver, object, DetailSection::Ddl).await {
        Ok(Details::Ddl(ddl)) => ddl,
        other => panic!("expected DDL, got {other:?}"),
    }
}

/// A connection to the test's database under the server's own `sql_mode`, as a tab has it.
pub async fn plain_connection(database: &TestDatabase) -> MySqlConnection {
    let mut connection = database.connection().await;
    run(&mut connection, "SET SESSION sql_mode = @@GLOBAL.sql_mode").await;
    connection
}

pub async fn run(connection: &mut MySqlConnection, statement: &str) {
    sqlx::raw_sql(AssertSqlSafe(statement.to_owned()))
        .execute(connection)
        .await
        .unwrap_or_else(|error| panic!("{statement}: {error}"));
}

pub async fn run_all(database: &TestDatabase, statements: &[&str]) {
    let mut connection = plain_connection(database).await;
    for statement in statements {
        run(&mut connection, statement).await;
    }
    connection.close().await.ok();
}

/// A user with no rights but the ones the grants give; `{user}` and `{database}` are filled in.
pub async fn create_user(database: &TestDatabase, suffix: &str, grants: &[&str]) -> String {
    let user = format!("{suffix}{}", database.name.trim_start_matches("test"));
    let mut admin = database.admin().await;
    let create = format!("CREATE USER '{user}'@'%' IDENTIFIED BY '{PASSWORD}'");
    run(&mut admin, &create).await;
    for grant in grants {
        let grant = grant
            .replace("{user}", &format!("'{user}'@'%'"))
            .replace("{database}", &database.name);
        run(&mut admin, &grant).await;
    }
    admin.close().await.ok();
    user
}
