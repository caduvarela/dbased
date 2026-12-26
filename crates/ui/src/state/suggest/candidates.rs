//! The names that match at the cursor, ranked, and what each one inserts (15.4).

use std::{borrow::Cow, collections::HashMap};

use dbased_commands::{ObjectKind, TableName};
use dbased_sql::{Dialect, Name, Place, Relation, Source, quote_if_needed};

use super::{
    RowKind, SuggestionRow,
    relations::{Binder, Column, Problem, folded, means, reference},
};
use crate::state::{
    matcher::{Tier, match_lowercased, match_ranges, normalize_query},
    name_index::{NameIndex, is_routine},
};

/// Candidates kept before the worst are thrown away, so that a letter matching every name
/// does not hold them all.
const KEPT_LIMIT: usize = 1_024;

const POSTGRES_SYSTEM: &[&str] = &["information_schema", "pg_catalog"];
const MYSQL_SYSTEM: &[&str] = &["information_schema", "mysql", "performance_schema", "sys"];

fn system_schemas(dialect: Dialect) -> &'static [&'static str] {
    match dialect {
        Dialect::Postgres => POSTGRES_SYSTEM,
        Dialect::MySql => MYSQL_SYSTEM,
        Dialect::Sqlite => &[],
    }
}

/// The groups of 15.4, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    InnerColumn,
    OuterColumn,
    Alias,
    Cte,
    OnPath,
    OtherSchema,
    Schema,
    SystemSchema,
}

/// What a candidate becomes once it is among the rows shown.
#[derive(Debug)]
enum Item<'a> {
    Cte,
    Table {
        schema: &'a str,
        kind: ObjectKind,
    },
    SystemTable {
        schema: &'a str,
        view: bool,
    },
    Schema,
    Column {
        relation: Option<&'a Relation>,
        type_name: &'a str,
    },
    Alias,
}

struct Candidate<'a> {
    tier: Tier,
    group: Group,
    /// Relation and column position, or tables already in the statement last.
    order: (u32, u32),
    name: Cow<'a, str>,
    item: Item<'a>,
}

impl Candidate<'_> {
    fn key(&self) -> (Tier, Group, (u32, u32), usize, &str) {
        (
            self.tier,
            self.group,
            self.order,
            self.name.len(),
            &self.name,
        )
    }
}

struct Collected<'a> {
    query: String,
    found: Vec<Candidate<'a>>,
    /// How many relations in scope have a column of each name.
    column_counts: HashMap<String, usize>,
    row_limit: usize,
}

impl<'a> Collected<'a> {
    fn add(&mut self, name: Cow<'a, str>, group: Group, order: (u32, u32), item: Item<'a>) {
        let lowered = name.to_lowercase();
        self.add_lowercased(&lowered, name, group, order, item);
    }

    fn add_lowercased(
        &mut self,
        lowered: &str,
        name: Cow<'a, str>,
        group: Group,
        order: (u32, u32),
        item: Item<'a>,
    ) {
        let Some(matched) = match_lowercased(&self.query, lowered) else {
            return;
        };
        self.found.push(Candidate {
            tier: matched.tier,
            group,
            order,
            name,
            item,
        });
        if self.found.len() >= KEPT_LIMIT.max(self.row_limit * 2) {
            self.prune();
        }
    }

    /// Keeps the best rows. Scattered matches show only when there is nothing better.
    fn prune(&mut self) {
        let found = &mut self.found;
        if found
            .iter()
            .any(|candidate| candidate.tier != Tier::Scattered)
        {
            found.retain(|candidate| candidate.tier != Tier::Scattered);
        }
        let limit = self.row_limit;
        if found.len() > limit {
            found.select_nth_unstable_by(limit, |left, right| left.key().cmp(&right.key()));
            found.truncate(limit);
        }
    }

    fn best(&mut self) -> Vec<Candidate<'a>> {
        self.prune();
        let mut found = std::mem::take(&mut self.found);
        found.sort_unstable_by(|left, right| left.key().cmp(&right.key()));
        found
    }
}

pub(super) struct Offered {
    pub rows: Vec<SuggestionRow>,
    pub highlighted: Option<usize>,
}

