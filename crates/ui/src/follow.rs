//! A jump from a row along a key (docs/PROJECT.md 33.1), for table tabs and results.

use dbased_commands::{EditValue, FilterCondition, RowFilter, TableName, Value};

use crate::state::{BackLink, Filtered, KeyLink, RowRef};

/// Where a key or a reference leads from one row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jump {
    pub table: TableName,
    /// The columns of `table` the values pick rows by.
    pub table_columns: Vec<String>,
    /// The grid columns that hold the values, in the same order.
    pub columns: Vec<usize>,
    pub row: RowRef,
    pub new_tab: bool,
}

impl Jump {
    pub fn along(key: &KeyLink, row: RowRef, new_tab: bool) -> Self {
        Self {
            table: key.target.clone(),
            table_columns: key.target_columns.clone(),
            columns: key.columns.clone(),
            row,
            new_tab,
        }
    }

    /// The rows of another table that point at this one, always in a new tab.
    pub fn back(link: &BackLink, row: RowRef) -> Self {
        Self {
            table: link.table.clone(),
            table_columns: link.table_columns.clone(),
            columns: link.columns.clone(),
            row,
            new_tab: true,
        }
    }

    /// The loaded row to read whole before the jump, when a value is not staged.
    pub fn row_to_read(&self, staged: impl Fn(usize) -> Option<EditValue>) -> Option<u64> {
        let RowRef::Loaded(index) = self.row else {
            return None;
        };
        let loaded = self.columns.iter().any(|column| staged(*column).is_none());
        loaded.then_some(index)
    }

    /// The filter, from what is on screen: the staged values and else those of `row`. `None`
    /// when one of them is missing or `NULL`.
    pub fn filtered(
        &self,
        staged: impl Fn(usize) -> Option<EditValue>,
        row: Option<&[Value]>,
    ) -> Option<Filtered> {
        let mut unapplied = false;
        let mut conditions = Vec::new();
        for (column, name) in self.columns.iter().zip(&self.table_columns) {
            let value = match staged(*column) {
                Some(EditValue::Text(text)) => {
                    unapplied = true;
                    Value::Text(text)
                }
                Some(EditValue::Null | EditValue::Default) => return None,
                None => row?.get(*column)?.clone(),
            };
            if value == Value::Null {
                return None;
            }
            conditions.push(FilterCondition {
                column: name.clone(),
                value,
            });
        }
        let filter = RowFilter { conditions };
        (!filter.conditions.is_empty()).then_some(Filtered { filter, unapplied })
    }
}

/// `table`, with its schema when it is not the one on screen.
pub fn table_label(table: &TableName, schema_on_screen: Option<&str>) -> String {
    if schema_on_screen == Some(table.schema.as_str()) {
        return table.name.clone();
    }
    format!("{}.{}", table.schema, table.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jump() -> Jump {
        Jump {
            table: TableName {
                schema: "public".into(),
                name: "stock".into(),
            },
            table_columns: vec!["shop".into(), "code".into()],
            columns: vec![1, 2],
            row: RowRef::Loaded(7),
            new_tab: false,
        }
    }

    #[test]
    fn values_come_from_the_row_unless_staged() {
        let row = [Value::Int(0), Value::Int(3), Value::Text("a".into())];
        let typed = |column| (column == 2).then(|| EditValue::Text("b".into()));

        let filtered = jump().filtered(typed, Some(&row)).unwrap();

        assert!(filtered.unapplied);
        assert_eq!(filtered.filter.conditions[0].value, Value::Int(3));
        assert_eq!(filtered.filter.conditions[1].value, Value::Text("b".into()));
        assert_eq!(jump().row_to_read(typed), Some(7));
    }

    #[test]
    fn a_null_anywhere_in_the_key_leads_nowhere() {
        let row = [Value::Int(0), Value::Int(3), Value::Null];

        assert_eq!(jump().filtered(|_| None, Some(&row)), None);
        assert_eq!(jump().filtered(|_| Some(EditValue::Null), Some(&row)), None);
    }

    #[test]
    fn another_schema_is_written() {
        let table = jump().table;

        assert_eq!(table_label(&table, Some("public")), "stock");
        assert_eq!(table_label(&table, Some("sales")), "public.stock");
    }
}
