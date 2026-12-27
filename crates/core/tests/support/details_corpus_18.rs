//! What only Postgres 18 has: named `NOT NULL`, virtual generated columns, `NOT ENFORCED` and
//! the temporal constraints. Added to the corpus when the server is that new.

use sqlx::{PgConnection, Row as _};

use super::details_corpus::{Object, object, run_script, with_gaps};

pub async fn server_major(connection: &mut PgConnection) -> i32 {
    let row = sqlx::query("SELECT current_setting('server_version_num')::int4 / 10000")
        .fetch_one(connection)
        .await
        .unwrap();
    row.get(0)
}

/// What the 18 objects use on both sides.
const BASE: &str = r#"
CREATE EXTENSION btree_gist SCHEMA base;
"#;

/// Returns the objects to add on this server, after preparing each database for them.
pub async fn prepare(connections: &mut [&mut PgConnection]) -> Vec<Object> {
    let mut newest = false;
    for connection in connections {
        if server_major(connection).await >= 18 {
            run_script(connection, BASE).await;
            newest = true;
        }
    }
    if newest { objects() } else { Vec::new() }
}

/// In dependency order.
fn objects() -> Vec<Object> {
    vec![
        object("sales", "named_nulls", NAMED_NULLS),
        object("sales", "Renamed Later", RENAMED),
        object("sales", "first_names", FIRST_NAMES),
        object("sales", "second_names", SECOND_NAMES),
        object("sales", "merged_names", MERGED_NAMES),
        object("sales", "own_name", OWN_NAME),
        object("sales", "listed_name", LISTED_NAME),
        object("sales", "unproven_child", UNPROVEN_CHILD),
        object("sales", "late_names", LATE_NAMES),
        object("sales", "named_y", NAMED_Y),
        with_gaps("sales", "late_child", LATE_GAP, LATE_CHILD),
        object("sales", "unproven_parent", UNPROVEN_PARENT),
        with_gaps("sales", "left_unproven", UNPROVEN_GAP, LEFT_UNPROVEN),
        object("sales", "virtual", VIRTUAL),
        object("sales", "virtual_child", VIRTUAL_CHILD),
        object("sales", "free_parent", FREE_PARENT),
        object("sales", "free_child", FREE_CHILD),
        object("sales", "checked_later", CHECKED_LATER),
        with_gaps("sales", "checked_child", EXPRESSION_GAP, CHECKED_CHILD),
        object("sales", "virtual_parts", VIRTUAL_PARTS),
        object("sales", "virtual_part", VIRTUAL_PART),
        object("sales", "unenforced", UNENFORCED),
        object("sales", "loose", LOOSE),
        object("sales", "loose_part", LOOSE_PART),
        object("sales", "loose_other", LOOSE_OTHER),
        object("sales", "periods", PERIODS),
        object("sales", "bookings", BOOKINGS),
    ]
}

const LATE_GAP: &[&str] = &["constraint second_y, inherited from a parent"];
const EXPRESSION_GAP: &[&str] = &["expression of the inherited column twice"];
const UNPROVEN_GAP: &[&str] = &["constraint unproven_x, inherited from a parent"];

const NAMED_NULLS: &str = r#"
CREATE TABLE sales.named_nulls (
    id integer GENERATED ALWAYS AS IDENTITY CONSTRAINT "Id Required" NOT NULL,
    code text NOT NULL,
    "Mixed Case" text CONSTRAINT "Mixed Required" NOT NULL,
    alone integer CONSTRAINT alone_required NOT NULL NO INHERIT,
    later integer,
    usual_later integer,
    a_column_with_a_very_long_name_that_the_server_has_to_shorten_it integer NOT NULL,
    CONSTRAINT named_nulls_pkey PRIMARY KEY (id)
);
ALTER TABLE sales.named_nulls ADD CONSTRAINT later_required NOT NULL later NOT VALID;
ALTER TABLE sales.named_nulls ADD NOT NULL usual_later NOT VALID;
COMMENT ON CONSTRAINT "Id Required" ON sales.named_nulls IS 'it''s required';
COMMENT ON CONSTRAINT named_nulls_code_not_null ON sales.named_nulls IS 'the usual name';
COMMENT ON CONSTRAINT later_required ON sales.named_nulls IS 'not yet';
GRANT MAINTAIN ON sales.named_nulls TO dt_reader;
"#;