pub(super) fn offer<'a>(binder: &mut Binder<'a>) -> Offered {
    let context = binder.context;
    let mut collected = Collected {
        query: normalize_query(&context.typed),
        found: Vec::new(),
        column_counts: HashMap::new(),
        row_limit: binder.sources.row_limit,
    };
    if context.qualifier.is_empty() {
        unqualified(binder, &mut collected);
    } else {
        qualified(binder, &mut collected);
    }
    let best = collected.best();
    let highlighted = best
        .first()
        .filter(|first| !context.typed.is_empty() && first.tier <= Tier::WordRuns)
        .map(|_| 0);
    let rows = best
        .into_iter()
        .map(|candidate| row(candidate, binder, &collected))
        .collect();
    Offered { rows, highlighted }
}

fn unqualified<'a>(binder: &mut Binder<'a>, collected: &mut Collected<'a>) {
    match binder.context.place {
        Place::Table => tables(binder, collected),
        Place::Column => scope_columns(binder, collected),
        Place::TargetColumn => target_columns(binder, collected),
        // @NOTE: only an explicit request reaches here; the finder can be wrong.
        Place::NewName | Place::Unknown => {
            scope_columns(binder, collected);
            tables(binder, collected);
        }
        Place::Never(_) => {}
    }
}

fn tables<'a>(binder: &mut Binder<'a>, collected: &mut Collected<'a>) {
    let context = binder.context;
    let sources = binder.sources;
    for (position, cte) in context.ctes.iter().enumerate() {
        let name = folded(&cte.name, sources.dialect);
        collected.add(
            Cow::Owned(name),
            Group::Cte,
            (0, position as u32),
            Item::Cte,
        );
    }
    let named: Vec<String> = context
        .scopes
        .iter()
        .flat_map(|scope| &scope.relations)
        .filter_map(|relation| match &relation.source {
            Source::Table { name, .. } => Some(name.text.to_lowercase()),
            Source::Query(_) => None,
        })
        .collect();
    if let Some(index) = sources.index {
        indexed_relations(index, sources.search_path, &named, None, collected);
        for schema in index.schemas() {
            let item = Item::Schema;
            let name = Cow::Borrowed(schema.name.as_str());
            collected.add_lowercased(&schema.lowered, name, Group::Schema, (0, 0), item);
        }
    }
    if sources.connected {
        for schema in system_schemas(sources.dialect) {
            let name = Cow::Borrowed(*schema);
            collected.add(name, Group::SystemSchema, (0, 0), Item::Schema);
        }
    }
}

/// The tables and views of the index, or of one schema of it.
fn indexed_relations<'a>(
    index: &'a NameIndex,
    search_path: &[String],
    named: &[String],
    only_schema: Option<usize>,
    collected: &mut Collected<'a>,
) {
    let schemas = index.schemas();
    let on_path: Vec<bool> = schemas
        .iter()
        .map(|schema| search_path.contains(&schema.name))
        .collect();
    for found in index.names() {
        let elsewhere = only_schema.is_some_and(|only| only != found.schema);
        if elsewhere || is_routine(found.kind) {
            continue;
        }
        let group = if on_path.get(found.schema).copied().unwrap_or_default() {
            Group::OnPath
        } else {
            Group::OtherSchema
        };
        let used = named.iter().any(|name| name == found.lowered);
        let item = Item::Table {
            schema: &schemas[found.schema].name,
            kind: found.kind,
        };
        let name = Cow::Borrowed(found.name);
        collected.add_lowercased(found.lowered, name, group, (u32::from(used), 0), item);
    }
}

fn scope_columns<'a>(binder: &mut Binder<'a>, collected: &mut Collected<'a>) {
    let context = binder.context;
    let relations = context
        .scopes
        .iter()
        .enumerate()
        .flat_map(|(depth, scope)| {
            scope
                .relations
                .iter()
                .map(move |relation| (depth, relation))
        });
    for (position, (depth, relation)) in relations.enumerate() {
        let group = if depth == 0 {
            Group::InnerColumn
        } else {
            Group::OuterColumn
        };
        let columns = binder.columns_of(relation);
        add_columns(collected, columns, group, position, Some(relation));
        if let Some(name) = reference(relation) {
            let written = folded(name, binder.sources.dialect);
            let order = (position as u32, 0);
            collected.add(Cow::Owned(written), Group::Alias, order, Item::Alias);
        }
    }
}

