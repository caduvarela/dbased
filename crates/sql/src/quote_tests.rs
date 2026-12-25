use crate::reserved::RESERVED_WORDS;
use crate::{Dialect, quote_if_needed};

const DIALECTS: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

#[test]
fn a_plain_name_is_written_bare() {
    for dialect in DIALECTS {
        for name in ["users", "order_item", "_private", "t2", "orders_2024"] {
            assert_eq!(quote_if_needed(name, dialect), name, "{dialect:?}");
        }
    }
}

#[test]
fn reserved_words_are_quoted_in_any_case() {
    for name in ["user", "order", "select", "table", "USER", "Order"] {
        assert_eq!(
            quote_if_needed(name, Dialect::Postgres),
            format!("\"{name}\"")
        );
        assert_eq!(quote_if_needed(name, Dialect::MySql), format!("`{name}`"));
        assert_eq!(
            quote_if_needed(name, Dialect::Sqlite),
            format!("\"{name}\"")
        );
    }
}

#[test]
fn a_word_reserved_by_one_database_is_quoted_for_all() {
    // Reserved only by MySQL, Postgres and SQLite respectively.
    for name in ["rank", "analyse", "pragma"] {
        for dialect in DIALECTS {
            assert_ne!(quote_if_needed(name, dialect), name, "{dialect:?}");
        }
    }
}

#[test]
fn upper_case_is_bare_except_on_postgres() {
    assert_eq!(
        quote_if_needed("OrderItem", Dialect::Postgres),
        "\"OrderItem\""
    );
    assert_eq!(quote_if_needed("OrderItem", Dialect::MySql), "OrderItem");
    assert_eq!(quote_if_needed("OrderItem", Dialect::Sqlite), "OrderItem");
}

#[test]
fn embedded_quotes_are_doubled() {
    assert_eq!(
        quote_if_needed("we\"ird", Dialect::Postgres),
        "\"we\"\"ird\""
    );
    assert_eq!(quote_if_needed("we\"ird", Dialect::Sqlite), "\"we\"\"ird\"");
    assert_eq!(quote_if_needed("we\"ird", Dialect::MySql), "`we\"ird`");
    assert_eq!(quote_if_needed("we`ird", Dialect::MySql), "`we``ird`");
}

#[test]
fn other_shapes_are_quoted() {
    for dialect in [Dialect::Postgres, Dialect::Sqlite] {
        for name in [
            "2024_orders",
            "",
            "order item",
            "a.b",
            "a-b",
            "price$",
            "ação",
        ] {
            assert_eq!(
                quote_if_needed(name, dialect),
                format!("\"{name}\""),
                "{dialect:?}"
            );
        }
    }
    assert_eq!(
        quote_if_needed("2024_orders", Dialect::MySql),
        "`2024_orders`"
    );
    assert_eq!(quote_if_needed("", Dialect::MySql), "``");
}

#[test]
fn the_reserved_list_is_sorted_lower_case_and_unique() {
    assert!(RESERVED_WORDS.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(
        RESERVED_WORDS
            .iter()
            .all(|word| *word == word.to_ascii_lowercase())
    );
}
