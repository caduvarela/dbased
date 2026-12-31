//! A table or view: itself, its columns, sequences and constraints.

use sqlx::PgConnection;
use sqlx::postgres::PgRow;
use sqlx::postgres::types::Oid;

use super::super::super::details::{column, letter, missing};
use super::super::super::errors::map_sqlx_error;
use super::super::defined;
use super::{
    Column, Constraint, Identity, NotNull, PartitionOf, ReplicaIdentity, Sequence, Table, View,
};
use crate::CoreError;

const RELATION_SQL: &str = "\
    SELECT quote_ident(n.nspname) || '.' || quote_ident(c.relname) AS name, \
        c.relpersistence = 'u' AS unlogged, \
        COALESCE(c.reloptions, '{}') || ARRAY(SELECT 'toast.' || o \
            FROM pg_class t, unnest(t.reloptions) o WHERE t.oid = c.reltoastrelid) AS options, \
        (SELECT quote_ident(s.spcname) FROM pg_tablespace s \
            WHERE s.oid = c.reltablespace) AS tablespace, \
        (SELECT quote_ident(a.amname) FROM pg_am a \
            WHERE a.oid = c.relam AND a.amname <> 'heap') AS access_method, \
        pg_get_partkeydef(c.oid) AS partition_key, \
        pg_get_expr(c.relpartbound, c.oid) AS bound, \
        c.relreplident::text AS replica_identity, c.relrowsecurity, c.relforcerowsecurity, \
        c.relchecks > 0 AS has_checks, \
        obj_description(c.oid, 'pg_class') AS comment, \
        CASE WHEN c.relkind IN ('v', 'm') THEN pg_get_viewdef(c.oid, true) END AS query \
    FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
    WHERE c.oid = $1";

const PARENTS_SQL: &str = "\
    SELECT quote_ident(n.nspname) || '.' || quote_ident(c.relname) \
    FROM pg_inherits i \
    JOIN pg_class c ON c.oid = i.inhparent \
    JOIN pg_namespace n ON n.oid = c.relnamespace \
    WHERE i.inhrelid = $1 ORDER BY i.inhseqno";

// @NOTE: `NOT NULL` is a constraint in `pg_constraint` only since Postgres 18; before it the
// join finds nothing.
// @NOTE: only a generated column names others; printing with the relation gathers the names of
// all its columns on each call, which takes seconds on a very wide table.
// @NOTE: options starting with `pg_` are the server's own bookkeeping and cannot be set.
const COLUMNS_SQL: &str = "\
    SELECT a.attnum::int4 AS number, quote_ident(a.attname) AS name, \
        format_type(a.atttypid, a.atttypmod) AS type_name, \
        a.attislocal OR c.relispartition AS local, c.relispartition AS in_partition, \
        a.attnotnull, a.atthasdef, a.attgenerated::text AS generation, \
        a.attidentity::text AS identity, \
        pg_get_expr(d.adbin, CASE a.attgenerated WHEN '' THEN 0 ELSE d.adrelid END) AS expression, \
        CASE WHEN a.attcollation <> t.typcollation THEN \
            (SELECT quote_ident(n.nspname) || '.' || quote_ident(o.collname) \
                FROM pg_collation o JOIN pg_namespace n ON n.oid = o.collnamespace \
                WHERE o.oid = a.attcollation) END AS collation, \
        a.attcompression::text AS compression, \
        CASE WHEN a.attstorage <> t.typstorage THEN a.attstorage::text END AS storage, \
        a.attstattarget::int4 AS statistics, \
        ARRAY(SELECT o FROM unnest(a.attoptions) o WHERE o NOT LIKE 'pg\\_%') AS options, \
        col_description(a.attrelid, a.attnum) AS comment, \
        p.parent_default, COALESCE(p.parent_not_null, false) AS parent_not_null, \
        quote_ident(k.conname) AS not_null_name, \
        k.conname = c.relname || '_' || a.attname || '_not_null' AS not_null_usual, \
        k.connoinherit AS not_null_alone, k.convalidated AS not_null_validated, \
        k.conislocal OR c.relispartition AS not_null_local, \
        obj_description(k.oid, 'pg_constraint') AS not_null_comment \
    FROM pg_attribute a \
    JOIN pg_class c ON c.oid = a.attrelid \
    JOIN pg_type t ON t.oid = a.atttypid \
    LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
    LEFT JOIN pg_constraint k ON k.conrelid = a.attrelid AND k.contype = 'n' \
        AND k.conkey[1] = a.attnum \
    LEFT JOIN LATERAL ( \
        SELECT (array_agg(pg_get_expr(pd.adbin, \
                        CASE pa.attgenerated WHEN '' THEN 0 ELSE pd.adrelid END) \
                    ORDER BY i.inhseqno) \
                    FILTER (WHERE pd.adbin IS NOT NULL))[1] AS parent_default, \
            bool_or(pa.attnotnull) AS parent_not_null \
        FROM pg_inherits i \
        JOIN pg_attribute pa ON pa.attrelid = i.inhparent AND pa.attname = a.attname \
            AND NOT pa.attisdropped \
        LEFT JOIN pg_attrdef pd ON pd.adrelid = pa.attrelid AND pd.adnum = pa.attnum \
        WHERE i.inhrelid = a.attrelid AND NOT c.relispartition) p ON true \
    WHERE a.attrelid = $1 AND a.attnum > 0 AND NOT a.attisdropped \
    ORDER BY a.attnum";