fn add_columns<'a>(
    collected: &mut Collected<'a>,
    columns: Vec<Column<'a>>,
    group: Group,
    relation_position: usize,
    relation: Option<&'a Relation>,
) {
    for (position, column) in columns.into_iter().enumerate() {
        *collected
            .column_counts
            .entry(column.name.to_string())
            .or_default() += 1;
        let item = Item::Column {
            relation,
            type_name: column.type_name,
        };
        let order = (relation_position as u32, position as u32);
        collected.add(column.name, group, order, item);
    }
}

/// The columns of the written table not listed yet, or those both sides of `USING` have.
fn target_columns<'a>(binder: &mut Binder<'a>, collected: &mut Collected<'a>) {
    let context = binder.context;
    let Some(scope) = context.scopes.first() else {
        return;
    };
    let dialect = binder.sources.dialect;
    let mut sides = scope.relations.iter();
    let Some(first) = sides.next() else {
        return;
    };
    let mut columns = binder.columns_of(first);
    for side in sides {
        let other = binder.columns_of(side);
        columns.retain(|column| other.iter().any(|known| known.name == column.name));
    }
    columns.retain(|column| {
        !context
            .listed
            .iter()
            .any(|listed| means(listed, &column.name, dialect))
    });
    add_columns(collected, columns, Group::InnerColumn, 0, None);
}

/// The relation or `WITH` name a one or two part qualifier means, searched in scope.
fn qualifying_relation<'a>(binder: &Binder<'a>) -> Option<&'a Relation> {
    let context = binder.context;
    let dialect = binder.sources.dialect;
    let relations = || context.scopes.iter().flat_map(|scope| &scope.relations);
    let same = |left: &Name, right: &Name| means(left, &folded(right, dialect), dialect);
    match context.qualifier.as_slice() {
        [name] => {
            relations().find(|relation| reference(relation).is_some_and(|known| same(name, known)))
        }
        [schema, name] => relations().find(|relation| match &relation.source {
            Source::Table {
                schema: written,
                name: table,
            } => same(name, table) && written.as_ref().is_none_or(|written| same(schema, written)),
            Source::Query(_) => false,
        }),
        _ => None,
    }
}

fn qualified<'a>(binder: &mut Binder<'a>, collected: &mut Collected<'a>) {
    let context = binder.context;
    if context.place == Place::Table {
        schema_tables(binder, collected);
        return;
    }
    if let Some(relation) = qualifying_relation(binder) {
        let columns = binder.columns_of(relation);
        add_columns(collected, columns, Group::InnerColumn, 0, None);
        return;
    }
    let dialect = binder.sources.dialect;
    let cte = match context.qualifier.as_slice() {
        [name] => context
            .ctes
            .iter()
            .find(|cte| means(name, &folded(&cte.name, dialect), dialect)),
        _ => None,
    };
    if let Some(cte) = cte {
        let columns = binder.output_columns(&cte.outputs, 0);
        add_columns(collected, columns, Group::InnerColumn, 0, None);
        return;
    }
    if schema_tables(binder, collected) {
        return;
    }
    // @NOTE: a table the statement does not name yet, as in `select users.` before `from`.
    let (schema, name) = match context.qualifier.as_slice() {
        [name] => (None, name),
        [schema, name] => (Some(schema), name),
        _ => return,
    };
    let lowered = name.text.to_lowercase();
    let known = binder
        .sources
        .index
        .is_some_and(|index| index.relations_named(&lowered).next().is_some());
    if known || schema.is_some() {
        let tables: Vec<TableName> = binder.tables_meant(schema, name);
        let columns = binder.table_columns(&tables, &name.text);
        add_columns(collected, columns, Group::InnerColumn, 0, None);
        return;
    }
    if binder.sources.connected {
        binder.report(Problem::Unknown(name.text.clone()));
    }
}

