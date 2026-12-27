//! The edits a browse tab holds before Apply (docs/PROJECT.md 13.4). Pure: no GPUI, no I/O.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use dbased_commands::{CellEdit, ChangeSet, EditValue, KeyMode, RowChange, Value};

/// A row of the grid: loaded from the table, or created by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RowRef {
    /// Index into the browse buffer.
    Loaded(u64),
    /// Position among the new rows, in creation order.
    New(usize),
}

impl RowRef {
    /// The buffer index; `None` for a new row.
    pub fn loaded_index(self) -> Option<u64> {
        match self {
            Self::Loaded(index) => Some(index),
            Self::New(_) => None,
        }
    }
}

/// How many rows of each kind are staged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StagedCounts {
    pub updated: usize,
    pub inserted: usize,
    pub deleted: usize,
}

impl StagedCounts {
    /// "3 updated, 1 deleted": the kinds of change there are any of.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.updated > 0 {
            parts.push(tr_count!("browse.staged_updated", self.updated));
        }
        if self.inserted > 0 {
            parts.push(tr_count!("browse.staged_inserted", self.inserted));
        }
        if self.deleted > 0 {
            parts.push(tr_count!("browse.staged_deleted", self.deleted));
        }
        parts.join(", ")
    }

    pub fn total(&self) -> usize {
        self.updated + self.inserted + self.deleted
    }
}

/// The cells of a loaded row the user changed, with the values they replace.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LoadedEdit {
    /// `None` for a cell that cannot be edited as text (binary).
    originals: Vec<Option<EditValue>>,
    cells: BTreeMap<u32, EditValue>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StagedChanges {
    edits: BTreeMap<u64, LoadedEdit>,
    deleted: BTreeSet<u64>,
    /// Only the cells that are not at their default.
    new_rows: Vec<BTreeMap<u32, EditValue>>,
    /// Why a row was rejected by the last apply.
    marks: HashMap<RowRef, String>,
}

