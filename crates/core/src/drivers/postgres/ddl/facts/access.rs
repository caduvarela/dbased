//! Owner and privileges: what differs from the privileges a new object has.

use sqlx::PgConnection;
use sqlx::postgres::types::Oid;

use super::super::super::details::column;
use super::super::super::errors::map_sqlx_error;
use super::{Access, Privilege, Sequence};
use crate::CoreError;

/// A query over `source(column_name, place, acl, usual)`.
// @NOTE: `aclexplode` refuses an empty list, which is what revoking everything leaves.
macro_rules! differences {
    ($source:literal) => {
        concat!(
            "WITH source AS (",
            $source,
            "), \
             held AS (SELECT s.place, s.column_name, a.grantee, a.privilege_type, \
                    bool_or(a.is_grantable) AS grantable \
                FROM source s, aclexplode(CASE WHEN cardinality(s.acl) > 0 THEN s.acl END) a \
                GROUP BY 1, 2, 3, 4), \
             usual AS (SELECT s.place, s.column_name, a.grantee, a.privilege_type, \
                    bool_or(a.is_grantable) AS grantable \
                FROM source s, \
                    aclexplode(CASE WHEN cardinality(s.usual) > 0 THEN s.usual END) a \
                GROUP BY 1, 2, 3, 4), \
             difference AS ( \
                SELECT false AS granted, u.place, u.column_name, u.grantee, u.privilege_type, \
                    false AS grantable FROM usual u WHERE NOT EXISTS (SELECT 1 FROM held h \
                    WHERE (h.place, h.grantee, h.privilege_type) \
                        = (u.place, u.grantee, u.privilege_type)) \
                UNION ALL \
                SELECT true, h.* FROM held h WHERE NOT EXISTS (SELECT 1 FROM usual u \
                    WHERE (u.place, u.grantee, u.privilege_type, u.grantable) \
                        = (h.place, h.grantee, h.privilege_type, h.grantable))) \
             SELECT granted, column_name, \
                CASE WHEN grantee = 0 THEN 'PUBLIC' \
                    ELSE quote_ident(pg_get_userbyid(grantee)) END AS grantee_name, \
                privilege_type, grantable \
             FROM difference ORDER BY place, granted, grantee_name, grantable, privilege_type"
        )
    };
}

const RELATION_SQL: &str = differences!(
    "SELECT NULL::text AS column_name, 0 AS place, \
        COALESCE(c.relacl, acldefault(k.kind, c.relowner)) AS acl, \
        acldefault(k.kind, c.relowner) AS usual \
    FROM pg_class c, \
        LATERAL (SELECT (CASE c.relkind WHEN 'S' THEN 's' ELSE 'r' END)::\"char\" AS kind) k \
    WHERE c.oid = $1 \
    UNION ALL \
    SELECT quote_ident(attname), attnum::int4, attacl, '{}'::aclitem[] FROM pg_attribute \
    WHERE attrelid = $1 AND attacl IS NOT NULL AND attnum > 0 AND NOT attisdropped"
);

const ROUTINE_SQL: &str = differences!(
    "SELECT NULL::text AS column_name, 0 AS place, \
        COALESCE(proacl, acldefault('f', proowner)) AS acl, \
        acldefault('f', proowner) AS usual \
    FROM pg_proc WHERE oid = $1"
);

async fn privileges(
    connection: &mut PgConnection,
    sql: &'static str,
    oid: Oid,
) -> Result<Vec<Privilege>, CoreError> {
    let rows = sqlx::query(sql)
        .bind(oid)
        .fetch_all(connection)
        .await
        .map_err(map_sqlx_error)?;
    rows.iter()
        .map(|row| {
            Ok(Privilege {
                granted: column(row, "granted")?,
                column: column(row, "column_name")?,
                grantee: column(row, "grantee_name")?,
                privilege: column(row, "privilege_type")?,
                grantable: column(row, "grantable")?,
            })
        })
        .collect()
}

/// The table or view, then the sequences it owns.
pub(in super::super) async fn relation(
    connection: &mut PgConnection,
    oid: Oid,
    kind: &'static str,
    name: &str,
    sequences: &[&Sequence],
) -> Result<Vec<Access>, CoreError> {
    let owner: String = sqlx::query_scalar(
        "SELECT quote_ident(pg_get_userbyid(relowner)) FROM pg_class WHERE oid = $1",
    )
    .bind(oid)
    .fetch_one(&mut *connection)
    .await
    .map_err(map_sqlx_error)?;
    let mut objects = vec![Access {
        kind,
        name: name.to_owned(),
        owner: Some(owner),
        privileges: privileges(connection, RELATION_SQL, oid).await?,
    }];
    for sequence in sequences {
        objects.push(Access {
            kind: "SEQUENCE",
            name: sequence.name.clone(),
            owner: None,
            privileges: privileges(connection, RELATION_SQL, sequence.oid).await?,
        });
    }
    Ok(objects)
}

pub(in super::super) async fn routine(
    connection: &mut PgConnection,
    oid: Oid,
    kind: &'static str,
    signature: &str,
) -> Result<Access, CoreError> {
    let owner: String = sqlx::query_scalar(
        "SELECT quote_ident(pg_get_userbyid(proowner)) FROM pg_proc WHERE oid = $1",
    )
    .bind(oid)
    .fetch_one(&mut *connection)
    .await
    .map_err(map_sqlx_error)?;
    Ok(Access {
        kind,
        name: signature.to_owned(),
        owner: Some(owner),
        privileges: privileges(connection, ROUTINE_SQL, oid).await?,
    })
}
