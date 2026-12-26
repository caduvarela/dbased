//! Which tables the names in a statement mean, and what columns they have (15.3).

use std::borrow::Cow;

use dbased_commands::{ErrorInfo, TableName};
use dbased_sql::{CompletionContext, Dialect, Name, Output, Relation, Source};

use super::{Sources, Suggestions, columns::Lookup};

/// Past this nesting `*` is no longer followed.
const MAX_DEPTH: usize = 6;

/// Why the columns of a relation are not at hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Problem {
    Loading(String),
    Failed(String, ErrorInfo),
    NotFound(String),
    /// The text before the dot names nothing.
    Unknown(String),
}

impl Problem {
    /// Which of two is the one to report.
    fn rank(&self) -> u8 {
        match self {
            Self::Loading(_) => 0,
            Self::Failed(..) => 1,
            Self::NotFound(_) => 2,
            Self::Unknown(_) => 3,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Column<'a> {
    pub name: Cow<'a, str>,
    pub type_name: &'a str,
}

/// How an unquoted name reaches the catalog.
pub(super) fn folded(name: &Name, dialect: Dialect) -> String {
    if dialect == Dialect::Postgres && !name.quoted {
        return name.text.to_lowercase();
    }
    name.text.clone()
}

/// Whether `written` means `catalog`: exactly after folding, else ignoring case.
pub(super) fn means(written: &Name, catalog: &str, dialect: Dialect) -> bool {
    folded(written, dialect) == catalog || written.text.to_lowercase() == catalog.to_lowercase()
}

/// What a relation is called where its columns are qualified.
pub(super) fn reference(relation: &Relation) -> Option<&Name> {
    match (&relation.alias, &relation.source) {
        (Some(alias), _) => Some(alias),
        (None, Source::Table { name, .. }) => Some(name),
        (None, Source::Query(_)) => None,
    }
}

pub(super) struct Binder<'a> {
    pub context: &'a CompletionContext,
    pub sources: &'a Sources<'a>,
    wanted: Vec<TableName>,
    wanted_system_schema: Option<String>,
    problem: Option<Problem>,
}

impl<'a> Binder<'a> {
    pub fn new(context: &'a CompletionContext, sources: &'a Sources<'a>) -> Self {
        Self {
            context,
            sources,
            wanted: Vec::new(),
            wanted_system_schema: None,
            problem: None,
        }
    }

    pub fn finish(self, mut found: Suggestions) -> Suggestions {
        if self.sources.connected {
            found.wanted = self.wanted;
            found.wanted_system_schema = self.wanted_system_schema;
        }
        found
    }

    pub fn problem(&self) -> Option<&Problem> {
        self.problem.as_ref()
    }

    pub fn report(&mut self, problem: Problem) {
        let is_first = self
            .problem
            .as_ref()
            .is_none_or(|known| problem.rank() < known.rank());
        if is_first {
            self.problem = Some(problem);
        }
    }

    pub fn want_system_schema(&mut self, schema: &str) {
        self.wanted_system_schema = Some(schema.to_string());
    }

    fn want(&mut self, table: &TableName) {
        if !self.wanted.contains(table) {
            self.wanted.push(table.clone());
        }
    }

    /// Asks ahead for the columns of every table the statement names, wherever the cursor is.
    pub fn want_named_tables(&mut self) {
        let context = self.context;
        let relations = context.scopes.iter().flat_map(|scope| &scope.relations);
        for relation in relations {
            let Source::Table { schema, name } = &relation.source else {
                continue;
            };
            // @NOTE: held ones are named too, so that a stale entry is reloaded.
            for table in self.tables_meant(schema.as_ref(), name) {
                self.want(&table);
            }
        }
    }

