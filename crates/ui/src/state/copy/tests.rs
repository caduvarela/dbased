use dbased_commands::{CopiedText, EditValue};

use super::*;

const EXTENT: Extent = Extent {
    rows: 12,
    columns: 3,
};

#[test]
fn a_range_of_cells_is_asked_as_its_rows_and_columns() {
    let cells = GridSelection::Cells {
        anchor: (3, 2),
        active: (1, 1),
    };

    let asked = copy_selection(&cells, EXTENT, 0, None);

    assert_eq!(asked.rows.len(), 1);
    assert_eq!(asked.rows[0], 1..4);
    assert_eq!(asked.columns, [1, 2]);
    assert!(asked.staged.is_empty());
}

#[test]
fn new_rows_go_along_and_loaded_rows_are_numbered_without_them() {
    let mut staging = StagedChanges::default();
    let added = staging.add_row();
    staging.edit_new(added, 1, EditValue::Text("new".to_string()));
    let originals = vec![Some(EditValue::Text("old".to_string())); 3];
    staging.edit_loaded(1, &originals, 1, EditValue::Text("edited".to_string()));
    staging.edit_loaded(2, &originals, 2, EditValue::Null);
    staging.delete(RowRef::Loaded(3));
    staging.edit_loaded(9, &originals, 1, EditValue::Null);
    // The new row, then loaded rows 0 to 3; column 1 only.
    let cells = GridSelection::Cells {
        anchor: (0, 1),
        active: (4, 1),
    };

    let asked = copy_selection(&cells, EXTENT, 1, Some(&staging));

    assert_eq!(asked.rows.len(), 1);
    assert_eq!(asked.rows[0], 0..4);
    let edit = |text: &str| CellEdit {
        column: 1,
        value: EditValue::Text(text.to_string()),
    };
    assert_eq!(
        asked.staged,
        [
            RowChange::Insert {
                cells: vec![edit("new")]
            },
            RowChange::Update {
                row: 1,
                cells: vec![edit("edited")]
            },
        ]
    );
}

fn started(model: &mut CopyModel, request: u64) -> (ResultId, GridSelection) {
    let result = ResultId {
        request: RequestId(1),
        statement: 0,
    };
    let selection = GridSelection::row(2);
    let format = CopyFormat::Json;
    model.start(RequestId(request), result, selection.clone(), format, 3);
    (result, selection)
}

fn ready(text: &str) -> CopyOutcome {
    CopyOutcome::Ready(CopiedText {
        text: text.to_string(),
        rows: 1,
        notes: Vec::new(),
    })
}

#[test]
fn only_the_latest_copy_gets_the_clipboard() {
    let mut model = CopyModel::default();
    started(&mut model, 1);
    let (result, selection) = started(&mut model, 2);

    assert_eq!(model.answered(RequestId(1), ready("late")), None);
    assert_eq!(
        model.answered(RequestId(2), ready("abc")),
        Some("abc".to_string())
    );
    let done = CopyStatus::Done {
        rows: 1,
        columns: 3,
        format: CopyFormat::Json,
        bytes: 3,
        notes: Vec::new(),
    };
    assert_eq!(model.status(result, &selection), Some(&done));
    assert_eq!(model.status(result, &GridSelection::row(3)), None);
    assert_eq!(model.forget(), None);
}

#[test]
fn a_forgotten_copy_takes_no_answer() {
    let mut model = CopyModel::default();
    started(&mut model, 1);

    assert_eq!(model.forget(), Some(RequestId(1)));
    assert_eq!(model.answered(RequestId(1), ready("late")), None);
}
