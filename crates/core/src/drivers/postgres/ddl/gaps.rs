//! What the object has that the text does not (docs/PROJECT.md 19.5).

use dbased_commands::DdlGap;
use sqlx::PgConnection;
use sqlx::postgres::types::Oid;

use super::super::errors::map_sqlx_error;
use crate::CoreError;

/// The highest major version on which the round trip passes. Raising it is a test run.
const NEWEST_PROVEN_MAJOR: u32 = 18;

const VERSION_SQL: &str = "SELECT current_setting('server_version_num')::int4";

const TYPED_SQL: &str = "\
    SELECT format_type(reloftype, NULL) FROM pg_class WHERE oid = $1 AND reloftype <> 0";

const INVALID_INDEXES_SQL: &str = "\
    SELECT quote_ident(n.nspname) || '.' || quote_ident(i.relname) \
    FROM pg_index x \
    JOIN pg_class i ON i.oid = x.indexrelid \
    JOIN pg_namespace n ON n.oid = i.relnamespace \
    WHERE x.indrelid = $1 AND NOT x.indisvalid ORDER BY 1";

// @NOTE: `DISABLE TRIGGER ALL` reaches the server's own triggers, which no statement names.
const CHECKS_OFF_SQL: &str = "\
    SELECT EXISTS (SELECT 1 FROM pg_trigger t JOIN pg_constraint k ON k.oid = t.tgconstraint \
        WHERE t.tgrelid = $1 AND t.tgisinternal AND t.tgenabled = 'D' AND k.contype = 'f')";

const RELATION_GRANTOR_SQL: &str = "\
    WITH wanted AS (SELECT c.oid, c.relowner, c.relacl FROM pg_class c \
        WHERE c.oid = $1 OR c.oid IN (SELECT d.objid FROM pg_depend d \
            JOIN pg_class s ON s.oid = d.objid AND s.relkind = 'S' \
            WHERE d.classid = 'pg_class'::regclass AND d.refclassid = 'pg_class'::regclass \
                AND d.refobjid = $1)) \
    SELECT EXISTS (SELECT 1 FROM wanted w, \
            aclexplode(CASE WHEN cardinality(w.relacl) > 0 THEN w.relacl END) a \
            WHERE a.grantor <> w.relowner) \
        OR EXISTS (SELECT 1 FROM wanted w JOIN pg_attribute t ON t.attrelid = w.oid, \
            aclexplode(CASE WHEN cardinality(t.attacl) > 0 THEN t.attacl END) a \
            WHERE a.grantor <> w.relowner)";

const ROUTINE_GRANTOR_SQL: &str = "\
    SELECT EXISTS (SELECT 1 FROM pg_proc p, \
        aclexplode(CASE WHEN cardinality(p.proacl) > 0 THEN p.proacl END) a \
        WHERE p.oid = $1 AND a.grantor <> p.proowner)";

const RELATION_LABEL_SQL: &str = "\
    SELECT EXISTS (SELECT 1 FROM pg_seclabel l \
        WHERE l.classoid = 'pg_class'::regclass AND (l.objoid = $1 OR l.objoid IN ( \
            SELECT d.objid FROM pg_depend d WHERE d.classid = 'pg_class'::regclass \
                AND d.refclassid = 'pg_class'::regclass AND d.refobjid = $1)))";

const ROUTINE_LABEL_SQL: &str = "\
    SELECT EXISTS (SELECT 1 FROM pg_seclabel \
        WHERE classoid = 'pg_proc'::regclass AND objoid = $1)";

// @NOTE: `CREATE TABLE ... INHERITS` puts the columns of the parents first, in their order, then
// those of the child alone. A parent changed later leaves an order this cannot write.
const COLUMN_ORDER_SQL: &str = "\
    WITH placed AS ( \
        SELECT a.attnum, row_number() OVER (ORDER BY COALESCE(p.place, 2147483647), \
                COALESCE(p.number, a.attnum)) AS rebuilt, \
            row_number() OVER (ORDER BY a.attnum) AS current \
        FROM pg_attribute a \
        LEFT JOIN LATERAL (SELECT i.inhseqno AS place, pa.attnum AS number \
            FROM pg_inherits i \
            JOIN pg_attribute pa ON pa.attrelid = i.inhparent AND pa.attname = a.attname \
                AND NOT pa.attisdropped \
            WHERE i.inhrelid = a.attrelid ORDER BY i.inhseqno LIMIT 1) p ON true \
        WHERE a.attrelid = $1 AND a.attnum > 0 AND NOT a.attisdropped) \
    SELECT EXISTS (SELECT 1 FROM placed WHERE rebuilt <> current) \
        AND NOT (SELECT relispartition FROM pg_class WHERE oid = $1)";