// @NOTE: `a` is a sequence owned by a column, `i` that of an identity column.
const SEQUENCES_SQL: &str = "\
    SELECT d.refobjsubid AS number, d.deptype::text AS dependency, s.oid, \
        quote_ident(n.nspname) || '.' || quote_ident(s.relname) AS name, \
        quote_ident(a.attname) AS column, format_type(q.seqtypid, NULL) AS type_name, \
        q.seqstart, q.seqincrement, q.seqmin, q.seqmax, q.seqcache, q.seqcycle, \
        s.relpersistence = 'u' AS unlogged, obj_description(s.oid, 'pg_class') AS comment \
    FROM pg_depend d \
    JOIN pg_class s ON s.oid = d.objid AND s.relkind = 'S' \
    JOIN pg_namespace n ON n.oid = s.relnamespace \
    JOIN pg_sequence q ON q.seqrelid = s.oid \
    JOIN pg_attribute a ON a.attrelid = d.refobjid AND a.attnum = d.refobjsubid \
    WHERE d.classid = 'pg_class'::regclass AND d.refclassid = 'pg_class'::regclass \
        AND d.refobjid = $1 AND d.deptype IN ('a', 'i') \
    ORDER BY d.refobjsubid, s.relname";

// @NOTE: a child writes only its own constraints, but a partition is attached only when it
// already has those of its parent. A foreign key to a partitioned table has a clone per
// partition on the same table, which the server makes again by itself.
const CONSTRAINTS_SQL: &str = "\
    SELECT quote_ident(k.conname) AS name, pg_get_constraintdef(k.oid) AS definition, \
        k.convalidated, \
        k.contype = 'f' AND k.confrelid = k.conrelid AND NOT EXISTS ( \
            SELECT 1 FROM pg_constraint u WHERE u.conrelid = k.conrelid \
                AND u.conindid = k.conindid AND u.contype IN ('p', 'u')) AS needs_index, \
        obj_description(k.oid, 'pg_constraint') AS comment \
    FROM pg_constraint k JOIN pg_class c ON c.oid = k.conrelid \
    WHERE k.conrelid = $1 AND k.contype IN ('p', 'u', 'f', 'c', 'x') \
        AND (k.conislocal OR c.relispartition OR k.contype <> 'c') \
        AND NOT EXISTS (SELECT 1 FROM pg_constraint p \
            WHERE p.oid = k.conparentid AND p.conrelid = k.conrelid) \
    ORDER BY array_position(ARRAY['p', 'u', 'x', 'c', 'f'], k.contype::text), k.conname";

