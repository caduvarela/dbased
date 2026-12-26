//! The literal text of each row of docs/PROJECT.md 19.4.

use dbased_commands::DdlGap;

use super::super::facts::{
    Access, Column, Constraint, Identity, Index, PartitionOf, Policy, Privilege, ReplicaIdentity,
    Routine, Rule, Sequence, Statistics, Table, Trigger, View,
};
use super::text::literal;
use super::{routine, script, table, view};

fn named(name: &str) -> Table {
    Table {
        name: name.to_owned(),
        ..Table::default()
    }
}

fn column(name: &str, type_name: &str) -> Column {
    Column {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        local: true,
        ..Column::default()
    }
}

fn sequence(name: &str) -> Sequence {
    Sequence {
        name: name.to_owned(),
        column: "id".to_owned(),
        type_name: "integer".to_owned(),
        start: 1,
        increment: 1,
        minimum: 1,
        maximum: 100,
        cache: 1,
        ..Sequence::default()
    }
}

fn constraint(name: &str, definition: &str) -> Constraint {
    Constraint {
        name: name.to_owned(),
        definition: definition.to_owned(),
        validated: true,
        ..Constraint::default()
    }
}

const OPTIONS: &str = "START WITH 1 INCREMENT BY 1 MINVALUE 1 MAXVALUE 100 CACHE 1 NO CYCLE";

#[test]
fn a_serial_sequence_comes_before_the_table_and_is_owned_after_it() {
    let mut facts = named("public.t");
    facts.sequences = vec![sequence("public.t_id_seq")];
    let mut id = column("id", "integer");
    id.default = Some("nextval('public.t_id_seq'::regclass)".to_owned());
    id.not_null = true;
    facts.columns = vec![id];

    let statements = table(&facts);

    let create = format!("CREATE SEQUENCE public.t_id_seq\n    AS integer {OPTIONS};");
    assert_eq!(
        statements,
        [
            create.as_str(),
            "CREATE TABLE public.t (\n    id integer DEFAULT nextval('public.t_id_seq'::regclass) \
             NOT NULL\n);",
            "ALTER SEQUENCE public.t_id_seq OWNED BY public.t.id;",
        ]
    );
}

#[test]
fn a_column_holds_compression_collation_identity_and_generation() {
    let mut facts = named("public.t");
    let mut packed = column("packed", "text");
    packed.compression = Some("lz4");
    packed.collation = Some("pg_catalog.\"C\"".to_owned());
    let mut always = column("id", "integer");
    always.identity = Some(Identity {
        always: true,
        sequence: sequence("public.s"),
    });
    always.not_null = true;
    let mut generated = column("twice", "integer");
    generated.generated = Some("(id * 2)".to_owned());
    facts.columns = vec![packed, always, generated];

    let expected = format!(
        "CREATE TABLE public.t (\n    \
         packed text COMPRESSION lz4 COLLATE pg_catalog.\"C\",\n    \
         id integer GENERATED ALWAYS AS IDENTITY (SEQUENCE NAME public.s {OPTIONS}) NOT NULL,\n    \
         twice integer GENERATED ALWAYS AS ((id * 2)) STORED\n);"
    );
    assert_eq!(table(&facts), [expected]);
}

#[test]
fn constraints_are_inside_unless_not_validated_or_waiting_for_an_index() {
    let mut facts = named("public.t");
    let mut late = constraint("late", "CHECK ((a > 0)) NOT VALID");
    late.validated = false;
    let mut self_reference = constraint("own", "FOREIGN KEY (a) REFERENCES public.t(b)");
    self_reference.needs_index = true;
    facts.constraints = vec![
        constraint("t_pkey", "PRIMARY KEY (a)"),
        late,
        self_reference,
    ];
    facts.indexes = vec![
        Index {
            name: "public.t_pkey".to_owned(),
            options: vec!["fillfactor=70".to_owned()],
            ..Index::default()
        },
        Index {
            name: "public.t_b".to_owned(),
            definition: Some("CREATE UNIQUE INDEX t_b ON public.t USING btree (b)".to_owned()),
            ..Index::default()
        },
    ];

    assert_eq!(
        table(&facts),
        [
            "CREATE TABLE public.t (\n    CONSTRAINT t_pkey PRIMARY KEY (a)\n);",
            "ALTER TABLE public.t ADD CONSTRAINT late CHECK ((a > 0)) NOT VALID;",
            "ALTER INDEX public.t_pkey SET (fillfactor='70');",
            "CREATE UNIQUE INDEX t_b ON public.t USING btree (b);",
            "ALTER TABLE public.t ADD CONSTRAINT own FOREIGN KEY (a) REFERENCES public.t(b);",
        ]
    );
}

