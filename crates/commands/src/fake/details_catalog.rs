//! What the fake knows about each object of its catalog (docs/PROJECT.md 19.8).

use crate::{
    ColumnDetail, ColumnExtra, DatabaseKind, Ddl, DdlGap, DdlOrigin, DetailLimit, DetailSection,
    DetailUnavailable, Details, IndexColumn, IndexDetail, IndexKeyKind, IndexState, KeyDetail,
    KeyKind, ObjectSize, ObjectSummary, ReferenceDetail, ReferentialAction, RelationKind,
    RowEstimate, TableName, TriggerDetail, TriggerEnabled, TriggerEvent, TriggerTiming,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Known {
    Users,
    Orders,
    Invoices,
    ActiveUsers,
    Notes,
    RecentNotes,
    /// Created by a script, or generated: one `id` column and nothing else.
    Plain,
}

impl Known {
    pub fn of(table: &TableName) -> Self {
        match (table.schema.as_str(), table.name.as_str()) {
            ("public", "users") => Self::Users,
            ("public", "orders") => Self::Orders,
            ("sales", "invoices") => Self::Invoices,
            ("public", "active_users") => Self::ActiveUsers,
            ("main", "notes") => Self::Notes,
            ("main", "recent_notes") => Self::RecentNotes,
            _ => Self::Plain,
        }
    }

    fn is_view(self) -> bool {
        matches!(self, Self::ActiveUsers | Self::RecentNotes)
    }
}

pub(super) fn relation(
    kind: DatabaseKind,
    table: &TableName,
    known: Known,
    section: DetailSection,
) -> Details {
    let not_applicable = Details::Unavailable(DetailUnavailable::NotApplicable);
    match section {
        DetailSection::Columns => Details::Columns {
            summary: summary(kind, known),
            columns: columns(kind, known),
        },
        DetailSection::Indexes | DetailSection::Keys if known.is_view() => not_applicable,
        DetailSection::Indexes => Details::Indexes(indexes(kind, known)),
        DetailSection::Keys => Details::Keys {
            own: own_keys(known),
            referenced_by: references(known),
            limits: match kind {
                DatabaseKind::Sqlite => vec![DetailLimit::ChecksOnlyInDdl],
                DatabaseKind::Postgres | DatabaseKind::MySql => Vec::new(),
            },
        },
        DetailSection::Triggers if hides_triggers(kind, known) => {
            Details::Unavailable(DetailUnavailable::TriggersHidden)
        }
        DetailSection::Triggers => Details::Triggers(triggers(known)),
        DetailSection::Ddl => Details::Ddl(ddl(kind, table, known)),
    }
}

fn hides_triggers(kind: DatabaseKind, known: Known) -> bool {
    kind == DatabaseKind::MySql && known == Known::Invoices
}

fn summary(kind: DatabaseKind, known: Known) -> ObjectSummary {
    let relation = if known.is_view() {
        RelationKind::View
    } else {
        RelationKind::Table
    };
    let rows = match known {
        Known::Users => Some(500),
        Known::Orders => Some(450),
        Known::Invoices => Some(30),
        _ => None,
    };
    let mut summary = ObjectSummary {
        kind: relation,
        comment: (known == Known::Users).then(|| "People who can sign in".to_string()),
        owner: None,
        engine: None,
        partitions: 0,
        size: None,
        rows: rows.map_or(RowEstimate::Unknown, RowEstimate::About),
    };
    let size = rows.map(|rows| ObjectSize {
        table_bytes: rows * 128,
        index_bytes: rows * 48,
        exact: kind == DatabaseKind::Postgres,
    });
    match kind {
        DatabaseKind::Postgres => {
            summary.owner = Some("dbased".to_string());
            summary.size = size;
            if known == Known::Invoices {
                summary.rows = RowEstimate::NotAnalyzed;
            }
        }
        DatabaseKind::MySql => {
            summary.engine = (!known.is_view()).then(|| "InnoDB".to_string());
            summary.size = size;
        }
        // @NOTE: SQLite has no cheap size or row count.
        DatabaseKind::Sqlite => summary.rows = RowEstimate::Unknown,
    }
    summary
}

fn column(position: u32, name: &str, type_name: &str, nullable: bool) -> ColumnDetail {
    ColumnDetail {
        position,
        name: name.to_string(),
        type_name: type_name.to_string(),
        nullable,
        default: None,
        primary_key: false,
        foreign_key: false,
        extras: Vec::new(),
        collation: None,
        comment: None,
    }
}

fn primary(column: ColumnDetail, kind: DatabaseKind) -> ColumnDetail {
    let extras = match kind {
        DatabaseKind::Postgres => vec![ColumnExtra::IdentityByDefault],
        DatabaseKind::MySql => vec![ColumnExtra::AutoIncrement],
        DatabaseKind::Sqlite => Vec::new(),
    };
    ColumnDetail {
        primary_key: true,
        extras,
        ..column
    }
}

fn columns(kind: DatabaseKind, known: Known) -> Vec<ColumnDetail> {
    match known {
        Known::Users => vec![
            primary(column(1, "id", "bigint", false), kind),
            column(2, "email", "text", false),
            ColumnDetail {
                comment: Some("Shown instead of the email".to_string()),
                ..column(3, "nickname", "text", true)
            },
        ],
        // @NOTE: no primary key, as in the browse of the same table.
        Known::Orders => vec![
            ColumnDetail {
                extras: vec![ColumnExtra::IdentityAlways],
                ..column(1, "id", "bigint", false)
            },
            ColumnDetail {
                foreign_key: true,
                ..column(2, "user_id", "bigint", false)
            },
            ColumnDetail {
                default: Some("0".to_string()),
                ..column(3, "total", "numeric", false)
            },
        ],
        Known::Invoices => vec![
            column(1, "id", "bigint", false),
            column(2, "paid_at", "timestamp", true),
        ],
        Known::ActiveUsers => vec![
            column(1, "id", "bigint", true),
            column(2, "email", "text", true),
        ],
        Known::Notes => vec![
            primary(column(1, "id", "INTEGER", false), kind),
            column(2, "body", "TEXT", true),
        ],
        Known::RecentNotes => vec![column(1, "body", "TEXT", true)],
        Known::Plain => vec![column(1, "id", "integer", false)],
    }
}

fn index(name: &str, column: &str, definition: &str) -> IndexDetail {
    IndexDetail {
        name: name.to_string(),
        columns: vec![IndexColumn {
            expression: Some(column.to_string()),
            descending: false,
        }],
        unique: false,
        method: None,
        condition: None,
        included: Vec::new(),
        size_bytes: None,
        states: Vec::new(),
        backs: None,
        comment: None,
        definition: Some(definition.to_string()),
    }
}

fn indexes(kind: DatabaseKind, known: Known) -> Vec<IndexDetail> {
    let mut indexes = match known {
        Known::Users => vec![
            IndexDetail {
                unique: true,
                backs: Some(IndexKeyKind::Primary),
                ..index(
                    "users_pkey",
                    "id",
                    "CREATE UNIQUE INDEX users_pkey ON public.users (id)",
                )
            },
            index(
                "users_nickname_idx",
                "nickname",
                "CREATE INDEX users_nickname_idx ON public.users (nickname)",
            ),
        ],
        Known::Orders => vec![IndexDetail {
            unique: true,
            backs: Some(IndexKeyKind::Unique),
            ..index(
                "orders_id_key",
                "id",
                "CREATE UNIQUE INDEX orders_id_key ON public.orders (id)",
            )
        }],
        // @NOTE: only Postgres keeps an index it could not finish building.
        Known::Invoices if kind == DatabaseKind::Postgres => vec![IndexDetail {
            states: vec![IndexState::Invalid],
            ..index(
                "invoices_paid_at_idx",
                "paid_at",
                "CREATE INDEX invoices_paid_at_idx ON sales.invoices (paid_at)",
            )
        }],
        _ => Vec::new(),
    };
    let method = match kind {
        DatabaseKind::Postgres => Some("btree"),
        DatabaseKind::MySql => Some("BTREE"),
        DatabaseKind::Sqlite => None,
    };
    for index in &mut indexes {
        index.method = method.map(str::to_string);
        index.size_bytes = (kind == DatabaseKind::Postgres).then_some(16_384);
    }
    indexes
}

fn key(kind: KeyKind, name: Option<&str>, column: &str) -> KeyDetail {
    KeyDetail {
        kind,
        name: name.map(str::to_string),
        columns: vec![column.to_string()],
        states: Vec::new(),
    }
}

fn users_table() -> TableName {
    TableName {
        schema: "public".to_string(),
        name: "users".to_string(),
    }
}

fn own_keys(known: Known) -> Vec<KeyDetail> {
    match known {
        Known::Users => vec![key(KeyKind::Primary, Some("users_pkey"), "id")],
        Known::Orders => vec![
            key(KeyKind::Unique, Some("orders_id_key"), "id"),
            key(
                KeyKind::Foreign {
                    target: users_table(),
                    target_columns: vec!["id".to_string()],
                    on_update: ReferentialAction::NoAction,
                    on_delete: ReferentialAction::Cascade,
                },
                Some("orders_user_id_fkey"),
                "user_id",
            ),
        ],
        Known::Notes => vec![key(KeyKind::Primary, None, "id")],
        _ => Vec::new(),
    }
}

fn references(known: Known) -> Vec<ReferenceDetail> {
    if known != Known::Users {
        return Vec::new();
    }
    vec![ReferenceDetail {
        table: TableName {
            schema: "public".to_string(),
            name: "orders".to_string(),
        },
        name: Some("orders_user_id_fkey".to_string()),
        columns: vec!["user_id".to_string()],
        referenced_columns: vec!["id".to_string()],
        on_update: ReferentialAction::NoAction,
        on_delete: ReferentialAction::Cascade,
    }]
}

fn triggers(known: Known) -> Vec<TriggerDetail> {
    if known != Known::Users {
        return Vec::new();
    }
    let definition = "CREATE TRIGGER users_touch BEFORE UPDATE ON public.users \
                      FOR EACH ROW EXECUTE FUNCTION public.touch()";
    vec![TriggerDetail {
        name: "users_touch".to_string(),
        timing: Some(TriggerTiming::Before),
        events: vec![TriggerEvent::Update {
            columns: Vec::new(),
        }],
        action: Some("public.touch()".to_string()),
        enabled: TriggerEnabled::Yes,
        from_parent: None,
        definition: Some(definition.to_string()),
    }]
}

fn origin(kind: DatabaseKind) -> DdlOrigin {
    match kind {
        DatabaseKind::Postgres => DdlOrigin::Rebuilt,
        DatabaseKind::MySql => DdlOrigin::Server,
        DatabaseKind::Sqlite => DdlOrigin::AsTyped,
    }
}

fn ddl(kind: DatabaseKind, table: &TableName, known: Known) -> Ddl {
    let name = format!("{}.{}", table.schema, table.name);
    let body = match known {
        Known::Users => format!(
            "CREATE TABLE {name} (\n    id bigint NOT NULL,\n    email text NOT NULL,\n    \
             nickname text,\n    CONSTRAINT users_pkey PRIMARY KEY (id)\n);\n\n\
             CREATE INDEX users_nickname_idx ON {name} (nickname);\n\n\
             CREATE TRIGGER users_touch BEFORE UPDATE ON {name} \
             FOR EACH ROW EXECUTE FUNCTION public.touch();\n"
        ),
        Known::Orders => format!(
            "CREATE TABLE {name} (\n    id bigint NOT NULL,\n    user_id bigint NOT NULL,\n    \
             total numeric DEFAULT 0 NOT NULL,\n    CONSTRAINT orders_id_key UNIQUE (id),\n    \
             CONSTRAINT orders_user_id_fkey FOREIGN KEY (user_id) \
             REFERENCES public.users (id) ON DELETE CASCADE\n);\n"
        ),
        Known::Invoices => {
            format!("CREATE TABLE {name} (\n    id bigint NOT NULL,\n    paid_at timestamp\n);\n")
        }
        Known::ActiveUsers => {
            format!("CREATE VIEW {name} AS\n SELECT id, email\n   FROM public.users;\n")
        }
        Known::Notes => "CREATE TABLE notes (\n  id INTEGER PRIMARY KEY, -- the row id\n  \
                         body TEXT\n);\n"
            .to_string(),
        Known::RecentNotes => {
            "CREATE VIEW recent_notes AS SELECT body FROM notes ORDER BY id DESC;\n".to_string()
        }
        Known::Plain => format!("CREATE TABLE {name} (\n    id integer NOT NULL\n);\n"),
    };
    let gaps = gaps(kind, known);
    Ddl {
        sql: with_warning(table, &gaps, body),
        origin: origin(kind),
        gaps: gaps.into_iter().map(|(gap, _)| gap).collect(),
        notes: Vec::new(),
    }
}

/// Each gap with its line of the comment.
fn gaps(kind: DatabaseKind, known: Known) -> Vec<(DdlGap, &'static str)> {
    if known != Known::Invoices {
        return Vec::new();
    }
    match kind {
        DatabaseKind::Postgres => vec![(
            DdlGap::InvalidIndex {
                name: "sales.invoices_paid_at_idx".to_string(),
            },
            "index sales.invoices_paid_at_idx is invalid in the database",
        )],
        DatabaseKind::MySql => vec![(
            DdlGap::TriggersHidden,
            "the database does not show triggers to this user",
        )],
        DatabaseKind::Sqlite => Vec::new(),
    }
}

fn with_warning(table: &TableName, gaps: &[(DdlGap, &str)], body: String) -> String {
    if gaps.is_empty() {
        return body;
    }
    let mut text = format!(
        "-- INCOMPLETE: this does not recreate everything \"{}\".\"{}\" has. Missing:\n",
        table.schema, table.name
    );
    for (_, line) in gaps {
        text.push_str("--   ");
        text.push_str(line);
        text.push('\n');
    }
    text.push('\n');
    text.push_str(&body);
    text
}

/// `None` when the catalog has no routine with exactly this signature.
pub(super) fn routine(
    kind: DatabaseKind,
    schema: &str,
    name: &str,
    arguments: &str,
    procedure: bool,
) -> Option<Ddl> {
    if kind == DatabaseKind::Sqlite || schema != "public" {
        return None;
    }
    let sql = match (name, arguments, procedure) {
        ("order_total", "order_id bigint", false) => {
            "CREATE FUNCTION public.order_total(order_id bigint) RETURNS numeric\n\
             LANGUAGE sql\n\
             AS $$ SELECT total FROM public.orders WHERE id = order_id $$;\n"
        }
        ("order_total", "order_id bigint, currency text", false) => {
            "CREATE FUNCTION public.order_total(order_id bigint, currency text) RETURNS numeric\n\
             LANGUAGE sql\n\
             AS $$ SELECT public.convert(public.order_total(order_id), currency) $$;\n"
        }
        ("archive_orders", "before date", true) => {
            "CREATE PROCEDURE public.archive_orders(before date)\n\
             LANGUAGE sql\n\
             AS $$ DELETE FROM public.orders WHERE created_at < before $$;\n"
        }
        _ => return None,
    };
    Some(Ddl {
        sql: sql.to_string(),
        origin: origin(kind),
        gaps: Vec::new(),
        notes: Vec::new(),
    })
}