/// The tables of the schema before the dot; false when it names none.
fn schema_tables<'a>(binder: &mut Binder<'a>, collected: &mut Collected<'a>) -> bool {
    let context = binder.context;
    let sources = binder.sources;
    let [schema] = context.qualifier.as_slice() else {
        return false;
    };
    let indexed = sources.index.and_then(|index| {
        let at = index
            .schemas()
            .iter()
            .position(|known| means(schema, &known.name, sources.dialect))?;
        Some((index, at))
    });
    if let Some((index, at)) = indexed {
        indexed_relations(index, sources.search_path, &[], Some(at), collected);
        return true;
    }
    let system = system_schemas(sources.dialect)
        .iter()
        .find(|known| schema.text.eq_ignore_ascii_case(known));
    let Some(system) = system else {
        // @NOTE: without the index a schema cannot be told from a typo.
        if sources.connected && context.place == Place::Table && sources.index.is_some() {
            binder.report(Problem::Unknown(schema.text.clone()));
        }
        return false;
    };
    binder.want_system_schema(system);
    for (table, view) in sources.columns.system_tables(system).unwrap_or_default() {
        let item = Item::SystemTable {
            schema: system,
            view: *view,
        };
        collected.add(Cow::Borrowed(table), Group::OnPath, (0, 0), item);
    }
    if sources.columns.system_loading(system) {
        binder.report(Problem::Loading((*system).to_string()));
    }
    true
}

/// `name` as the statement can hold it. A quote the user opened is kept.
fn written(name: &str, quoted: bool, dialect: Dialect) -> String {
    let text = quote_if_needed(name, dialect);
    if !quoted || text != name {
        return text;
    }
    let quote = if dialect == Dialect::MySql { '`' } else { '"' };
    format!("{quote}{name}{quote}")
}

/// Whether the search path finds this very table when only its name is written.
fn found_bare(binder: &Binder<'_>, schema: &str, name: &str) -> bool {
    let sources = binder.sources;
    let Some(index) = sources.index else {
        return false;
    };
    let lowered = name.to_lowercase();
    let holders: Vec<&str> = index
        .relations_named(&lowered)
        .filter(|found| found.name == name)
        .map(|found| index.schemas()[found.schema].name.as_str())
        .collect();
    sources
        .search_path
        .iter()
        .find(|on_path| holders.contains(&on_path.as_str()))
        .is_some_and(|first| first == schema)
}

fn row(candidate: Candidate<'_>, binder: &Binder<'_>, collected: &Collected<'_>) -> SuggestionRow {
    let context = binder.context;
    let dialect = binder.sources.dialect;
    let name = candidate.name.as_ref();
    let quoted = context.quoted;
    let bare = written(name, quoted, dialect);
    let (kind, detail, insert) = match candidate.item {
        Item::Cte => (RowKind::Cte, String::new(), bare),
        Item::Table { schema, kind } => {
            let kind = if kind == ObjectKind::View {
                RowKind::View
            } else {
                RowKind::Table
            };
            let typed_schema = !context.qualifier.is_empty();
            let insert = if typed_schema || found_bare(binder, schema, name) {
                bare
            } else {
                format!("{}.{bare}", quote_if_needed(schema, dialect))
            };
            (kind, schema.to_string(), insert)
        }
        Item::SystemTable { schema, view } => {
            let kind = if view { RowKind::View } else { RowKind::Table };
            (kind, schema.to_string(), bare)
        }
        Item::Schema => (RowKind::Schema, String::new(), format!("{bare}.")),
        Item::Alias => (RowKind::Alias, String::new(), format!("{bare}.")),
        Item::Column {
            relation,
            type_name,
        } => {
            let shared = collected
                .column_counts
                .get(name)
                .is_some_and(|count| *count > 1);
            let owner = relation
                .filter(|_| shared)
                .and_then(reference)
                .map(|owner| written(&folded(owner, dialect), false, dialect));
            let (detail, insert) = match owner {
                Some(owner) if type_name.is_empty() => (owner.clone(), format!("{owner}.{bare}")),
                Some(owner) => (format!("{type_name} · {owner}"), format!("{owner}.{bare}")),
                None => (type_name.to_string(), bare),
            };
            (RowKind::Column, detail, insert)
        }
    };
    SuggestionRow {
        kind,
        label: name.to_string(),
        matched: match_ranges(&collected.query, name),
        detail,
        insert,
    }
}