#[test]
fn the_clauses_of_the_table_follow_its_columns() {
    let mut facts = named("public.t");
    facts.unlogged = true;
    facts.parents = vec!["public.a".to_owned(), "public.b".to_owned()];
    facts.partition_key = Some("RANGE (x)".to_owned());
    facts.access_method = Some("columnar".to_owned());
    facts.options = vec![
        "fillfactor=70".to_owned(),
        "toast.autovacuum_enabled=false".to_owned(),
    ];
    facts.tablespace = Some("fast".to_owned());

    assert_eq!(
        table(&facts),
        ["CREATE UNLOGGED TABLE public.t ()\n\
          INHERITS (public.a, public.b)\n\
          PARTITION BY RANGE (x)\n\
          USING columnar\n\
          WITH (fillfactor='70', toast.autovacuum_enabled='false')\n\
          TABLESPACE fast;"]
    );
}

#[test]
fn a_child_writes_only_what_it_changed_and_its_column_settings() {
    let mut facts = named("public.child");
    facts.parents = vec!["public.parent".to_owned()];
    let mut changed = column("a", "text");
    changed.local = false;
    changed.default = Some("'child'::text".to_owned());
    changed.parent_default = Some("'parent'::text".to_owned());
    let mut dropped = column("b", "text");
    dropped.local = false;
    dropped.parent_default = Some("1".to_owned());
    let mut required = column("c", "text");
    required.local = false;
    required.not_null = true;
    let mut own = column("d", "text");
    own.storage = Some("EXTERNAL");
    own.statistics = Some(500);
    own.options = vec!["n_distinct=100".to_owned()];
    let mut merged = column("e", "text");
    merged.parent_default = Some("1".to_owned());
    facts.columns = vec![changed, dropped, required, own, merged];

    let alter = "ALTER TABLE ONLY public.child ALTER COLUMN";
    assert_eq!(
        table(&facts)[1..],
        [
            format!("{alter} a SET DEFAULT 'child'::text;"),
            format!("{alter} b DROP DEFAULT;"),
            format!("{alter} c SET NOT NULL;"),
            format!("{alter} d SET STORAGE EXTERNAL;"),
            format!("{alter} d SET STATISTICS 500;"),
            format!("{alter} d SET (n_distinct='100');"),
            format!("{alter} e DROP DEFAULT;"),
        ]
    );
}

#[test]
fn a_partition_is_a_full_table_then_attached() {
    let mut facts = named("public.p1");
    facts.partition_of = Some(PartitionOf {
        parent: "public.p".to_owned(),
        bound: "FOR VALUES IN (1)".to_owned(),
    });
    facts.columns = vec![column("a", "integer")];
    facts.replica_identity = ReplicaIdentity::Full;

    assert_eq!(
        table(&facts),
        [
            "CREATE TABLE public.p1 (\n    a integer\n);",
            "ALTER TABLE ONLY public.p1 REPLICA IDENTITY FULL;",
            "ALTER TABLE ONLY public.p ATTACH PARTITION public.p1 FOR VALUES IN (1);",
        ]
    );
}

