//! Copying what a grid has selected (docs/PROJECT.md 22.4). One cell is its whole value, as
//! before; more than one, and every `Copy As`, is text the Core builds.

use std::time::Duration;

use dbased_commands::{Command, CopyFormat, EditValue, Value};
use gpui::{
    Action as _, App, ClipboardItem, Context, Entity, Focusable as _, InteractiveElement, Window,
};
use gpui_base::actions::SelectDown;
use gpui_component::menu::PopupMenu;

use crate::{
    actions::{
        CopyAsCsv, CopyAsInList, CopyAsInsert, CopyAsJson, CopyAsMarkdown, CopyWithHeaders,
        OpenCopyAs,
    },
    client::{self, CommandSink},
    grid::Grid,
    menus::{self, EntryState},
    popup::Popup,
    registry::ActionId,
    state::{
        Extent, GridSelection, RowRef, UiState, copy_line, copy_problem, copy_text, selection_text,
    },
};

/// A copy still running is said after this long.
const SAY_COPYING_AFTER: Duration = Duration::from_millis(200);

/// The `Copy As` list, in its order.
const COPY_AS: [(ActionId, CopyFormat, &str); 6] = [
    (
        ActionId::CopyWithHeaders,
        CopyFormat::TextWithHeaders,
        "copy_as.headers",
    ),
    (ActionId::CopyAsCsv, CopyFormat::Csv, "copy_as.csv"),
    (ActionId::CopyAsJson, CopyFormat::Json, "copy_as.json"),
    (
        ActionId::CopyAsMarkdown,
        CopyFormat::Markdown,
        "copy_as.markdown",
    ),
    (
        ActionId::CopyAsInsert,
        CopyFormat::SqlInsert,
        "copy_as.insert",
    ),
    (
        ActionId::CopyAsInList,
        CopyFormat::SqlInList,
        "copy_as.in_list",
    ),
];

/// The entries of `Copy As` for this selection; an IN list takes one column.
pub fn copy_as_entries(selection: &GridSelection, extent: Extent) -> Vec<EntryState> {
    let columns = selection.column_count(extent);
    COPY_AS
        .iter()
        .map(|(id, format, short_title)| {
            let fits = *format != CopyFormat::SqlInList || columns == 1;
            let mut entry = EntryState::new(*id, columns > 0 && fits);
            entry.title = Some(crate::i18n::text(short_title).into());
            entry
        })
        .collect()
}

/// Handles the `Copy As` actions dispatched to a grid or around it.
pub fn listen_to_copy_as<E: InteractiveElement, V: 'static>(
    element: E,
    cx: &mut Context<V>,
    copy: fn(&mut V, CopyFormat, &mut Window, &mut Context<V>),
    open: fn(&mut V, &mut Window, &mut Context<V>),
) -> E {
    element
        .on_action(cx.listener(move |view, _: &CopyWithHeaders, window, cx| {
            copy(view, CopyFormat::TextWithHeaders, window, cx);
        }))
        .on_action(cx.listener(move |view, _: &CopyAsCsv, window, cx| {
            copy(view, CopyFormat::Csv, window, cx);
        }))
        .on_action(cx.listener(move |view, _: &CopyAsJson, window, cx| {
            copy(view, CopyFormat::Json, window, cx);
        }))
        .on_action(cx.listener(move |view, _: &CopyAsMarkdown, window, cx| {
            copy(view, CopyFormat::Markdown, window, cx);
        }))
        .on_action(cx.listener(move |view, _: &CopyAsInsert, window, cx| {
            copy(view, CopyFormat::SqlInsert, window, cx);
        }))
        .on_action(cx.listener(move |view, _: &CopyAsInList, window, cx| {
            copy(view, CopyFormat::SqlInList, window, cx);
        }))
        .on_action(cx.listener(move |view, _: &OpenCopyAs, window, cx| open(view, window, cx)))
}

/// The `Copy As` menu at the active cell, with the format used last highlighted.
pub fn open_copy_menu<V: 'static>(
    table: &Entity<Grid>,
    state: &Entity<UiState>,
    on_dismiss: impl Fn(&mut V, &mut Context<V>) + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Option<Popup> {
    let grid = table.read(cx);
    let selection = grid.selection(cx);
    let (row, column) = selection.active()?;
    let entries = copy_as_entries(&selection, grid.delegate(cx).extent(cx));
    let last = state.read(cx).copy.last_format;
    let down_to = entries
        .iter()
        .zip(COPY_AS)
        .filter(|(entry, _)| entry.enabled)
        .position(|(_, (_, format, _))| format == last)
        .unwrap_or(0);
    let position = grid
        .cell_corner(row, column, cx)
        .unwrap_or_else(|| window.mouse_position());
    let focus = table.focus_handle(cx);
    let target = focus.clone();
    let popup = Popup::open(
        focus,
        move |menu: PopupMenu| {
            entries
                .into_iter()
                .fold(menu, |menu, entry| menus::entry(menu, entry, &target))
        },
        on_dismiss,
        window,
        cx,
    );
    highlight(down_to, window);
    Some(popup.at(position))
}

