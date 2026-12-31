//! The corpus of docs/PROJECT.md 19.9: every row of 19.4 and every gap of 19.5.

use dbased_sql::{Dialect, split_statements};
use sqlx::{AssertSqlSafe, PgConnection};

use super::details_corpus_18::server_major;

/// Runs a script one statement at a time, split as the editor splits it.
pub async fn run_script(connection: &mut PgConnection, script: &str) {
    let script = written_for(connection, script).await;
    for statement in split_statements(&script, Dialect::Postgres) {
        let text = statement.text(&script);
        sqlx::raw_sql(AssertSqlSafe(text.to_owned()))
            .execute(&mut *connection)
            .await
            .unwrap_or_else(|error| panic!("{error}\nin statement:\n{text}"));
    }
}

/// What the corpus says that an older server does not take: since which version, the words,
/// and what that server takes instead.
const NEWER_WORDS: [(i32, &str, &str); 3] = [
    (15, " NULLS NOT DISTINCT", ""),
    (15, "SET NULL (region)", "SET NULL"),
    (
        16,
        "twice integer GENERATED ALWAYS AS (base * 3) STORED",
        "",
    ),
];

async fn written_for(connection: &mut PgConnection, script: &str) -> String {
    let mut script = script.to_owned();
    let major = server_major(connection).await;
    for (since, newer, older) in NEWER_WORDS {
        if major < since {
            script = script.replace(newer, older);
        }
    }
    script
}

/// Roles belong to the cluster, so creating them again is not an error.
pub const ROLES: &str = r#"
DO $$ BEGIN CREATE ROLE dt_owner; EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL; END $$;
DO $$ BEGIN CREATE ROLE dt_reader LOGIN PASSWORD 'test-password'; EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL; END $$;
DO $$ BEGIN CREATE ROLE "DT Mixed"; EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL; END $$;
"#;

/// What exists on both sides: what a table uses without it being part of the table.
pub const BASE: &str = r#"
CREATE SCHEMA sales;
CREATE SCHEMA "Odd Schema";
CREATE SCHEMA base;
CREATE SCHEMA routines;
GRANT USAGE ON SCHEMA sales TO dt_owner;
CREATE TYPE base.mood AS ENUM ('sad', 'ok');
CREATE TYPE base.pair AS (a integer, b text);
CREATE DOMAIN base.positive AS integer CHECK (VALUE > 0);
CREATE COLLATION base."Natural" (provider = icu, locale = 'und-u-kn-true');
CREATE ACCESS METHOD dt_heap TYPE TABLE HANDLER heap_tableam_handler;
CREATE TABLE base.customer (id integer PRIMARY KEY, region integer NOT NULL, UNIQUE (id, region));
CREATE FUNCTION base.touch() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RETURN NEW; END $$;
CREATE TABLE base.log (entry text);
CREATE AGGREGATE base.total (integer) (sfunc = int4pl, stype = integer);
"#;

/// The roles, the tablespace and the base, in an empty database.
pub async fn build_base(connection: &mut PgConnection) {
    run_script(connection, ROLES).await;
    // @NOTE: a tablespace belongs to the cluster too, and cannot be created inside a block.
    let in_place = "SET allow_in_place_tablespaces = true";
    sqlx::raw_sql(in_place)
        .execute(&mut *connection)
        .await
        .unwrap();
    sqlx::raw_sql("CREATE TABLESPACE dt_space LOCATION ''")
        .execute(&mut *connection)
        .await
        .ok();
    run_script(connection, BASE).await;
}

/// The functions and procedures, in the schema `routines`.
pub const ROUTINES: &str = r#"
CREATE FUNCTION routines.twice(value integer) RETURNS integer LANGUAGE sql IMMUTABLE STRICT AS 'select value * 2';
CREATE FUNCTION routines.twice(value text) RETURNS text LANGUAGE sql AS $$ select value || value $$;
CREATE FUNCTION routines."Mixed Case"(feeling base.mood DEFAULT 'ok') RETURNS SETOF base.log
    LANGUAGE plpgsql SECURITY DEFINER SET search_path = base, pg_temp AS $body$
BEGIN

    RETURN QUERY SELECT * FROM log;