#[test]
fn index_marks_statistics_rules_and_triggers_keep_their_state() {
    let mut facts = named("public.t");
    facts.indexes = vec![Index {
        name: "public.i".to_owned(),
        short_name: "i".to_owned(),
        definition: Some("CREATE INDEX i ON public.t USING btree (a)".to_owned()),
        tablespace: Some("fast".to_owned()),
        statistics: vec![(1, 300)],
        clustered: true,
        replica_identity: true,
        ..Index::default()
    }];
    facts.statistics = vec![Statistics {
        name: "public.s".to_owned(),
        definition: "CREATE STATISTICS public.s ON a, b FROM public.t".to_owned(),
        target: Some(10),
        owner: "me".to_owned(),
        comment: None,
    }];
    facts.rules = vec![Rule {
        name: "r".to_owned(),
        definition: "CREATE RULE r AS ON DELETE TO public.t DO INSTEAD NOTHING;".to_owned(),
        enabled: 'D',
        comment: None,
    }];
    let trigger = |name: &str, definition: Option<&str>, enabled, parent_enabled| Trigger {
        name: name.to_owned(),
        definition: definition.map(str::to_owned),
        enabled,
        parent_enabled,
        comment: None,
    };
    facts.triggers = vec![
        trigger("own", Some("CREATE TRIGGER own ..."), 'A', None),
        trigger("same_clone", None, 'D', Some('D')),
        trigger("changed_clone", None, 'O', Some('D')),
    ];

    assert_eq!(
        table(&facts)[1..],
        [
            "CREATE INDEX i ON public.t USING btree (a);",
            "ALTER INDEX public.i SET TABLESPACE fast;",
            "ALTER INDEX public.i ALTER COLUMN 1 SET STATISTICS 300;",
            "ALTER TABLE public.t CLUSTER ON i;",
            "ALTER TABLE ONLY public.t REPLICA IDENTITY USING INDEX i;",
            "CREATE STATISTICS public.s ON a, b FROM public.t;",
            "ALTER STATISTICS public.s SET STATISTICS 10;",
            "CREATE RULE r AS ON DELETE TO public.t DO INSTEAD NOTHING;",
            "ALTER TABLE public.t DISABLE RULE r;",
            "CREATE TRIGGER own ...;",
            "ALTER TABLE ONLY public.t ENABLE ALWAYS TRIGGER own;",
            "ALTER TABLE ONLY public.t ENABLE TRIGGER changed_clone;",
            "-- Owner and privileges\nALTER STATISTICS public.s OWNER TO me;",
        ]
    );
}

#[test]
fn row_security_and_policies() {
    let mut facts = named("public.t");
    facts.row_security = true;
    facts.forced_row_security = true;
    facts.policies = vec![Policy {
        name: "p".to_owned(),
        permissive: false,
        command: 'w',
        roles: vec!["a".to_owned(), "b".to_owned()],
        using: Some("x > 0".to_owned()),
        check: Some("x > 1".to_owned()),
        comment: Some("why".to_owned()),
    }];

    assert_eq!(
        table(&facts)[1..],
        [
            "ALTER TABLE public.t ENABLE ROW LEVEL SECURITY;",
            "ALTER TABLE ONLY public.t FORCE ROW LEVEL SECURITY;",
            "CREATE POLICY p ON public.t AS RESTRICTIVE FOR UPDATE TO a, b\n    USING (x > 0)\n    \
             WITH CHECK (x > 1);",
            "COMMENT ON POLICY p ON public.t IS 'why';",
        ]
    );
}

#[test]
fn comments_quote_text_that_holds_quotes_and_backslashes() {
    assert_eq!(literal("it's"), "'it''s'");
    assert_eq!(literal("C:\\temp's"), "E'C:\\\\temp''s'");

    let mut facts = named("public.t");
    facts.comment = Some("a table".to_owned());
    let mut noted = column("a", "integer");
    noted.comment = Some("a column".to_owned());
    facts.columns = vec![noted];
    let mut checked = constraint("c", "CHECK (true)");
    checked.comment = Some("a constraint".to_owned());
    facts.constraints = vec![checked];

    assert_eq!(
        table(&facts)[1..],
        [
            "COMMENT ON TABLE public.t IS 'a table';",
            "COMMENT ON COLUMN public.t.a IS 'a column';",
            "COMMENT ON CONSTRAINT c ON public.t IS 'a constraint';",
        ]
    );
}

fn privilege(granted: bool, column: Option<&str>, grantee: &str, privilege: &str) -> Privilege {
    Privilege {
        granted,
        column: column.map(str::to_owned),
        grantee: grantee.to_owned(),
        privilege: privilege.to_owned(),
        grantable: false,
    }
}