impl StagedChanges {
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty() && self.deleted.is_empty() && self.new_rows.is_empty()
    }

    pub fn counts(&self) -> StagedCounts {
        StagedCounts {
            updated: self.edits.len(),
            inserted: self.new_rows.len(),
            deleted: self.deleted.len(),
        }
    }

    pub fn new_row_count(&self) -> usize {
        self.new_rows.len()
    }

    /// The loaded rows with staged values, in row order.
    pub fn edited_rows(&self) -> impl Iterator<Item = u64> + '_ {
        self.edits.keys().copied()
    }

    pub fn is_deleted(&self, row: u64) -> bool {
        self.deleted.contains(&row)
    }

    /// The loaded values of a row that has staged edits.
    pub fn originals(&self, row: u64) -> Option<&[Option<EditValue>]> {
        self.edits.get(&row).map(|edit| edit.originals.as_slice())
    }

    /// The staged value of a cell, `None` when it is as loaded (or, in a new row, at its
    /// default).
    pub fn value(&self, row: RowRef, column: u32) -> Option<&EditValue> {
        match row {
            RowRef::Loaded(index) => self.edits.get(&index)?.cells.get(&column),
            RowRef::New(index) => self.new_rows.get(index)?.get(&column),
        }
    }

    /// Stages `value` for a cell of a loaded row. Putting back the loaded value removes the
    /// edit; a deleted row takes no edits.
    pub fn edit_loaded(
        &mut self,
        row: u64,
        originals: &[Option<EditValue>],
        column: u32,
        value: EditValue,
    ) {
        if self.deleted.contains(&row) {
            return;
        }
        let same_as_loaded = originals
            .get(column as usize)
            .is_some_and(|original| original.as_ref() == Some(&value));
        if same_as_loaded {
            self.unstage_cell(row, column);
            return;
        }
        let edit = self.edits.entry(row).or_insert_with(|| LoadedEdit {
            originals: originals.to_vec(),
            cells: BTreeMap::new(),
        });
        edit.cells.insert(column, value);
        self.marks.remove(&RowRef::Loaded(row));
    }

    fn unstage_cell(&mut self, row: u64, column: u32) {
        let Some(edit) = self.edits.get_mut(&row) else {
            return;
        };
        edit.cells.remove(&column);
        if edit.cells.is_empty() {
            self.edits.remove(&row);
        }
        self.marks.remove(&RowRef::Loaded(row));
    }

    /// Stages `value` for a cell of a new row; `Default` puts the cell back to its default.
    pub fn edit_new(&mut self, row: usize, column: u32, value: EditValue) {
        let Some(cells) = self.new_rows.get_mut(row) else {
            return;
        };
        if value == EditValue::Default {
            cells.remove(&column);
        } else {
            cells.insert(column, value);
        }
        self.marks.remove(&RowRef::New(row));
    }

    /// Appends a row with every cell at its default and returns its position.
    pub fn add_row(&mut self) -> usize {
        self.new_rows.push(BTreeMap::new());
        self.new_rows.len() - 1
    }

    /// Marks a loaded row for deletion, dropping its edits; deleting a new row removes it.
    pub fn delete(&mut self, row: RowRef) {
        match row {
            RowRef::Loaded(index) => {
                self.edits.remove(&index);
                self.marks.remove(&row);
                self.deleted.insert(index);
            }
            RowRef::New(index) => self.remove_new_row(index),
        }
    }

    /// Undoes whatever is staged for one row.
    pub fn revert(&mut self, row: RowRef) {
        match row {
            RowRef::Loaded(index) => {
                self.edits.remove(&index);
                self.deleted.remove(&index);
                self.marks.remove(&row);
            }
            RowRef::New(index) => self.remove_new_row(index),
        }
    }

    fn remove_new_row(&mut self, index: usize) {
        if index >= self.new_rows.len() {
            return;
        }
        self.new_rows.remove(index);
        // @NOTE: later new rows move up, so their marks would point at the wrong row.
        self.marks.retain(|row, _| !matches!(row, RowRef::New(_)));
    }

    pub fn discard_all(&mut self) {
        *self = Self::default();
    }

    pub fn mark(&mut self, row: RowRef, message: String) {
        self.marks.insert(row, message);
    }

    pub fn mark_of(&self, row: RowRef) -> Option<&str> {
        self.marks.get(&row).map(String::as_str)
    }

    pub fn clear_marks(&mut self) {
        self.marks.clear();
    }

    /// The change set in the canonical order: deletes, updates, then inserts, each by row
    /// (docs/PROJECT.md 13.5). The rows, in the same order, say what each position is.
    pub fn change_set(&self, key: KeyMode) -> (ChangeSet, Vec<RowRef>) {
        let mut changes = Vec::new();
        let mut rows = Vec::new();
        for row in &self.deleted {
            changes.push(RowChange::Delete { row: *row });
            rows.push(RowRef::Loaded(*row));
        }
        for (row, edit) in &self.edits {
            changes.push(RowChange::Update {
                row: *row,
                cells: cell_edits(&edit.cells),
            });
            rows.push(RowRef::Loaded(*row));
        }
        for (index, cells) in self.new_rows.iter().enumerate() {
            changes.push(RowChange::Insert {
                cells: cell_edits(cells),
            });
            rows.push(RowRef::New(index));
        }
        (ChangeSet { key, changes }, rows)
    }
}

fn cell_edits(cells: &BTreeMap<u32, EditValue>) -> Vec<CellEdit> {
    cells
        .iter()
        .map(|(column, value)| CellEdit {
            column: *column,
            value: value.clone(),
        })
        .collect()
}

/// The text a loaded cell starts an edit with; `None` when it cannot be edited as text.
pub fn original_edit_value(value: &Value) -> Option<EditValue> {
    match value {
        Value::Null => Some(EditValue::Null),
        Value::Bytes(_) => None,
        Value::Bool(flag) => Some(EditValue::Text(flag.to_string())),
        Value::Int(number) => Some(EditValue::Text(number.to_string())),
        Value::Float(number) => Some(EditValue::Text(number.to_string())),
        Value::Decimal(text)
        | Value::Text(text)
        | Value::Timestamp(text)
        | Value::Date(text)
        | Value::Time(text)
        | Value::Uuid(text)
        | Value::Json(text)
        | Value::Unknown(text) => Some(EditValue::Text(text.clone())),
    }
}