const RENAMED: &str = r#"
CREATE TABLE sales.before (value integer NOT NULL);
ALTER TABLE sales.before RENAME TO "Renamed Later";
"#;

const FIRST_NAMES: &str = r#"
CREATE TABLE sales.first_names (x integer CONSTRAINT first_x NOT NULL, y integer);
"#;

const SECOND_NAMES: &str = r#"
CREATE TABLE sales.second_names (x integer CONSTRAINT second_x NOT NULL, z integer);
"#;

const MERGED_NAMES: &str = r#"
CREATE TABLE sales.merged_names () INHERITS (sales.second_names, sales.first_names);
"#;

const OWN_NAME: &str = r#"
CREATE TABLE sales.own_name (x integer NOT NULL) INHERITS (sales.first_names);
"#;

const LISTED_NAME: &str = r#"
CREATE TABLE sales.listed_name (
    CONSTRAINT "Listed X" NOT NULL x,
    CONSTRAINT listed_y NOT NULL y NO INHERIT
) INHERITS (sales.first_names);
COMMENT ON CONSTRAINT "Listed X" ON sales.listed_name IS 'declared by the child';
"#;

const UNPROVEN_CHILD: &str = r#"
CREATE TABLE sales.unproven_child () INHERITS (sales.first_names);
ALTER TABLE sales.unproven_child ADD CONSTRAINT child_y NOT NULL y NOT VALID;
"#;

const LATE_NAMES: &str = r#"
CREATE TABLE sales.late_names (y integer);
"#;

// @NOTE: the parent listed first gets its constraint after the child has the other's name.
const NAMED_Y: &str = r#"
CREATE TABLE sales.named_y (y integer CONSTRAINT second_y NOT NULL);
"#;

const LATE_CHILD: &str = r#"
CREATE TABLE sales.late_child () INHERITS (sales.late_names, sales.named_y);
ALTER TABLE sales.late_names ADD CONSTRAINT first_y NOT NULL y;
"#;

const UNPROVEN_PARENT: &str = r#"
CREATE TABLE sales.unproven_parent (x integer);
"#;

const LEFT_UNPROVEN: &str = r#"
CREATE TABLE sales.left_unproven () INHERITS (sales.unproven_parent);
ALTER TABLE sales.unproven_parent ADD CONSTRAINT unproven_x NOT NULL x NOT VALID;
"#;

const VIRTUAL: &str = r#"
CREATE TABLE sales."virtual" (
    base integer,
    label text,
    by_default integer GENERATED ALWAYS AS (base * 2),
    said integer GENERATED ALWAYS AS (base + 1) VIRTUAL,
    kept integer GENERATED ALWAYS AS (base + 2) STORED,
    loud text COLLATE "C" GENERATED ALWAYS AS (upper(label) || E'\\'),
    required integer GENERATED ALWAYS AS (base) VIRTUAL CONSTRAINT required_value NOT NULL,
    CONSTRAINT virtual_check CHECK (said > by_default - 100)
);
COMMENT ON COLUMN sales."virtual".by_default IS 'computed on read';
GRANT SELECT (by_default) ON sales."virtual" TO dt_reader;
"#;

const VIRTUAL_CHILD: &str = r#"
CREATE TABLE sales.virtual_child (
    said integer GENERATED ALWAYS AS (base + 10) VIRTUAL
) INHERITS (sales."virtual");
ALTER TABLE ONLY sales.virtual_child ALTER COLUMN kept SET EXPRESSION AS (base * 4);
"#;

const FREE_PARENT: &str = r#"
CREATE TABLE sales.free_parent (base integer, twice integer GENERATED ALWAYS AS (base * 2));
"#;

const FREE_CHILD: &str = r#"
CREATE TABLE sales.free_child () INHERITS (sales.free_parent);
ALTER TABLE ONLY sales.free_child ALTER COLUMN twice SET EXPRESSION AS (base * 3);
"#;

const CHECKED_LATER: &str = r#"
CREATE TABLE sales.checked_later (base integer, twice integer GENERATED ALWAYS AS (base * 2));
"#;

// @NOTE: the check comes after the expression, the only order the server takes.
const CHECKED_CHILD: &str = r#"
CREATE TABLE sales.checked_child () INHERITS (sales.checked_later);
ALTER TABLE ONLY sales.checked_child ALTER COLUMN twice SET EXPRESSION AS (base * 3);
ALTER TABLE sales.checked_child ADD CONSTRAINT checked_base CHECK (base > 0);
"#;