#[test]
fn owner_and_privileges_come_last_under_their_own_line() {
    let mut facts = named("public.t");
    let mut grantable = privilege(true, None, "b", "SELECT");
    grantable.grantable = true;
    facts.access = vec![
        Access {
            kind: "TABLE",
            name: "public.t".to_owned(),
            owner: Some("me".to_owned()),
            privileges: vec![
                privilege(false, None, "me", "DELETE"),
                privilege(false, None, "me", "TRUNCATE"),
                grantable,
                privilege(true, Some("a"), "PUBLIC", "SELECT"),
                privilege(true, Some("a"), "PUBLIC", "UPDATE"),
            ],
        },
        Access {
            kind: "SEQUENCE",
            name: "public.s".to_owned(),
            owner: None,
            privileges: vec![privilege(true, None, "b", "USAGE")],
        },
    ];

    assert_eq!(
        table(&facts)[1..],
        [
            "-- Owner and privileges\nALTER TABLE public.t OWNER TO me;",
            "REVOKE DELETE, TRUNCATE ON TABLE public.t FROM me;",
            "GRANT SELECT ON TABLE public.t TO b WITH GRANT OPTION;",
            "GRANT SELECT (a), UPDATE (a) ON TABLE public.t TO PUBLIC;",
            "GRANT USAGE ON SEQUENCE public.s TO b;",
        ]
    );
}

#[test]
fn views_and_materialized_views() {
    let mut facts = View {
        name: "public.v".to_owned(),
        options: vec!["security_barrier=true".to_owned()],
        definition: " SELECT 1 AS a;".to_owned(),
        ..View::default()
    };
    let mut defaulted = column("a", "integer");
    defaulted.default = Some("2".to_owned());
    facts.columns = vec![defaulted];

    assert_eq!(
        view(&facts),
        [
            "CREATE VIEW public.v WITH (security_barrier='true') AS\n SELECT 1 AS a;",
            "ALTER VIEW public.v ALTER COLUMN a SET DEFAULT 2;",
        ]
    );

    facts.materialized = true;
    facts.options = Vec::new();
    facts.access_method = Some("heap2".to_owned());
    facts.tablespace = Some("fast".to_owned());
    facts.columns = Vec::new();
    assert_eq!(
        view(&facts),
        [
            "CREATE MATERIALIZED VIEW public.v USING heap2 TABLESPACE fast AS\n SELECT 1 AS a\n\
          WITH NO DATA;"
        ]
    );
}

#[test]
fn a_routine_is_the_text_of_the_server_then_its_comment_and_access() {
    let facts = Routine {
        procedure: true,
        signature: "public.p()".to_owned(),
        definition: "CREATE OR REPLACE PROCEDURE public.p()\n LANGUAGE sql\nAS $$ $$\n".to_owned(),
        comment: Some("does".to_owned()),
        access: Access {
            kind: "PROCEDURE",
            name: "public.p()".to_owned(),
            owner: Some("me".to_owned()),
            privileges: vec![privilege(false, None, "PUBLIC", "EXECUTE")],
        },
    };

    assert_eq!(
        routine(&facts),
        [
            "CREATE OR REPLACE PROCEDURE public.p()\n LANGUAGE sql\nAS $$ $$;",
            "COMMENT ON PROCEDURE public.p() IS 'does';",
            "-- Owner and privileges\nALTER PROCEDURE public.p() OWNER TO me;",
            "REVOKE EXECUTE ON PROCEDURE public.p() FROM PUBLIC;",
        ]
    );
}

#[test]
fn a_line_break_in_a_name_cannot_end_the_warning_comment() {
    let gaps = [DdlGap::InvalidIndex {
        name: "public.\"a\ndrop table x; --\"".to_owned(),
    }];

    let text = script(
        "\"public\".\"t\r\nselect 1\"",
        &gaps,
        &["SELECT 1;".to_owned()],
    );

    assert_eq!(
        text,
        "-- INCOMPLETE: this does not recreate everything \"public\".\"t  select 1\" has. \
         Missing:\n--   index public.\"a drop table x; --\" is invalid in the database\n\n\
         SELECT 1;\n"
    );
    assert_eq!(script("x", &[], &["SELECT 1;".to_owned()]), "SELECT 1;\n");
}