// @NOTE: what a table only inherits is not written; creating it again gives it valid, and a
// `NOT NULL` named after that of its first parent. A `NOT ENFORCED` one is never validated.
const INHERITED_CONSTRAINTS_SQL: &str = "\
    SELECT quote_ident(k.conname) FROM pg_constraint k JOIN pg_class c ON c.oid = k.conrelid \
    WHERE k.conrelid = $1 AND NOT c.relispartition AND NOT k.conislocal \
        AND k.contype IN ('c', 'n') \
        AND ((NOT k.convalidated AND COALESCE(to_jsonb(k) ->> 'conenforced', 'true') = 'true') \
            OR (k.contype = 'n' AND k.conname <> ( \
                SELECT p.conname FROM pg_inherits i \
                JOIN pg_attribute a ON a.attrelid = i.inhrelid AND a.attnum = k.conkey[1] \
                JOIN pg_attribute pa ON pa.attrelid = i.inhparent AND pa.attname = a.attname \
                    AND NOT pa.attisdropped \
                JOIN pg_constraint p ON p.conrelid = i.inhparent AND p.contype = 'n' \
                    AND p.conkey[1] = pa.attnum AND NOT p.connoinherit \
                WHERE i.inhrelid = k.conrelid ORDER BY i.inhseqno LIMIT 1))) \
    ORDER BY 1";

// @NOTE: see the builder: the only statement that would give it is refused.
const INHERITED_EXPRESSIONS_SQL: &str = "\
    SELECT quote_ident(a.attname) FROM pg_attribute a \
    JOIN pg_class c ON c.oid = a.attrelid \
    JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
    WHERE a.attrelid = $1 AND a.attgenerated = 'v' AND NOT a.attislocal \
        AND c.relchecks > 0 AND NOT c.relispartition \
        AND pg_get_expr(d.adbin, d.adrelid) <> ( \
            SELECT pg_get_expr(pd.adbin, pd.adrelid) FROM pg_inherits i \
            JOIN pg_attribute pa ON pa.attrelid = i.inhparent AND pa.attname = a.attname \
                AND NOT pa.attisdropped \
            JOIN pg_attrdef pd ON pd.adrelid = pa.attrelid AND pd.adnum = pa.attnum \
            WHERE i.inhrelid = a.attrelid ORDER BY i.inhseqno LIMIT 1) \
    ORDER BY a.attnum";

const DETACH_SQL: &str = "\
    SELECT quote_ident(n.nspname) || '.' || quote_ident(c.relname) \
    FROM pg_inherits i \
    JOIN pg_class c ON c.oid = i.inhparent \
    JOIN pg_namespace n ON n.oid = c.relnamespace \
    WHERE i.inhrelid = $1 AND i.inhdetachpending";

const RELATION_EXTENSION_SQL: &str = "\
    SELECT quote_ident(e.extname) FROM pg_depend d \
    JOIN pg_extension e ON e.oid = d.refobjid \
    WHERE d.classid = 'pg_class'::regclass AND d.objid = $1 \
        AND d.refclassid = 'pg_extension'::regclass AND d.deptype IN ('e', 'x') ORDER BY 1";

const ROUTINE_EXTENSION_SQL: &str = "\
    SELECT quote_ident(e.extname) FROM pg_depend d \
    JOIN pg_extension e ON e.oid = d.refobjid \
    WHERE d.classid = 'pg_proc'::regclass AND d.objid = $1 \
        AND d.refclassid = 'pg_extension'::regclass AND d.deptype IN ('e', 'x') ORDER BY 1";

// @NOTE: everything the server records as part of the table, minus what the builder writes,
// so that something unknown is not silently left out.
const OTHER_SQL: &str = "\
    SELECT DISTINCT pg_describe_object(d.classid, d.objid, 0) \
    FROM pg_depend d \
    LEFT JOIN pg_class c ON d.classid = 'pg_class'::regclass AND c.oid = d.objid \
    WHERE d.refclassid = 'pg_class'::regclass AND d.refobjid = $1 AND d.deptype <> 'n' \
        AND NOT (d.classid = 'pg_class'::regclass \
            AND (c.oid = $1 OR c.relkind IN ('i', 'I', 'S', 't', 'r', 'p', 'f'))) \
        AND d.classid NOT IN ('pg_type'::regclass, 'pg_attrdef'::regclass, \
            'pg_constraint'::regclass, 'pg_trigger'::regclass, 'pg_rewrite'::regclass, \
            'pg_policy'::regclass, 'pg_statistic_ext'::regclass) \
    ORDER BY 1";

const TRIGGER_EXTENSION_SQL: &str = "\
    SELECT quote_ident(e.extname) FROM pg_depend d \
    JOIN pg_extension e ON e.oid = d.refobjid \
    WHERE d.classid = 'pg_trigger'::regclass AND d.objid = $1 \
        AND d.refclassid = 'pg_extension'::regclass AND d.deptype IN ('e', 'x') ORDER BY 1";