END
$body$;
CREATE PROCEDURE routines.record(entry text) LANGUAGE sql BEGIN ATOMIC
    INSERT INTO base.log VALUES (entry);
    INSERT INTO base.log VALUES (CASE WHEN entry = '' THEN 'empty' ELSE entry END);
END;
CREATE FUNCTION routines.sign_of(value integer) RETURNS text LANGUAGE sql BEGIN ATOMIC
    SELECT CASE WHEN value < 0 THEN '-' ELSE '+' END;
END;
COMMENT ON FUNCTION routines.twice(integer) IS 'it''s \ doubled';
COMMENT ON PROCEDURE routines.record(text) IS 'records';
ALTER FUNCTION routines.twice(text) OWNER TO dt_owner;
REVOKE EXECUTE ON FUNCTION routines.twice(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION routines.twice(integer) TO dt_reader WITH GRANT OPTION;
GRANT EXECUTE ON PROCEDURE routines.record(text) TO dt_owner;
"#;

/// One object of the corpus.
pub struct Object {
    pub schema: &'static str,
    pub name: &'static str,
    /// What builds it, run only in the database that is read.
    pub setup: &'static str,
    /// A part of each gap that must be reported, as it is written in the comment.
    pub gaps: &'static [&'static str],
}

pub const fn object(schema: &'static str, name: &'static str, setup: &'static str) -> Object {
    Object {
        schema,
        name,
        setup,
        gaps: &[],
    }
}