const VIRTUAL_PARTS: &str = r#"
CREATE TABLE sales.virtual_parts (
    k integer NOT NULL,
    doubled integer GENERATED ALWAYS AS (k * 2)
) PARTITION BY LIST (k);
ALTER TABLE sales.virtual_parts ADD CONSTRAINT parts_doubled NOT NULL doubled NOT VALID;
"#;

const VIRTUAL_PART: &str = r#"
CREATE TABLE sales.virtual_part (
    k integer CONSTRAINT another_name NOT NULL,
    doubled integer GENERATED ALWAYS AS (k * 5)
);
ALTER TABLE sales.virtual_part ADD CONSTRAINT parts_doubled NOT NULL doubled NOT VALID;
ALTER TABLE sales.virtual_parts ATTACH PARTITION sales.virtual_part FOR VALUES IN (1);
"#;

const UNENFORCED: &str = r#"
CREATE TABLE sales.unenforced (
    id integer PRIMARY KEY,
    customer integer REFERENCES base.customer NOT ENFORCED,
    amount integer CONSTRAINT amount_positive CHECK (amount > 0) NOT ENFORCED,
    alone integer CONSTRAINT alone_check CHECK (alone > 0) NO INHERIT NOT ENFORCED
);
ALTER TABLE sales.unenforced ADD CONSTRAINT amount_small CHECK (amount < 10) NOT VALID NOT ENFORCED;
COMMENT ON CONSTRAINT amount_positive ON sales.unenforced IS 'only said';
"#;

const LOOSE: &str = r#"
CREATE TABLE sales.loose (
    k integer,
    customer integer,
    other integer,
    CONSTRAINT loose_positive CHECK (k > 0) NOT ENFORCED,
    CONSTRAINT loose_customer FOREIGN KEY (customer) REFERENCES base.customer NOT ENFORCED
) PARTITION BY LIST (k);
ALTER TABLE sales.loose ADD CONSTRAINT loose_other_customer
    FOREIGN KEY (other) REFERENCES base.customer NOT VALID;
"#;

const LOOSE_PART: &str = r#"
CREATE TABLE sales.loose_part PARTITION OF sales.loose FOR VALUES IN (1);
"#;

const LOOSE_OTHER: &str = r#"
CREATE TABLE sales.loose_other (k integer, customer integer, other integer,
    CONSTRAINT loose_positive CHECK (k > 0));
ALTER TABLE sales.loose_other ADD CONSTRAINT loose_other_customer
    FOREIGN KEY (other) REFERENCES base.customer NOT VALID;
ALTER TABLE sales.loose ATTACH PARTITION sales.loose_other FOR VALUES IN (2);
"#;

const PERIODS: &str = r#"
CREATE TABLE sales.periods (
    id integer,
    during daterange,
    code integer,
    spans int4range,
    CONSTRAINT periods_pkey PRIMARY KEY (id, during WITHOUT OVERLAPS) WITH (fillfactor = 70),
    CONSTRAINT periods_code UNIQUE (code, spans WITHOUT OVERLAPS),
    CONSTRAINT periods_later UNIQUE (code, during WITHOUT OVERLAPS) DEFERRABLE INITIALLY DEFERRED
);
COMMENT ON CONSTRAINT periods_pkey ON sales.periods IS 'no overlap';
"#;

const BOOKINGS: &str = r#"
CREATE TABLE sales.bookings (
    id integer,
    during daterange,
    code integer,
    spans int4range,
    CONSTRAINT bookings_period FOREIGN KEY (id, PERIOD during)
        REFERENCES sales.periods (id, PERIOD during),
    CONSTRAINT bookings_code FOREIGN KEY (code, PERIOD spans)
        REFERENCES sales.periods (code, PERIOD spans) NOT VALID
);
"#;

/// A function body that uses what `RETURNING` gained.
pub const ROUTINES: &str = r#"
CREATE TABLE base.counter (value integer);
CREATE FUNCTION routines.bump() RETURNS SETOF integer LANGUAGE sql BEGIN ATOMIC
    UPDATE base.counter SET value = value + 1 RETURNING WITH (OLD AS o, NEW AS n) o.value + n.value;
END;
"#;
