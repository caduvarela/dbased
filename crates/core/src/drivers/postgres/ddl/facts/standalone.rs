//! A sequence or a role on its own.

use sqlx::PgConnection;
use sqlx::postgres::types::Oid;

use super::super::super::details::{column, letter, missing};
use super::super::super::errors::map_sqlx_error;
use super::{LastValue, Membership, Owner, Role, Sequence, StandaloneSequence, access};
use crate::CoreError;

// @NOTE: the view hides the last value from a user without the right, as the function says.
const SEQUENCE_SQL: &str = "\
    SELECT quote_ident(n.nspname) || '.' || quote_ident(c.relname) AS name, \
        format_type(q.seqtypid, NULL) AS type_name, q.seqstart, q.seqincrement, q.seqmin, \
        q.seqmax, q.seqcache, q.seqcycle, c.relpersistence = 'u' AS unlogged, \
        obj_description(c.oid, 'pg_class') AS comment, d.deptype::text AS dependency, \
        quote_ident(tn.nspname) || '.' || quote_ident(t.relname) AS table_name, \
        quote_ident(a.attname) AS column_name, \
        has_sequence_privilege(c.oid, 'USAGE, SELECT') AS readable, s.last_value \
    FROM pg_class c \
    JOIN pg_namespace n ON n.oid = c.relnamespace \
    JOIN pg_sequence q ON q.seqrelid = c.oid \
    LEFT JOIN pg_sequences s ON s.schemaname = n.nspname AND s.sequencename = c.relname \
    LEFT JOIN pg_depend d ON d.classid = 'pg_class'::regclass AND d.objid = c.oid \
        AND d.refclassid = 'pg_class'::regclass AND d.refobjsubid > 0 \
        AND d.deptype IN ('a', 'i') \
    LEFT JOIN pg_class t ON t.oid = d.refobjid \
    LEFT JOIN pg_namespace tn ON tn.oid = t.relnamespace \
    LEFT JOIN pg_attribute a ON a.attrelid = d.refobjid AND a.attnum = d.refobjsubid \
    WHERE c.oid = $1";

// @NOTE: `pg_roles` masks the password and its settings are only counted, as they may hold
// secrets. `'pg_authid'` only names the catalog of the comment; that table is never read.
const ROLE_SQL: &str = "\
    SELECT r.oid, quote_ident(r.rolname) AS name, r.rolsuper, r.rolinherit, r.rolcreaterole, \
        r.rolcreatedb, r.rolcanlogin, r.rolreplication, r.rolbypassrls, r.rolconnlimit, \
        r.rolvaliduntil::text AS valid_until, \
        shobj_description(r.oid, 'pg_authid') AS comment, \
        (SELECT COALESCE(sum(cardinality(s.setconfig)), 0)::int8 \
            FROM pg_db_role_setting s WHERE s.setrole = r.oid) AS settings \
    FROM pg_roles r WHERE r.rolname = $1";

// @NOTE: since Postgres 16 there is a row for each grantor, and the options `inherit` and
// `set`, read through `to_jsonb` as they are absent before it.
const MEMBERSHIPS_SQL: &str = "\
    SELECT quote_ident(r.rolname) AS name, bool_or(m.admin_option) AS admin, \
        bool_or((to_jsonb(m) ->> 'inherit_option')::boolean) AS inherit, \
        bool_or((to_jsonb(m) ->> 'set_option')::boolean) AS set \
    FROM pg_auth_members m JOIN pg_roles r ON r.oid = m.roleid \
    WHERE m.member = $1 \
    GROUP BY r.rolname ORDER BY 1";

pub(in super::super) async fn sequence(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<StandaloneSequence, CoreError> {
    let row = sqlx::query(SEQUENCE_SQL)
        .bind(oid)
        .fetch_optional(&mut *connection)
        .await
        .map_err(map_sqlx_error)?
        .ok_or_else(|| missing("the sequence was dropped while it was read".to_owned()))?;
    let sequence = Sequence {
        oid,
        name: column(&row, "name")?,
        column: String::new(),
        type_name: column(&row, "type_name")?,
        start: column(&row, "seqstart")?,
        increment: column(&row, "seqincrement")?,
        minimum: column(&row, "seqmin")?,
        maximum: column(&row, "seqmax")?,
        cache: column(&row, "seqcache")?,
        cycle: column(&row, "seqcycle")?,
        unlogged: column(&row, "unlogged")?,
        comment: column(&row, "comment")?,
    };
    let table: Option<String> = column(&row, "table_name")?;
    let owner = match table {
        Some(table) => Some(Owner {
            identity: letter(&row, "dependency")? == 'i',
            table,
            column: column(&row, "column_name")?,
        }),
        None => None,
    };
    let last_value = if column(&row, "readable")? {
        match column::<Option<i64>>(&row, "last_value")? {
            Some(value) => LastValue::Value(value),
            None => LastValue::Unused,
        }
    } else {
        LastValue::Hidden
    };
    let access = access::relation(connection, oid, "SEQUENCE", &sequence.name, &[]).await?;
    Ok(StandaloneSequence {
        sequence,
        owner,
        last_value,
        access,
    })
}

pub(in super::super) async fn role(
    connection: &mut PgConnection,
    name: &str,
) -> Result<Option<Role>, CoreError> {
    let found = sqlx::query(ROLE_SQL)
        .bind(name)
        .fetch_optional(&mut *connection)
        .await
        .map_err(map_sqlx_error)?;
    let Some(row) = found else {
        return Ok(None);
    };
    let oid: Oid = column(&row, "oid")?;
    let settings: i64 = column(&row, "settings")?;
    Ok(Some(Role {
        name: column(&row, "name")?,
        superuser: column(&row, "rolsuper")?,
        inherit: column(&row, "rolinherit")?,
        create_role: column(&row, "rolcreaterole")?,
        create_database: column(&row, "rolcreatedb")?,
        login: column(&row, "rolcanlogin")?,
        replication: column(&row, "rolreplication")?,
        bypass_row_security: column(&row, "rolbypassrls")?,
        connection_limit: column(&row, "rolconnlimit")?,
        valid_until: column(&row, "valid_until")?,
        comment: column(&row, "comment")?,
        settings: u64::try_from(settings).unwrap_or(0),
        memberships: memberships(connection, oid).await?,
    }))
}

async fn memberships(
    connection: &mut PgConnection,
    member: Oid,
) -> Result<Vec<Membership>, CoreError> {
    let rows = sqlx::query(MEMBERSHIPS_SQL)
        .bind(member)
        .fetch_all(connection)
        .await
        .map_err(map_sqlx_error)?;
    rows.iter()
        .map(|row| {
            Ok(Membership {
                role: column(row, "name")?,
                admin: column(row, "admin")?,
                inherit: column(row, "inherit")?,
                set: column(row, "set")?,
            })
        })
        .collect()
}
