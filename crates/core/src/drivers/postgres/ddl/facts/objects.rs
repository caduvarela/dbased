//! What hangs on a table or view.

use sqlx::PgConnection;
use sqlx::postgres::PgRow;
use sqlx::postgres::types::Oid;

use super::super::super::details::{column, letter};
use super::super::super::errors::map_sqlx_error;
use super::super::defined;
use super::{Index, Policy, Rule, Statistics, Trigger};
use crate::CoreError;

const INDEXES_SQL: &str = "\
    SELECT quote_ident(n.nspname) || '.' || quote_ident(i.relname) AS name, \
        quote_ident(i.relname) AS short_name, pg_get_indexdef(i.oid) AS definition, \
        EXISTS (SELECT 1 FROM pg_constraint k WHERE k.conindid = i.oid \
            AND k.conrelid = x.indrelid AND k.contype IN ('p', 'u', 'x')) AS behind_constraint, \
        COALESCE(i.reloptions, '{}') AS options, \
        (SELECT quote_ident(s.spcname) FROM pg_tablespace s \
            WHERE s.oid = i.reltablespace) AS tablespace, \
        ARRAY(SELECT a.attnum::int4 FROM pg_attribute a WHERE a.attrelid = i.oid \
            AND COALESCE(a.attstattarget, -1) >= 0 ORDER BY a.attnum) AS statistic_columns, \
        ARRAY(SELECT a.attstattarget::int4 FROM pg_attribute a WHERE a.attrelid = i.oid \
            AND COALESCE(a.attstattarget, -1) >= 0 ORDER BY a.attnum) AS statistic_targets, \
        x.indisclustered, x.indisreplident, obj_description(i.oid, 'pg_class') AS comment \
    FROM pg_index x \
    JOIN pg_class i ON i.oid = x.indexrelid \
    JOIN pg_namespace n ON n.oid = i.relnamespace \
    WHERE x.indrelid = $1 \
    ORDER BY i.relname";

const STATISTICS_SQL: &str = "\
    SELECT quote_ident(n.nspname) || '.' || quote_ident(s.stxname) AS name, \
        pg_get_statisticsobjdef(s.oid) AS definition, s.stxstattarget::int4 AS target, \
        quote_ident(pg_get_userbyid(s.stxowner)) AS owner, \
        obj_description(s.oid, 'pg_statistic_ext') AS comment \
    FROM pg_statistic_ext s JOIN pg_namespace n ON n.oid = s.stxnamespace \
    WHERE s.stxrelid = $1 ORDER BY 1";

const RULES_SQL: &str = "\
    SELECT quote_ident(rulename) AS name, pg_get_ruledef(oid, true) AS definition, \
        ev_enabled::text AS enabled, obj_description(oid, 'pg_rewrite') AS comment \
    FROM pg_rewrite WHERE ev_class = $1 AND rulename <> '_RETURN' ORDER BY rulename";

// @NOTE: before Postgres 15 the clone of a partitioned table's trigger is marked internal.
const TRIGGERS_SQL: &str = "\
    SELECT quote_ident(t.tgname) AS name, \
        CASE WHEN t.tgparentid = 0 THEN pg_get_triggerdef(t.oid) END AS definition, \
        t.tgparentid = 0 AS own, t.tgenabled::text AS enabled, \
        p.tgenabled::text AS parent_enabled, obj_description(t.oid, 'pg_trigger') AS comment \
    FROM pg_trigger t LEFT JOIN pg_trigger p ON p.oid = t.tgparentid \
    WHERE t.tgrelid = $1 AND (NOT t.tgisinternal \
        OR (t.tgparentid <> 0 AND t.tgconstraint = 0)) ORDER BY t.tgname";