    /// The table `schema.name` stands for. Several when only the database can tell which.
    pub fn tables_meant(&self, schema: Option<&Name>, name: &Name) -> Vec<TableName> {
        let dialect = self.sources.dialect;
        let lowered = name.text.to_lowercase();
        let known: Vec<TableName> = self.sources.index.map_or_else(Vec::new, |index| {
            let schemas = index.schemas();
            let mut matches: Vec<TableName> = index
                .relations_named(&lowered)
                .map(|found| TableName {
                    schema: schemas[found.schema].name.clone(),
                    name: found.name.to_string(),
                })
                .filter(|table| schema.is_none_or(|schema| means(schema, &table.schema, dialect)))
                .collect();
            let spelled = folded(name, dialect);
            if matches.iter().any(|table| table.name == spelled) {
                matches.retain(|table| table.name == spelled);
            }
            matches
        });
        let spelled = folded(name, dialect);
        if let Some(schema) = schema {
            let asked = known.into_iter().next().unwrap_or_else(|| TableName {
                schema: folded(schema, dialect),
                name: spelled,
            });
            return vec![asked];
        }
        let path = self.sources.search_path;
        let first_on_path = path
            .iter()
            .find_map(|schema| known.iter().find(|table| &table.schema == schema));
        if let Some(table) = first_on_path {
            return vec![table.clone()];
        }
        if known.len() == 1 {
            return known;
        }
        // @NOTE: while the names load the path is not known either, so nothing is guessed.
        if self.sources.index.is_none() && self.sources.names_loading {
            return Vec::new();
        }
        let system = (dialect == Dialect::Postgres).then(|| "pg_catalog".to_string());
        path.iter()
            .cloned()
            .chain(system)
            .map(|schema| TableName {
                schema,
                name: spelled.clone(),
            })
            .collect()
    }

    /// The columns of a table held for any of the tables it may mean.
    pub fn table_columns(&mut self, tables: &[TableName], shown: &str) -> Vec<Column<'a>> {
        let columns = self.sources.columns;
        let mut problem = None;
        for table in tables {
            self.want(table);
            match columns.lookup(table) {
                Lookup::Columns(found) => {
                    return found
                        .iter()
                        .map(|column| Column {
                            name: Cow::Borrowed(column.name.as_str()),
                            type_name: &column.type_name,
                        })
                        .collect();
                }
                Lookup::Loading | Lookup::Unasked => {
                    problem = Some(Problem::Loading(shown.to_string()));
                }
                Lookup::Failed(error) if !matches!(problem, Some(Problem::Loading(_))) => {
                    problem = Some(Problem::Failed(shown.to_string(), error.clone()));
                }
                Lookup::Failed(_) | Lookup::NotFound => {}
            }
        }
        // @NOTE: a disconnected tab is told so instead; nothing will arrive.
        if self.sources.connected {
            let waiting = tables.is_empty() && self.sources.names_loading;
            let fallback = if waiting {
                Problem::Loading(shown.to_string())
            } else {
                Problem::NotFound(shown.to_string())
            };
            self.report(problem.unwrap_or(fallback));
        }
        Vec::new()
    }

    pub fn columns_of(&mut self, relation: &'a Relation) -> Vec<Column<'a>> {
        self.nested_columns(relation, 0)
    }

    fn nested_columns(&mut self, relation: &'a Relation, depth: usize) -> Vec<Column<'a>> {
        match &relation.source {
            Source::Table { schema, name } => {
                let tables = self.tables_meant(schema.as_ref(), name);
                self.table_columns(&tables, &name.text)
            }
            Source::Query(outputs) => self.output_columns(outputs, depth),
        }
    }

    pub fn output_columns(&mut self, outputs: &'a [Output], depth: usize) -> Vec<Column<'a>> {
        let mut columns = Vec::new();
        if depth >= MAX_DEPTH {
            return columns;
        }
        let read = outputs.iter().find_map(|output| match output {
            Output::Relations(relations) => Some(relations.as_slice()),
            _ => None,
        });
        for output in outputs {
            match output {
                Output::Column(name) => columns.push(Column {
                    name: Cow::Owned(folded(name, self.sources.dialect)),
                    type_name: "",
                }),
                Output::AllOf(only) => {
                    for relation in read.unwrap_or_default() {
                        let chosen = only.as_ref().is_none_or(|only| {
                            reference(relation)
                                .is_some_and(|name| name.text.eq_ignore_ascii_case(&only.text))
                        });
                        if chosen {
                            columns.extend(self.nested_columns(relation, depth + 1));
                        }
                    }
                }
                Output::Relations(_) => {}
            }
        }
        columns
    }
}
