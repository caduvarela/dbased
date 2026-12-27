use dbased_commands::DatabaseKind;
use dbased_sql::Dialect;

use super::errors::explain;
use super::*;
use crate::DatabaseErrorInfo;

#[test]
fn takes_the_one_statement_without_its_terminator() {
    let statement = countable_statement("select 1 ; ;\n", Dialect::Postgres).expect("countable");
    assert_eq!(statement.as_str(), "select 1");
}

#[test]
fn a_trailing_comment_cannot_swallow_the_end_of_the_subquery() {
    let statement = countable_statement("select 1 -- one; two", Dialect::MySql).expect("countable");
    let wrapped = UserSql::counting(&statement);
    assert_eq!(
        wrapped.as_str(),
        "SELECT count(*) FROM (\nselect 1 -- one; two\n) AS t"
    );
}

#[test]
fn refuses_what_is_not_one_reading_query() {
    assert!(matches!(
        countable_statement("  -- nothing", Dialect::Sqlite),
        Err(CoreError::EmptyScript)
    ));
    for sql in ["delete from t", "select 1; select 2", "show tables"] {
        assert!(
            matches!(
                countable_statement(sql, Dialect::MySql),
                Err(CoreError::Unsupported(_))
            ),
            "{sql}"
        );
    }
}

fn database_error(detail: Option<&str>, position: Option<u32>) -> CoreError {
    CoreError::Database(DatabaseErrorInfo {
        sqlstate: "42S21".into(),
        message: "Duplicate column name 'id'".into(),
        detail: detail.map(str::to_owned),
        hint: None,
        position,
    })
}

fn explained(error: CoreError, kind: DatabaseKind) -> DatabaseErrorInfo {
    match explain(error, kind) {
        CoreError::Database(info) => info,
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn says_in_plain_words_why_two_columns_of_one_name_fail() {
    let error = database_error(Some("MySQL error 1060"), None);
    let info = explained(error, DatabaseKind::MySql);
    assert!(info.message.contains("two columns of one name"), "{info:?}");
    assert!(info.message.contains("Duplicate column name 'id'"));
}

#[test]
fn positions_refer_to_the_statement_as_typed() {
    let info = explained(database_error(None, Some(30)), DatabaseKind::Postgres);
    assert_eq!(info.position, Some(7));
    let inside_the_wrapper = explained(database_error(None, Some(3)), DatabaseKind::Postgres);
    assert_eq!(inside_the_wrapper.position, None);
}