pub fn original_row(values: &[Value]) -> Vec<Option<EditValue>> {
    values.iter().map(original_edit_value).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> EditValue {
        EditValue::Text(value.to_string())
    }

    fn originals() -> Vec<Option<EditValue>> {
        vec![
            Some(text("1")),
            Some(text("a@x.com")),
            Some(EditValue::Null),
        ]
    }

    #[test]
    fn the_summary_omits_what_did_not_happen() {
        let counts = StagedCounts {
            updated: 3,
            inserted: 0,
            deleted: 1,
        };
        assert_eq!(counts.summary(), "3 updated, 1 deleted");
    }

    #[test]
    fn a_new_staging_is_empty() {
        let staged = StagedChanges::default();
        assert!(staged.is_empty());
        assert_eq!(staged.counts().total(), 0);
    }

    #[test]
    fn editing_a_cell_stages_it_and_editing_it_back_removes_the_edit() {
        let mut staged = StagedChanges::default();
        staged.edit_loaded(4, &originals(), 1, text("b@x.com"));
        assert_eq!(staged.value(RowRef::Loaded(4), 1), Some(&text("b@x.com")));
        assert_eq!(staged.counts().updated, 1);

        staged.edit_loaded(4, &originals(), 1, text("a@x.com"));
        assert!(staged.is_empty());
        assert_eq!(staged.value(RowRef::Loaded(4), 1), None);
    }

    #[test]
    fn a_row_with_two_edits_stays_staged_until_both_are_undone() {
        let mut staged = StagedChanges::default();
        staged.edit_loaded(4, &originals(), 1, text("b@x.com"));
        staged.edit_loaded(4, &originals(), 2, text("nick"));
        assert_eq!(staged.counts().updated, 1);
        staged.edit_loaded(4, &originals(), 1, text("a@x.com"));
        assert_eq!(staged.counts().updated, 1);
        staged.edit_loaded(4, &originals(), 2, EditValue::Null);
        assert!(staged.is_empty());
    }

    #[test]
    fn null_differs_from_the_empty_string() {
        let mut staged = StagedChanges::default();
        staged.edit_loaded(0, &originals(), 2, text(""));
        assert_eq!(staged.value(RowRef::Loaded(0), 2), Some(&text("")));
        staged.edit_loaded(0, &originals(), 1, EditValue::Null);
        assert_eq!(staged.value(RowRef::Loaded(0), 1), Some(&EditValue::Null));
    }

    #[test]
    fn deleting_an_edited_row_drops_its_edits() {
        let mut staged = StagedChanges::default();
        staged.edit_loaded(2, &originals(), 1, text("b@x.com"));
        staged.delete(RowRef::Loaded(2));
        let counts = staged.counts();
        assert_eq!((counts.updated, counts.deleted), (0, 1));
        assert!(staged.is_deleted(2));
    }

    #[test]
    fn a_deleted_row_takes_no_edits_until_it_is_reverted() {
        let mut staged = StagedChanges::default();
        staged.delete(RowRef::Loaded(2));
        staged.edit_loaded(2, &originals(), 1, text("b@x.com"));
        assert_eq!(staged.counts().updated, 0);
        staged.revert(RowRef::Loaded(2));
        assert!(staged.is_empty());
        staged.edit_loaded(2, &originals(), 1, text("b@x.com"));
        assert_eq!(staged.counts().updated, 1);
    }

    #[test]
    fn new_rows_start_at_default_and_keep_creation_order() {
        let mut staged = StagedChanges::default();
        assert_eq!(staged.add_row(), 0);
        assert_eq!(staged.add_row(), 1);
        assert_eq!(staged.value(RowRef::New(0), 1), None);
        staged.edit_new(1, 1, text("second"));
        staged.edit_new(0, 1, text("first"));
        let (set, rows) = staged.change_set(KeyMode::Identity);
        assert_eq!(rows, vec![RowRef::New(0), RowRef::New(1)]);
        assert_eq!(
            set.changes,
            vec![
                RowChange::Insert {
                    cells: vec![CellEdit {
                        column: 1,
                        value: text("first")
                    }]
                },
                RowChange::Insert {
                    cells: vec![CellEdit {
                        column: 1,
                        value: text("second")
                    }]
                },
            ]
        );
    }

    #[test]
    fn setting_a_new_cell_back_to_default_leaves_it_out_of_the_insert() {
        let mut staged = StagedChanges::default();
        staged.add_row();
        staged.edit_new(0, 0, text("7"));
        staged.edit_new(0, 0, EditValue::Default);
        let (set, _) = staged.change_set(KeyMode::Identity);
        assert_eq!(set.changes, vec![RowChange::Insert { cells: vec![] }]);
    }

    #[test]
    fn deleting_a_new_row_removes_it() {
        let mut staged = StagedChanges::default();
        staged.add_row();
        staged.add_row();
        staged.edit_new(1, 1, text("kept"));
        staged.delete(RowRef::New(0));
        assert_eq!(staged.new_row_count(), 1);
        assert_eq!(staged.value(RowRef::New(0), 1), Some(&text("kept")));
    }

    #[test]
    fn the_change_set_is_deletes_then_updates_then_inserts_each_by_row() {
        let mut staged = StagedChanges::default();
        staged.add_row();
        staged.edit_loaded(9, &originals(), 1, text("late"));
        staged.edit_loaded(3, &originals(), 2, text("early"));
        staged.delete(RowRef::Loaded(7));
        staged.delete(RowRef::Loaded(5));
        let (set, rows) = staged.change_set(KeyMode::AllColumns);
        assert_eq!(set.key, KeyMode::AllColumns);
        assert_eq!(
            rows,
            vec![
                RowRef::Loaded(5),
                RowRef::Loaded(7),
                RowRef::Loaded(3),
                RowRef::Loaded(9),
                RowRef::New(0),
            ]
        );
        assert!(matches!(set.changes[0], RowChange::Delete { row: 5 }));
        assert!(matches!(set.changes[2], RowChange::Update { row: 3, .. }));
        assert!(matches!(set.changes[4], RowChange::Insert { .. }));
    }

    #[test]
    fn a_row_appears_once_with_its_cells_in_column_order() {
        let mut staged = StagedChanges::default();
        staged.edit_loaded(1, &originals(), 2, text("n"));
        staged.edit_loaded(1, &originals(), 1, text("m"));
        let (set, _) = staged.change_set(KeyMode::Identity);
        let columns: Vec<u32> = set
            .changes
            .iter()
            .flat_map(|change| match change {
                RowChange::Update { cells, .. } => cells.iter().map(|cell| cell.column).collect(),
                _ => Vec::new(),
            })
            .collect();
        assert_eq!(set.changes.len(), 1);
        assert_eq!(columns, vec![1, 2]);
    }

    #[test]
    fn reverting_a_row_undoes_only_that_row() {
        let mut staged = StagedChanges::default();
        staged.edit_loaded(1, &originals(), 1, text("m"));
        staged.edit_loaded(2, &originals(), 1, text("n"));
        staged.revert(RowRef::Loaded(1));
        assert_eq!(staged.value(RowRef::Loaded(1), 1), None);
        assert_eq!(staged.value(RowRef::Loaded(2), 1), Some(&text("n")));
    }

    #[test]
    fn discarding_everything_leaves_nothing_behind() {
        let mut staged = StagedChanges::default();
        staged.add_row();
        staged.delete(RowRef::Loaded(1));
        staged.edit_loaded(2, &originals(), 1, text("n"));
        staged.mark(RowRef::Loaded(1), "conflict".to_string());
        staged.discard_all();
        assert!(staged.is_empty());
        assert_eq!(staged.mark_of(RowRef::Loaded(1)), None);
    }

    #[test]
    fn marks_go_when_the_row_is_reverted_or_edited_again() {
        let mut staged = StagedChanges::default();
        staged.edit_loaded(1, &originals(), 1, text("m"));
        staged.mark(RowRef::Loaded(1), "conflict".to_string());
        assert_eq!(staged.mark_of(RowRef::Loaded(1)), Some("conflict"));
        staged.edit_loaded(1, &originals(), 1, text("again"));
        assert_eq!(staged.mark_of(RowRef::Loaded(1)), None);

        staged.mark(RowRef::Loaded(1), "conflict".to_string());
        staged.revert(RowRef::Loaded(1));
        assert_eq!(staged.mark_of(RowRef::Loaded(1)), None);
        staged.clear_marks();
    }

    #[test]
    fn loaded_values_become_edit_text_and_binary_cannot() {
        let values = vec![
            Value::Int(7),
            Value::Null,
            Value::Bool(true),
            Value::Text("a\nb".to_string()),
            Value::Bytes(vec![1]),
        ];
        assert_eq!(
            original_row(&values),
            vec![
                Some(text("7")),
                Some(EditValue::Null),
                Some(text("true")),
                Some(text("a\nb")),
                None,
            ]
        );
    }
}
