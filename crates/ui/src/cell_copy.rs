//! Ctrl+C on a grid: the selected cell's whole value. The grid only holds shortened text, so
//! a loaded row is asked from the Core first.

use dbased_commands::{Command, EditValue, Value};
use gpui::{App, ClipboardItem, Entity};
use gpui_component::table::TableState;

use crate::{
    client::{self, CommandSink},
    grid::GridDelegate,
    state::{RowRef, UiState, copy_text},
};

/// The cell whose row is on its way.
#[derive(Debug, Default)]
pub struct CellCopy {
    waiting: Option<(u64, usize)>,
}

impl CellCopy {
    pub fn copy_selected(
        &mut self,
        table: &Entity<TableState<GridDelegate>>,
        sink: &CommandSink,
        state: &Entity<UiState>,
        cx: &mut App,
    ) {
        let table = table.read(cx);
        let Some((grid_row, column)) = table.selected_cell() else {
            return;
        };
        let delegate = table.delegate();
        let row = delegate.row_ref(grid_row, cx);
        let staged = delegate.staged_value(row, column, cx);
        let result = delegate.result();
        match (staged, row) {
            (Some(EditValue::Text(text)), _) => write(text, cx),
            // @NOTE: NULL, and a default that only the database knows, are empty text.
            (Some(EditValue::Null | EditValue::Default), _) | (None, RowRef::New(_)) => {
                write(String::new(), cx);
            }
            (None, RowRef::Loaded(index)) => {
                self.waiting = Some((index, column));
                let fetch = Command::FetchRows {
                    result,
                    start: index,
                    count: 1,
                };
                client::dispatch(sink, state, vec![fetch], cx);
            }
        }
    }

    /// Copies the cell if `rows` are the row it waits for, and says so.
    pub fn take(&mut self, start: u64, rows: &[Vec<Value>], cx: &mut App) -> bool {
        let Some((row, column)) = self.waiting else {
            return false;
        };
        let [values] = rows else {
            return false;
        };
        if row != start {
            return false;
        }
        self.waiting = None;
        if let Some(value) = values.get(column) {
            write(copy_text(value), cx);
        }
        true
    }
}

fn write(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}