/// The menu cannot be told where to start, so it is walked there once it is drawn.
fn highlight(index: usize, window: &mut Window) {
    window.on_next_frame(move |window, _| {
        window.on_next_frame(move |window, cx| {
            for _ in 0..=index {
                window.dispatch_action(SelectDown.boxed_clone(), cx);
            }
        });
    });
}

/// What one panel copies from its grid.
#[derive(Debug, Default)]
pub struct GridCopy {
    /// The cell whose row is on its way.
    waiting: Option<(u64, usize)>,
}

impl GridCopy {
    /// `Ctrl+C`: the value of one cell, or the selection as tab separated text.
    pub fn copy_selected(
        &mut self,
        table: &Entity<Grid>,
        sink: &CommandSink,
        state: &Entity<UiState>,
        cx: &mut App,
    ) {
        let grid = table.read(cx);
        let selection = grid.selection(cx);
        let extent = grid.delegate(cx).extent(cx);
        match selection.cell_count(extent) {
            1 => {
                let Some(cell) = selection.active() else {
                    return;
                };
                self.copy_cell(table, cell, sink, state, cx);
            }
            _ => self.copy_text(table, CopyFormat::Text, sink, state, cx),
        }
    }

    /// An entry of `Copy As`, remembered for `Ctrl+Shift+C`.
    pub fn copy_as(
        &mut self,
        table: &Entity<Grid>,
        format: CopyFormat,
        sink: &CommandSink,
        state: &Entity<UiState>,
        cx: &mut App,
    ) {
        state.update(cx, |state, _| state.copy.last_format = format);
        self.copy_text(table, format, sink, state, cx);
    }

    fn copy_text(
        &mut self,
        table: &Entity<Grid>,
        format: CopyFormat,
        sink: &CommandSink,
        state: &Entity<UiState>,
        cx: &mut App,
    ) {
        let grid = table.read(cx);
        let selection = grid.selection(cx);
        let delegate = grid.delegate(cx);
        let asked = delegate.copy_selection(&selection, cx);
        if asked.columns.is_empty() {
            return;
        }
        let one_column_only = format == CopyFormat::SqlInList && asked.columns.len() > 1;
        if one_column_only {
            return;
        }
        let result = delegate.result();
        self.waiting = None;
        let (request, command) = state.update(cx, |state, cx| {
            cx.notify();
            state.start_copy(result, selection, asked, format)
        });
        client::dispatch(sink, state, vec![command], cx);
        say_copying_later(request, state.clone(), cx);
    }

    fn copy_cell(
        &mut self,
        table: &Entity<Grid>,
        (grid_row, column): (usize, usize),
        sink: &CommandSink,
        state: &Entity<UiState>,
        cx: &mut App,
    ) {
        let cancel: Vec<Command> = state
            .update(cx, |state, _| state.drop_copy())
            .into_iter()
            .collect();
        client::dispatch(sink, state, cancel, cx);
        self.waiting = None;
        let delegate = table.read(cx).delegate(cx);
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
                    whole: true,
                };
                client::dispatch(sink, state, vec![fetch], cx);
            }
        }
    }

    /// The rows moved, so a cell still on its way is another one now.
    pub fn forget(&mut self) {
        self.waiting = None;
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

fn say_copying_later(request: dbased_commands::RequestId, state: Entity<UiState>, cx: &mut App) {
    let timer = cx.background_executor().timer(SAY_COPYING_AFTER);
    cx.spawn(async move |cx| {
        timer.await;
        state.update(cx, |state, cx| {
            if state.copy.taking_long(request) {
                cx.notify();
            }
        });
    })
    .detach();
}

pub fn write(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

/// What a panel's strip says about its grid: the selection or the copy, and what went wrong.
#[derive(Debug, Default)]
pub struct StripTexts {
    pub line: Option<String>,
    pub problem: Option<String>,
}

pub fn strip_texts(table: &Entity<Grid>, has_more: bool, is_table: bool, cx: &App) -> StripTexts {
    let grid = table.read(cx);
    let selection = grid.selection(cx);
    let delegate = grid.delegate(cx);
    let extent = delegate.extent(cx);
    let status = delegate.copy_status(&selection, cx);
    let line = status
        .and_then(copy_line)
        .or_else(|| selection_text(&selection, extent, &delegate.hidden_columns(), has_more));
    let problem = status.and_then(|status| copy_problem(status, is_table));
    StripTexts { line, problem }
}
