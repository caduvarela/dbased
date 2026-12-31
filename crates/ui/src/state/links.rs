//! Which columns of a grid lead to another table, and which tables point at them
//! (docs/PROJECT.md 33.1). Worked out once, when the keys arrive; the painter only looks up.

use dbased_commands::{ColumnOrigin, KeyDetail, KeyKind, KeyState, ReferenceDetail, TableName};

/// A foreign key as the columns of a grid hold it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyLink {
    pub target: TableName,
    /// In the order of `columns`.
    pub target_columns: Vec<String>,
    /// Grid columns.
    pub columns: Vec<usize>,
}

/// A key of another table that points at the table behind some of the columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackLink {
    pub table: TableName,
    /// Columns of `table`.
    pub table_columns: Vec<String>,
    /// The grid columns that hold the referenced values, in the same order.
    pub columns: Vec<usize>,
}

impl BackLink {
    /// `orders (customer_id)`, as the menu lists it.
    pub fn label(&self) -> String {
        format!("{} ({})", self.table.name, self.table_columns.join(", "))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GridLinks {
    keys: Vec<KeyLink>,
    /// For each grid column, the keys it is part of.
    by_column: Vec<Vec<usize>>,
    pub referenced_by: Vec<BackLink>,
}

/// The keys of one source table of a grid and where its columns are.
pub struct SourceTable<'a> {
    pub own: &'a [KeyDetail],
    pub referenced_by: &'a [ReferenceDetail],
    /// The grid columns that show a column of this table.
    pub positions: &'a dyn Fn(&str) -> Vec<usize>,
    /// A key of several columns needs them to be of one row.
    pub one_row: bool,
}

impl GridLinks {
    pub fn new(column_count: usize) -> Self {
        Self {
            keys: Vec::new(),
            by_column: vec![Vec::new(); column_count],
            referenced_by: Vec::new(),
        }
    }

    /// The links of a table's own grid.
    pub fn of_table(
        columns: &[String],
        own: &[KeyDetail],
        referenced_by: &[ReferenceDetail],
    ) -> Self {
        let positions = |name: &str| {
            let found = columns.iter().position(|column| column == name);
            found.into_iter().collect()
        };
        let mut links = Self::new(columns.len());
        links.add(&SourceTable {
            own,
            referenced_by,
            positions: &positions,
            one_row: true,
        });
        links
    }

    pub fn add(&mut self, table: &SourceTable<'_>) {
        for key in table.own {
            for link in key_links(key, table) {
                self.push(link);
            }
        }
        for reference in table.referenced_by {
            for columns in column_sets(&reference.referenced_columns, table) {
                self.referenced_by.push(BackLink {
                    table: reference.table.clone(),
                    table_columns: reference.columns.clone(),
                    columns,
                });
            }
        }
    }

    fn push(&mut self, link: KeyLink) {
        let index = self.keys.len();
        for column in &link.columns {
            if let Some(keys) = self.by_column.get_mut(*column) {
                keys.push(index);
            }
        }
        self.keys.push(link);
    }

    pub fn has_keys(&self, column: usize) -> bool {
        self.by_column
            .get(column)
            .is_some_and(|keys| !keys.is_empty())
    }

    pub fn keys_of(&self, column: usize) -> impl Iterator<Item = &KeyLink> {
        let keys = self
            .by_column
            .get(column)
            .map(Vec::as_slice)
            .unwrap_or_default();
        keys.iter().filter_map(|index| self.keys.get(*index))
    }
}

/// The grid columns that hold `names` of one row. A single column may be shown several
/// times; several need the table to be there once.
fn column_sets(names: &[String], table: &SourceTable<'_>) -> Vec<Vec<usize>> {
    match names {
        [name] => {
            let shown = (table.positions)(name).into_iter();
            shown.map(|column| vec![column]).collect()
        }
        [] => Vec::new(),
        _ if !table.one_row => Vec::new(),
        _ => {
            let first = |name: &String| (table.positions)(name).first().copied();
            names
                .iter()
                .map(first)
                .collect::<Option<_>>()
                .into_iter()
                .collect()
        }
    }
}

fn key_links(key: &KeyDetail, table: &SourceTable<'_>) -> Vec<KeyLink> {
    let KeyKind::Foreign {
        target,
        target_columns,
        ..
    } = &key.kind
    else {
        return Vec::new();
    };
    // @NOTE: a temporal key matches a period, and SQLite may name a key whose columns do not
    // pair up: neither says which row is meant.
    if key.states.contains(&KeyState::Temporal) || target_columns.len() != key.columns.len() {
        return Vec::new();
    }
    let sets = column_sets(&key.columns, table).into_iter();
    sets.map(|columns| KeyLink {
        target: target.clone(),
        target_columns: target_columns.clone(),
        columns,
    })
    .collect()
}

/// The source tables of a result, each with whether the statement names it once.
pub fn source_tables(origins: &[Option<ColumnOrigin>]) -> Vec<(TableName, bool)> {
    let mut tables: Vec<(TableName, bool)> = Vec::new();
    for origin in origins.iter().flatten() {
        if !tables.iter().any(|(table, _)| *table == origin.table) {
            tables.push((origin.table.clone(), origin.table_named_once));
        }
    }
    tables
}

#[cfg(test)]
mod tests {
    use dbased_commands::ReferentialAction;

    use super::*;

    fn table(name: &str) -> TableName {
        TableName {
            schema: "public".into(),
            name: name.into(),
        }
    }

    fn foreign(columns: &[&str], targets: &[&str], states: Vec<KeyState>) -> KeyDetail {
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        KeyDetail {
            kind: KeyKind::Foreign {
                target: table("stock"),
                target_columns: names(targets),
                on_update: ReferentialAction::NoAction,
                on_delete: ReferentialAction::NoAction,
            },
            name: None,
            columns: names(columns),
            states,
        }
    }

    fn columns() -> Vec<String> {
        ["shop", "code", "note"].map(str::to_owned).to_vec()
    }

    #[test]
    fn a_composite_key_is_on_each_of_its_columns() {
        let key = foreign(&["shop", "code"], &["shop", "code"], Vec::new());

        let links = GridLinks::of_table(&columns(), &[key], &[]);

        assert!(links.has_keys(0) && links.has_keys(1) && !links.has_keys(2));
        assert_eq!(links.keys_of(1).next().unwrap().columns, vec![0, 1]);
    }

    #[test]
    fn keys_that_do_not_say_one_row_lead_nowhere() {
        let temporal = foreign(&["shop"], &["shop"], vec![KeyState::Temporal]);
        let unpaired = foreign(&["shop"], &["shop", "code"], Vec::new());
        let absent = foreign(&["other"], &["shop"], Vec::new());

        let links = GridLinks::of_table(&columns(), &[temporal, unpaired, absent], &[]);

        assert!((0..3).all(|column| !links.has_keys(column)));
    }

    #[test]
    fn a_key_not_enforced_still_leads() {
        let key = foreign(&["shop"], &["shop"], vec![KeyState::NotEnforced]);

        assert!(GridLinks::of_table(&columns(), &[key], &[]).has_keys(0));
    }

    #[test]
    fn a_key_of_several_columns_needs_them_from_one_row() {
        let own = [foreign(&["shop", "code"], &["shop", "code"], Vec::new())];
        let positions = |name: &str| {
            let found = columns().iter().position(|column| column == name);
            found.into_iter().collect()
        };
        let mut links = GridLinks::new(3);

        links.add(&SourceTable {
            own: &own,
            referenced_by: &[],
            positions: &positions,
            one_row: false,
        });

        assert!(!links.has_keys(0));
    }
}