const POLICIES_SQL: &str = "\
    SELECT quote_ident(p.polname) AS name, p.polpermissive, p.polcmd::text AS command, \
        ARRAY(SELECT CASE WHEN r = 0 THEN 'PUBLIC' ELSE quote_ident(pg_get_userbyid(r)) END \
            FROM unnest(p.polroles) r ORDER BY 1) AS roles, \
        pg_get_expr(p.polqual, p.polrelid) AS using, \
        pg_get_expr(p.polwithcheck, p.polrelid) AS check, \
        obj_description(p.oid, 'pg_policy') AS comment \
    FROM pg_policy p WHERE p.polrelid = $1 ORDER BY p.polname";

async fn rows(
    connection: &mut PgConnection,
    sql: &'static str,
    oid: Oid,
) -> Result<Vec<PgRow>, CoreError> {
    sqlx::query(sql)
        .bind(oid)
        .fetch_all(connection)
        .await
        .map_err(map_sqlx_error)
}

pub(in super::super) async fn indexes(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<Vec<Index>, CoreError> {
    let rows = rows(connection, INDEXES_SQL, oid).await?;
    rows.iter().map(index).collect()
}

fn index(row: &PgRow) -> Result<Index, CoreError> {
    let behind_constraint: bool = column(row, "behind_constraint")?;
    let definition = defined(column(row, "definition")?)?;
    let columns: Vec<i32> = column(row, "statistic_columns")?;
    let targets: Vec<i32> = column(row, "statistic_targets")?;
    // @NOTE: the definition of an index of its own already holds its options.
    let options = if behind_constraint {
        column(row, "options")?
    } else {
        Vec::new()
    };
    Ok(Index {
        name: column(row, "name")?,
        short_name: column(row, "short_name")?,
        definition: (!behind_constraint).then_some(definition),
        options,
        tablespace: column(row, "tablespace")?,
        statistics: columns.into_iter().zip(targets).collect(),
        clustered: column(row, "indisclustered")?,
        replica_identity: column(row, "indisreplident")?,
        comment: column(row, "comment")?,
    })
}

pub(in super::super) async fn statistics(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<Vec<Statistics>, CoreError> {
    let rows = rows(connection, STATISTICS_SQL, oid).await?;
    rows.iter()
        .map(|row| {
            let target: Option<i32> = column(row, "target")?;
            Ok(Statistics {
                name: column(row, "name")?,
                definition: defined(column(row, "definition")?)?,
                target: target.filter(|target| *target >= 0),
                owner: column(row, "owner")?,
                comment: column(row, "comment")?,
            })
        })
        .collect()
}

pub(in super::super) async fn rules(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<Vec<Rule>, CoreError> {
    let rows = rows(connection, RULES_SQL, oid).await?;
    rows.iter()
        .map(|row| {
            Ok(Rule {
                name: column(row, "name")?,
                definition: defined(column(row, "definition")?)?,
                enabled: letter(row, "enabled")?,
                comment: column(row, "comment")?,
            })
        })
        .collect()
}

pub(in super::super) async fn triggers(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<Vec<Trigger>, CoreError> {
    let rows = rows(connection, TRIGGERS_SQL, oid).await?;
    rows.iter().map(trigger).collect()
}

fn trigger(row: &PgRow) -> Result<Trigger, CoreError> {
    let mut definition: Option<String> = column(row, "definition")?;
    if column::<bool>(row, "own")? {
        definition = Some(defined(definition)?);
    }
    let parent: Option<String> = column(row, "parent_enabled")?;
    Ok(Trigger {
        name: column(row, "name")?,
        definition,
        enabled: letter(row, "enabled")?,
        parent_enabled: parent.and_then(|state| state.chars().next()),
        comment: column(row, "comment")?,
    })
}

pub(in super::super) async fn policies(
    connection: &mut PgConnection,
    oid: Oid,
) -> Result<Vec<Policy>, CoreError> {
    let rows = rows(connection, POLICIES_SQL, oid).await?;
    rows.iter()
        .map(|row| {
            Ok(Policy {
                name: column(row, "name")?,
                permissive: column(row, "polpermissive")?,
                command: letter(row, "command")?,
                roles: column(row, "roles")?,
                using: column(row, "using")?,
                check: column(row, "check")?,
                comment: column(row, "comment")?,
            })
        })
        .collect()
}
