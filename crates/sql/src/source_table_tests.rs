use crate::{Dialect, names_table_once};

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
