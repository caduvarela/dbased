use crate::{Dialect, combines_result_sets, names_table_once};

const DIALECTS: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

#[test]
fn a_table_named_once_is_told() {
    let statements = [
        "select * from orders",
        "SELECT id FROM public.orders WHERE orders.id > 1",
        "select orders.* from orders order by orders.id",
        "select o.id, c.name from orders o join customers c on c.id = o.customer_id",
        "with recent as (select * from orders) select * from recent",
        "select * from (select id from Orders) as sub",
        "select 'orders union' as note, id from orders -- orders except\n",
    ];
    for statement in statements {
        for dialect in DIALECTS {
            // @NOTE: SQLite may read the string as a name, which counts it.
            if dialect == Dialect::Sqlite && statement.contains("'orders union'") {
                continue;
            }
            // @NOTE: it also reports the table behind a view, so a second source is a doubt.
            let several = ["join", "with", "(select"]
                .iter()
                .any(|word| statement.contains(word));
            if dialect == Dialect::Sqlite && several {
                assert!(
                    !names_table_once(statement, "orders", dialect),
                    "{statement}"
                );
                continue;
            }
            assert!(
                names_table_once(statement, "orders", dialect),
                "{statement} on {dialect:?}"
            );
        }
    }
}

#[test]
fn any_doubt_tells_nothing() {
    let statements = [
        "select * from orders a join orders b on a.id = b.id",
        "select * from orders union select * from archive",
        "select * from orders Intersect select * from archive",
        "select * from orders except select * from archive",
        "select * from recent_orders",
        "select orders from orders",
        "select * from orders where id in (select id from orders)",
        "with orders as (select 1) select * from orders",
        "select orders.id from a_view",
        "",
    ];
    for statement in statements {
        for dialect in DIALECTS {
            assert!(
                !names_table_once(statement, "orders", dialect),
                "{statement} on {dialect:?}"
            );
        }
    }
}

#[test]
fn sqlite_doubts_a_second_source() {
    for statement in [
        "select v.* from a_view v, orders",
        "select v.* from a_view v left join orders o on o.id = v.id",
        "select * from a_view where id in (select id from orders)",
    ] {
        assert!(
            !names_table_once(statement, "orders", Dialect::Sqlite),
            "{statement}"
        );
    }
    let one = "select id, total from orders where id in (1, 2) order by id, total";
    assert!(names_table_once(one, "orders", Dialect::Sqlite));
}

#[test]
fn quoted_names_count_as_each_database_writes_them() {
    let once = |statement, table, dialect| names_table_once(statement, table, dialect);
    assert!(once(
        "select * from \"Order Lines\"",
        "Order Lines",
        Dialect::Postgres
    ));
    assert!(once("select * from \"a\"\"b\"", "a\"b", Dialect::Postgres));
    assert!(once(
        "select * from `order lines`",
        "order lines",
        Dialect::MySql
    ));
    assert!(once(
        "select * from [order lines]",
        "order lines",
        Dialect::Sqlite
    ));
    assert!(once("select * from 'orders'", "orders", Dialect::Sqlite));
    assert!(!once(
        "select * from orders join `orders` x",
        "orders",
        Dialect::MySql
    ));
    assert!(!once(
        "select * from orders /*! , orders */",
        "orders",
        Dialect::MySql
    ));
}

#[test]
fn a_set_operator_counts_wherever_it_is_a_word() {
    for statement in [
        "select id from a UNION all select id from b",
        "select * from (select id from a except select id from b) t",
        "select 1 /*! union select 2 */",
    ] {
        assert!(
            combines_result_sets(statement, Dialect::MySql),
            "{statement}"
        );
    }
    for statement in [
        "select 'union' from a",
        "select id from a -- union",
        "select \"except\" from a",
    ] {
        assert!(
            !combines_result_sets(statement, Dialect::Postgres),
            "{statement}"
        );
    }
}