pub(super) async fn trigger(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<Vec<DdlGap>, CoreError> {
    let mut gaps = server(connection).await?;
    let extensions = names(connection, TRIGGER_EXTENSION_SQL, oid).await?;
    gaps.extend(
        extensions
            .into_iter()
            .map(|name| DdlGap::Extension { name }),
    );
    Ok(gaps)
}

pub(super) async fn sequence(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<Vec<DdlGap>, CoreError> {
    let mut gaps = server(connection).await?;
    if exists(connection, RELATION_GRANTOR_SQL, oid).await? {
        gaps.push(DdlGap::OtherGrantor);
    }
    if exists(connection, RELATION_LABEL_SQL, oid).await? {
        gaps.push(DdlGap::SecurityLabel);
    }
    let extensions = names(connection, RELATION_EXTENSION_SQL, oid).await?;
    gaps.extend(
        extensions
            .into_iter()
            .map(|name| DdlGap::Extension { name }),
    );
    Ok(gaps)
}

pub(super) fn newer_server(version_number: i32) -> Option<DdlGap> {
    let major = u32::try_from(version_number / 10_000).unwrap_or(0);
    (major > NEWEST_PROVEN_MAJOR).then_some(DdlGap::NewerServer { major })
}

pub(super) async fn relation(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<Vec<DdlGap>, CoreError> {
    let mut gaps = server(connection).await?;
    let typed = names(connection, TYPED_SQL, oid).await?;
    gaps.extend(
        typed
            .into_iter()
            .map(|type_name| DdlGap::TypedTable { type_name }),
    );
    let invalid = names(connection, INVALID_INDEXES_SQL, oid).await?;
    gaps.extend(
        invalid
            .into_iter()
            .map(|name| DdlGap::InvalidIndex { name }),
    );
    if exists(connection, COLUMN_ORDER_SQL, oid).await? {
        gaps.push(DdlGap::ColumnOrder);
    }
    let inherited = names(connection, INHERITED_CONSTRAINTS_SQL, oid).await?;
    gaps.extend(
        inherited
            .into_iter()
            .map(|name| DdlGap::InheritedConstraint { name }),
    );
    let expressions = names(connection, INHERITED_EXPRESSIONS_SQL, oid).await?;
    gaps.extend(
        expressions
            .into_iter()
            .map(|column| DdlGap::InheritedExpression { column }),
    );
    if exists(connection, CHECKS_OFF_SQL, oid).await? {
        gaps.push(DdlGap::ForeignKeyChecksOff);
    }
    if exists(connection, RELATION_GRANTOR_SQL, oid).await? {
        gaps.push(DdlGap::OtherGrantor);
    }
    if exists(connection, RELATION_LABEL_SQL, oid).await? {
        gaps.push(DdlGap::SecurityLabel);
    }
    let detaching = names(connection, DETACH_SQL, oid).await?;
    gaps.extend(
        detaching
            .into_iter()
            .map(|parent| DdlGap::DetachPending { parent }),
    );
    let extensions = names(connection, RELATION_EXTENSION_SQL, oid).await?;
    gaps.extend(
        extensions
            .into_iter()
            .map(|name| DdlGap::Extension { name }),
    );
    let others = names(connection, OTHER_SQL, oid).await?;
    gaps.extend(
        others
            .into_iter()
            .map(|description| DdlGap::Other { description }),
    );
    Ok(gaps)
}

pub(super) async fn routine(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<Vec<DdlGap>, CoreError> {
    let mut gaps = server(connection).await?;
    if exists(connection, ROUTINE_GRANTOR_SQL, oid).await? {
        gaps.push(DdlGap::OtherGrantor);
    }
    if exists(connection, ROUTINE_LABEL_SQL, oid).await? {
        gaps.push(DdlGap::SecurityLabel);
    }
    let extensions = names(connection, ROUTINE_EXTENSION_SQL, oid).await?;
    gaps.extend(
        extensions
            .into_iter()
            .map(|name| DdlGap::Extension { name }),
    );
    Ok(gaps)
}

pub(super) async fn server(connection: &mut PgConnection) -> Result<Vec<DdlGap>, CoreError> {
    let version: i32 = sqlx::query_scalar(VERSION_SQL)
        .fetch_one(connection)
        .await
        .map_err(map_sqlx_error)?;
    Ok(newer_server(version).into_iter().collect())
}

async fn names(
    connection: &mut PgConnection,
    sql: &'static str,
    oid: Oid,
) -> Result<Vec<String>, CoreError> {
    sqlx::query_scalar(sql)
        .bind(oid)
        .fetch_all(connection)
        .await
        .map_err(map_sqlx_error)
}

async fn exists(
    connection: &mut PgConnection,
    sql: &'static str,
    oid: Oid,
) -> Result<bool, CoreError> {
    sqlx::query_scalar(sql)
        .bind(oid)
        .fetch_one(connection)
        .await
        .map_err(map_sqlx_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_major_version_is_a_gap() {
        assert_eq!(newer_server(150_004), None);
        assert_eq!(newer_server(180_001), None);
        assert_eq!(
            newer_server(190_000),
            Some(DdlGap::NewerServer { major: 19 })
        );
    }
}