pub const fn with_gaps(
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

/// In dependency order.
pub fn objects() -> Vec<Object> {
    let mut objects = tables();
    objects.extend(super::details_corpus_more::partitioned());
    objects.extend(super::details_corpus_more::views());
    objects.extend(super::details_corpus_more::gaps());
    objects
}

fn tables() -> Vec<Object> {
    vec![
        object("public", "Order", ORDER),
        object("Odd Schema", "we\"ird.name", WEIRD),
        object("sales", "unlogged", UNLOGGED),
        object("sales", "spaced", SPACED),
        object("sales", "other_method", OTHER_METHOD),
        object("sales", "tree", TREE),
        object("sales", "parent", PARENT),
        object("sales", "second_parent", SECOND_PARENT),
        object("sales", "child", CHILD),
        object("sales", "computed", COMPUTED),
        object("sales", "computed_again", COMPUTED_AGAIN),
        object("sales", "silent_grants", REVOKED_ALL),
    ]
}

const COMPUTED: &str = r#"
CREATE TABLE sales.computed (base integer, twice integer GENERATED ALWAYS AS (base * 2) STORED);
"#;

// @NOTE: a child that declares a generated column again, which has no default to drop.
const COMPUTED_AGAIN: &str = r#"
CREATE TABLE sales.computed_again (
    twice integer GENERATED ALWAYS AS (base * 3) STORED
) INHERITS (sales.computed);
"#;

const ORDER: &str = r#"
CREATE TABLE public."Order" (
    id serial,
    big bigserial,
    "select" integer NOT NULL,
    region integer,
    always integer GENERATED ALWAYS AS IDENTITY (SEQUENCE NAME public."Order Always" START WITH 10 INCREMENT BY 5 MINVALUE 10 MAXVALUE 1000 CACHE 3 CYCLE),
    countdown bigint GENERATED BY DEFAULT AS IDENTITY (INCREMENT BY -1),
    doubled integer GENERATED ALWAYS AS ("select" * 2) STORED,
    "Mixed Case" text COLLATE "C" DEFAULT 'C:\temp\',
    "quo""te" text DEFAULT 'it''s',
    natural_name text COLLATE base."Natural",
    packed text COMPRESSION lz4,
    also_packed text COMPRESSION pglz,
    outside text,
    counted integer,
    mood base.mood DEFAULT 'ok',
    positive base.positive,
    tags text[],
    code character varying(40) NOT NULL,
    price numeric(10,2),
    at timestamp(3) with time zone DEFAULT now(),
    spent interval,
    during int4range,
    body jsonb,
    gone integer,
    CONSTRAINT "Order pkey" PRIMARY KEY (id, "select") WITH (fillfactor = 70),
    CONSTRAINT order_code_key UNIQUE (code) INCLUDE (price) DEFERRABLE INITIALLY DEFERRED,
    CONSTRAINT order_price_check CHECK (price >= 0),
    CONSTRAINT order_customer_fkey FOREIGN KEY ("select", region)
        REFERENCES base.customer (id, region) ON UPDATE CASCADE ON DELETE SET NULL (region),
    CONSTRAINT order_during_excl EXCLUDE USING gist (during WITH &&)
) WITH (fillfactor = 70, toast.autovacuum_enabled = false);
ALTER TABLE public."Order" DROP COLUMN gone;
ALTER TABLE public."Order" ADD CONSTRAINT order_counted_check CHECK (counted > 0) NOT VALID;
ALTER TABLE public."Order" ALTER COLUMN outside SET STORAGE EXTERNAL;
ALTER TABLE public."Order" ALTER COLUMN counted SET STATISTICS 500;
ALTER TABLE public."Order" ALTER COLUMN counted SET (n_distinct = 100);
CREATE INDEX order_partial ON public."Order" (price DESC NULLS LAST, lower(code)) WHERE price IS NOT NULL;
CREATE UNIQUE INDEX order_covering ON public."Order" (big) INCLUDE (code, price) WITH (fillfactor = 80);
CREATE UNIQUE INDEX order_nulls ON public."Order" (region, counted) NULLS NOT DISTINCT;
CREATE INDEX order_hash ON public."Order" USING hash (code);
CREATE INDEX order_body ON public."Order" USING gin (body);
CREATE INDEX "Order Expression" ON public."Order" ((price + 1));
ALTER INDEX public."Order Expression" ALTER COLUMN 1 SET STATISTICS 300;
ALTER TABLE public."Order" CLUSTER ON order_covering;
ALTER TABLE public."Order" REPLICA IDENTITY USING INDEX "Order pkey";
CREATE STATISTICS sales."Order stats" (ndistinct, dependencies) ON "select", region FROM public."Order";
ALTER STATISTICS sales."Order stats" SET STATISTICS 200;
ALTER STATISTICS sales."Order stats" OWNER TO dt_owner;
CREATE RULE order_audit AS ON INSERT TO public."Order" DO ALSO (
    INSERT INTO base.log VALUES ('one');
    INSERT INTO base.log VALUES ('two');
);
CREATE RULE order_keep AS ON DELETE TO public."Order" WHERE old.id < 0 DO INSTEAD NOTHING;
ALTER TABLE public."Order" DISABLE RULE order_keep;
CREATE TRIGGER order_before BEFORE UPDATE OF price, code ON public."Order"
    FOR EACH ROW WHEN (old.price IS DISTINCT FROM new.price) EXECUTE FUNCTION base.touch();
CREATE TRIGGER order_off AFTER INSERT OR DELETE ON public."Order" FOR EACH ROW EXECUTE FUNCTION base.touch('a b', 'c');
CREATE TRIGGER order_always AFTER TRUNCATE ON public."Order" EXECUTE FUNCTION base.touch();
CREATE TRIGGER order_replica BEFORE INSERT ON public."Order" FOR EACH ROW EXECUTE FUNCTION base.touch();
CREATE CONSTRAINT TRIGGER order_later AFTER INSERT ON public."Order" DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION base.touch();
ALTER TABLE public."Order" DISABLE TRIGGER order_off;
ALTER TABLE public."Order" ENABLE ALWAYS TRIGGER order_always;
ALTER TABLE public."Order" ENABLE REPLICA TRIGGER order_replica;
ALTER TABLE public."Order" ENABLE ROW LEVEL SECURITY;
ALTER TABLE public."Order" FORCE ROW LEVEL SECURITY;
CREATE POLICY "Read Own" ON public."Order" FOR SELECT TO dt_reader, "DT Mixed" USING (region = 1);
CREATE POLICY order_write ON public."Order" AS RESTRICTIVE FOR UPDATE USING (region > 0) WITH CHECK (region > 1);
CREATE POLICY order_add ON public."Order" FOR INSERT WITH CHECK (true);
COMMENT ON TABLE public."Order" IS 'it''s the "orders" \ table';
COMMENT ON COLUMN public."Order"."select" IS 'two
lines';
COMMENT ON CONSTRAINT "Order pkey" ON public."Order" IS 'the key';
COMMENT ON CONSTRAINT order_price_check ON public."Order" IS 'never negative';
COMMENT ON INDEX public."Order pkey" IS 'behind the key';
COMMENT ON INDEX public.order_partial IS 'partial';
COMMENT ON SEQUENCE public."Order_id_seq" IS 'numbers';
COMMENT ON STATISTICS sales."Order stats" IS 'together';
COMMENT ON RULE order_audit ON public."Order" IS 'logs';
COMMENT ON TRIGGER order_before ON public."Order" IS 'touches';
COMMENT ON POLICY "Read Own" ON public."Order" IS 'own rows';
ALTER TABLE public."Order" OWNER TO dt_owner;
GRANT SELECT ON public."Order" TO dt_reader;
GRANT INSERT, UPDATE ON public."Order" TO "DT Mixed" WITH GRANT OPTION;
GRANT SELECT ON public."Order" TO PUBLIC;
GRANT SELECT (code, price), UPDATE (price) ON public."Order" TO dt_reader;
GRANT REFERENCES (id) ON public."Order" TO PUBLIC;
REVOKE TRUNCATE, TRIGGER ON public."Order" FROM dt_owner;
GRANT USAGE ON SEQUENCE public."Order_id_seq" TO dt_reader;
GRANT SELECT ON SEQUENCE public."Order Always" TO dt_reader;
"#;

const WEIRD: &str = r#"
CREATE TABLE "Odd Schema"."we""ird.name" (
    "Col.umn" integer,
    "drop" text DEFAULT E'a\\b\nc'
);
COMMENT ON TABLE "Odd Schema"."we""ird.name" IS 'back\slash';
"#;

const UNLOGGED: &str = r#"
CREATE UNLOGGED TABLE sales.unlogged (id serial, value text);
ALTER TABLE sales.unlogged REPLICA IDENTITY FULL;
"#;

const SPACED: &str = r#"
CREATE TABLE sales.spaced (
    id integer PRIMARY KEY USING INDEX TABLESPACE dt_space,
    value integer
) TABLESPACE dt_space;
CREATE INDEX spaced_value ON sales.spaced (value) TABLESPACE dt_space;
ALTER TABLE sales.spaced REPLICA IDENTITY NOTHING;
"#;

const OTHER_METHOD: &str = r#"
CREATE TABLE sales.other_method (id integer) USING dt_heap;
"#;

const TREE: &str = r#"
CREATE TABLE sales.tree (
    id integer PRIMARY KEY,
    parent integer,
    code integer,
    other integer,
    CONSTRAINT tree_parent_fkey FOREIGN KEY (parent) REFERENCES sales.tree (id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX tree_code ON sales.tree (code);
ALTER TABLE sales.tree ADD CONSTRAINT tree_other_fkey FOREIGN KEY (other) REFERENCES sales.tree (code);
"#;

const PARENT: &str = r#"
CREATE TABLE sales.parent (
    id integer NOT NULL,
    note text DEFAULT 'parent',
    plain text DEFAULT 'kept',
    loose integer,
    shared text DEFAULT 'shared',
    CONSTRAINT parent_id_check CHECK (id > 0)
);
"#;

const SECOND_PARENT: &str = r#"
CREATE TABLE sales.second_parent (extra integer);
"#;

const CHILD: &str = r#"
CREATE TABLE sales.child (own text, shared text, CONSTRAINT child_own_check CHECK (own <> ''))
    INHERITS (sales.parent, sales.second_parent);
ALTER TABLE sales.child ALTER COLUMN note SET DEFAULT 'child';
ALTER TABLE sales.child ALTER COLUMN shared DROP DEFAULT;
ALTER TABLE sales.child ALTER COLUMN plain DROP DEFAULT;
ALTER TABLE sales.child ALTER COLUMN loose SET NOT NULL;
"#;

const REVOKED_ALL: &str = r#"
CREATE TABLE sales.silent_grants (id integer);
ALTER TABLE sales.silent_grants OWNER TO dt_owner;
REVOKE ALL ON sales.silent_grants FROM dt_owner;
"#;
