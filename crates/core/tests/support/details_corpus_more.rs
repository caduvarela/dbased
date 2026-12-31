//! The partitions, views and gaps of the corpus of docs/PROJECT.md 19.9.

use super::details_corpus::Object;

fn object(schema: &'static str, name: &'static str, setup: &'static str) -> Object {
    Object {
        schema,
        name,
        setup,
        gaps: &[],
    }
}

fn with_gaps(
    schema: &'static str,
    name: &'static str,
    gaps: &'static [&'static str],
    setup: &'static str,
) -> Object {
    Object {
        schema,
        name,
        setup,
        gaps,
    }
}

pub fn partitioned() -> Vec<Object> {
    vec![
        object("sales", "events", EVENTS),
        object("sales", "events_2025", EVENTS_2025),
        object("sales", "events_2026", EVENTS_2026),
        object("sales", "events_2026_a", EVENTS_2026_A),
        object("sales", "events_rest", EVENTS_REST),
        object("sales", "event_notes", EVENT_NOTES),
    ]
}

const EVENTS: &str = r#"
CREATE TABLE sales.events (
    id integer GENERATED ALWAYS AS IDENTITY,
    year integer NOT NULL,
    kind integer NOT NULL DEFAULT 1,
    customer integer,
    CONSTRAINT events_pkey PRIMARY KEY (id, year, kind),
    CONSTRAINT events_kind_check CHECK (kind > 0),
    CONSTRAINT events_customer_fkey FOREIGN KEY (customer) REFERENCES base.customer (id)
) PARTITION BY RANGE (year);
CREATE INDEX events_customer ON sales.events (customer);
CREATE TRIGGER events_touch BEFORE INSERT ON sales.events FOR EACH ROW EXECUTE FUNCTION base.touch();
"#;

const EVENTS_2025: &str = r#"
CREATE TABLE sales.events_2025 PARTITION OF sales.events FOR VALUES FROM (2025) TO (2026);
CREATE INDEX events_2025_kind ON sales.events_2025 (kind);
ALTER TABLE sales.events_2025 ALTER COLUMN customer SET DEFAULT 5;
ALTER TABLE sales.events_2025 DISABLE TRIGGER events_touch;
COMMENT ON TRIGGER events_touch ON sales.events_2025 IS 'the clone';
"#;

const EVENTS_2026: &str = r#"
CREATE TABLE sales.events_2026 PARTITION OF sales.events FOR VALUES FROM (2026) TO (2027)
    PARTITION BY LIST (kind);
"#;

const EVENTS_2026_A: &str = r#"
CREATE TABLE sales.events_2026_a PARTITION OF sales.events_2026 FOR VALUES IN (1, 2);
"#;

const EVENTS_REST: &str = r#"
CREATE TABLE sales.events_rest PARTITION OF sales.events DEFAULT;
"#;

const EVENT_NOTES: &str = r#"
CREATE TABLE sales.event_notes (
    id integer PRIMARY KEY,
    event integer,
    year integer,
    kind integer,
    CONSTRAINT event_notes_event_fkey FOREIGN KEY (event, year, kind) REFERENCES sales.events (id, year, kind)
);
"#;

pub fn views() -> Vec<Object> {
    vec![
        object("sales", "Big Orders", VIEW),
        object("sales", "totals", MATERIALIZED),
    ]
}

const VIEW: &str = r#"
CREATE VIEW sales."Big Orders" WITH (security_barrier = true, check_option = local) AS
    SELECT id, "select", price, "Mixed Case" AS "Name" FROM public."Order" WHERE price > 100;
ALTER VIEW sales."Big Orders" ALTER COLUMN price SET DEFAULT 101;
CREATE TRIGGER big_orders_insert INSTEAD OF INSERT ON sales."Big Orders" FOR EACH ROW EXECUTE FUNCTION base.touch();
CREATE RULE big_orders_delete AS ON DELETE TO sales."Big Orders" DO INSTEAD NOTHING;
COMMENT ON VIEW sales."Big Orders" IS 'view';
COMMENT ON COLUMN sales."Big Orders"."Name" IS 'view column';
GRANT SELECT ON sales."Big Orders" TO dt_reader;
ALTER VIEW sales."Big Orders" OWNER TO dt_owner;
"#;

const MATERIALIZED: &str = r#"
CREATE MATERIALIZED VIEW sales.totals USING dt_heap WITH (fillfactor = 60) TABLESPACE dt_space AS
    SELECT region, sum(price) AS total FROM public."Order" GROUP BY region;
CREATE UNIQUE INDEX totals_region ON sales.totals (region);
ALTER MATERIALIZED VIEW sales.totals ALTER COLUMN total SET STATISTICS 50;
COMMENT ON MATERIALIZED VIEW sales.totals IS 'materialized';
COMMENT ON COLUMN sales.totals.total IS 'sum';
COMMENT ON INDEX sales.totals_region IS 'one per region';
GRANT SELECT ON sales.totals TO PUBLIC;
"#;

pub fn gaps() -> Vec<Object> {
    vec![
        with_gaps(
            "sales",
            "typed",
            &["typed table (OF base.pair)"],
            "CREATE TABLE sales.typed OF base.pair;",
        ),
        with_gaps(
            "sales",
            "broken",
            &["index sales.broken_value is invalid"],
            "CREATE TABLE sales.broken (value integer);\
             CREATE INDEX broken_value ON sales.broken (value);\
             UPDATE pg_index SET indisvalid = false WHERE indexrelid = 'sales.broken_value'::regclass;",
        ),
        with_gaps(
            "sales",
            "granted",
            &["granted by a role other than the owner"],
            "CREATE TABLE sales.granted (id integer);\
             GRANT SELECT ON sales.granted TO dt_owner WITH GRANT OPTION;\
             SET ROLE dt_owner;\
             GRANT SELECT ON sales.granted TO dt_reader;\
             RESET ROLE;",
        ),
        with_gaps(
            "sales",
            "published",
            &["publication"],
            "CREATE TABLE sales.published (id integer PRIMARY KEY);\
             CREATE PUBLICATION dt_publication FOR TABLE sales.published;",
        ),
        with_gaps(
            "sales",
            "unchecked",
            &["foreign key checks are switched off"],
            "CREATE TABLE sales.unchecked (customer integer REFERENCES base.customer);\
             ALTER TABLE sales.unchecked DISABLE TRIGGER ALL;",
        ),
        with_gaps(
            "sales",
            "member",
            &["extension plpgsql"],
            "CREATE TABLE sales.member (id integer);\
             ALTER EXTENSION plpgsql ADD TABLE sales.member;",
        ),
    ]
}