/// A table without what hangs on it.
pub(in super::super) async fn table(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<Table, CoreError> {
    let row = relation_row(connection, oid).await?;
    let parents: Vec<String> = sqlx::query_scalar(PARENTS_SQL)
        .bind(oid)
        .fetch_all(&mut *connection)
        .await
        .map_err(map_sqlx_error)?;
    let bound: Option<String> = column(&row, "bound")?;
    let (partition_of, parents) = match (bound, parents.first()) {
        (Some(bound), Some(parent)) => {
            let parent = parent.clone();
            (Some(PartitionOf { parent, bound }), Vec::new())
        }
        _ => (None, parents),
    };
    let replica_identity = match letter(&row, "replica_identity")? {
        'n' => ReplicaIdentity::Nothing,
        'f' => ReplicaIdentity::Full,
        _ => ReplicaIdentity::Default,
    };
    let (columns, sequences) = columns(connection, oid).await?;
    Ok(Table {
        name: column(&row, "name")?,
        unlogged: column(&row, "unlogged")?,
        partition_key: column(&row, "partition_key")?,
        partition_of,
        parents,
        options: column(&row, "options")?,
        tablespace: column(&row, "tablespace")?,
        access_method: column(&row, "access_method")?,
        replica_identity,
        row_security: column(&row, "relrowsecurity")?,
        forced_row_security: column(&row, "relforcerowsecurity")?,
        comment: column(&row, "comment")?,
        has_checks: column(&row, "has_checks")?,
        columns,
        sequences,
        constraints: constraints(connection, oid).await?,
        ..Table::default()
    })
}

/// A view without what hangs on it.
pub(in super::super) async fn view(
    connection: &mut PgConnection,
    oid: Oid,
    materialized: bool,
) -> Result<View, CoreError> {
    let row = relation_row(connection, oid).await?;
    let (columns, _) = columns(connection, oid).await?;
    Ok(View {
        name: column(&row, "name")?,
        materialized,
        options: column(&row, "options")?,
        tablespace: column(&row, "tablespace")?,
        access_method: column(&row, "access_method")?,
        definition: defined(column(&row, "query")?)?,
        comment: column(&row, "comment")?,
        columns,
        ..View::default()
    })
}

async fn relation_row(connection: &mut PgConnection, oid: Oid) -> Result<PgRow, CoreError> {
    sqlx::query(RELATION_SQL)
        .bind(oid)
        .fetch_optional(connection)
        .await
        .map_err(map_sqlx_error)?
        .ok_or_else(|| missing("the object was dropped while it was read".to_owned()))
}

/// The columns, and the sequences they own that are not behind an identity.
async fn columns(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<(Vec<Column>, Vec<Sequence>), CoreError> {
    let rows = sqlx::query(SEQUENCES_SQL)
        .bind(oid)
        .fetch_all(&mut *connection)
        .await
        .map_err(map_sqlx_error)?;
    let mut owned = Vec::new();
    let mut identities = Vec::new();
    for row in &rows {
        let sequence = sequence(row)?;
        if letter(row, "dependency")? == 'i' {
            identities.push((column::<i32>(row, "number")?, sequence));
        } else {
            owned.push(sequence);
        }
    }
    let rows = sqlx::query(COLUMNS_SQL)
        .bind(oid)
        .fetch_all(connection)
        .await
        .map_err(map_sqlx_error)?;
    let columns = rows
        .iter()
        .map(|row| column_facts(row, &identities))
        .collect::<Result<_, _>>()?;
    Ok((columns, owned))
}

fn sequence(row: &PgRow) -> Result<Sequence, CoreError> {
    Ok(Sequence {
        oid: column(row, "oid")?,
        name: column(row, "name")?,
        column: column(row, "column")?,
        type_name: column(row, "type_name")?,
        start: column(row, "seqstart")?,
        increment: column(row, "seqincrement")?,
        minimum: column(row, "seqmin")?,
        maximum: column(row, "seqmax")?,
        cache: column(row, "seqcache")?,
        cycle: column(row, "seqcycle")?,
        unlogged: column(row, "unlogged")?,
        comment: column(row, "comment")?,
    })
}

fn column_facts(row: &PgRow, identities: &[(i32, Sequence)]) -> Result<Column, CoreError> {
    let number: i32 = column(row, "number")?;
    let mut expression: Option<String> = column(row, "expression")?;
    if column::<bool>(row, "atthasdef")? {
        expression = Some(defined(expression)?);
    }
    let generation = letter(row, "generation")?;
    let (default, generated) = if generation != ' ' {
        (None, expression)
    } else {
        (expression, None)
    };
    // @NOTE: a partition gets the identity of its parent when it is attached.
    let identity = match letter(row, "identity")? {
        kind @ ('a' | 'd') if !column::<bool>(row, "in_partition")? => {
            let found = identities.iter().find(|(owner, _)| *owner == number);
            let sequence = defined(found.map(|(_, sequence)| sequence.clone()))?;
            Some(Identity {
                always: kind == 'a',
                sequence,
            })
        }
        _ => None,
    };
    let compression = match letter(row, "compression")? {
        'p' => Some("pglz"),
        'l' => Some("lz4"),
        _ => None,
    };
    let storage: Option<String> = column(row, "storage")?;
    let storage = storage.and_then(|code| match code.as_str() {
        "p" => Some("PLAIN"),
        "e" => Some("EXTERNAL"),
        "x" => Some("EXTENDED"),
        "m" => Some("MAIN"),
        _ => None,
    });
    let statistics: Option<i32> = column(row, "statistics")?;
    Ok(Column {
        name: column(row, "name")?,
        type_name: column(row, "type_name")?,
        local: column(row, "local")?,
        collation: column(row, "collation")?,
        compression,
        default,
        generated,
        virtual_generated: generation == 'v',
        identity,
        not_null: column(row, "attnotnull")?,
        not_null_constraint: not_null_constraint(row)?,
        parent_default: column(row, "parent_default")?,
        parent_not_null: column(row, "parent_not_null")?,
        storage,
        // @NOTE: -1 is the default before Postgres 17, `NULL` since.
        statistics: statistics.filter(|target| *target >= 0),
        options: column(row, "options")?,
        comment: column(row, "comment")?,
    })
}

fn not_null_constraint(row: &PgRow) -> Result<Option<NotNull>, CoreError> {
    let Some(name) = column::<Option<String>>(row, "not_null_name")? else {
        return Ok(None);
    };
    Ok(Some(NotNull {
        name,
        usual_name: column(row, "not_null_usual")?,
        no_inherit: column(row, "not_null_alone")?,
        validated: column(row, "not_null_validated")?,
        local: column(row, "not_null_local")?,
        comment: column(row, "not_null_comment")?,
    }))
}

async fn constraints(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<Vec<Constraint>, CoreError> {
    let rows = sqlx::query(CONSTRAINTS_SQL)
        .bind(oid)
        .fetch_all(connection)
        .await
        .map_err(map_sqlx_error)?;
    rows.iter()
        .map(|row| {
            Ok(Constraint {
                name: column(row, "name")?,
                definition: defined(column(row, "definition")?)?,
                validated: column(row, "convalidated")?,
                needs_index: column(row, "needs_index")?,
                comment: column(row, "comment")?,
            })
        })
        .collect()
}
