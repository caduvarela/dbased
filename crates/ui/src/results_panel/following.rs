//! Following foreign keys from a result (docs/PROJECT.md 33.1): the columns that come from a
//! table are asked about as they are reached, and every jump opens a new tab.

use std::{collections::HashSet, sync::Arc};

use dbased_commands::{Command, DetailLimit, Details, Value};
use gpui::{Context, Focusable as _, Window};

use super::ResultPanel;
use crate::{
    client,
    follow::{Jump, table_label},
    key_menu::{self, Follows, KeyEntries},
    state::{GridLinks, SourceTable, source_tables},
};

/// What a result knows of the keys behind its columns.
#[derive(Default)]
pub(super) struct ResultLinks {
    reached: HashSet<usize>,
    /// The answers the grid's arrows come from.
    linked_from: Vec<Arc<Details>>,
    /// A jump waiting for the whole row it starts from, at this position.
    pending: Option<(u64, Jump)>,
}

impl ResultPanel {
    /// The pointer or the selection came to a column: its keys are wanted from now on.
    pub(super) fn reach_column(&mut self, column: usize, cx: &mut Context<Self>) {
        if !self.keys.reached.insert(column) {
            return;
        }
        self.sync_keys(cx);
    }

    /// Asks for what the reached columns still lack, and arrows what is known.
    pub(super) fn sync_keys(&mut self, cx: &mut Context<Self>) {
        if self.keys.reached.is_empty() || self.table.is_none() {
            return;
        }
        let result = self.result;
        let reached = self.keys.reached.clone();
        let commands = self
            .state
            .update(cx, |state, _| wanted(state, result, &reached));
        client::dispatch(&self.sink, &self.state, commands, cx);
        self.show_links(cx);
    }

    fn show_links(&mut self, cx: &mut Context<Self>) {
        let Some(table) = &self.table else {
            return;
        };
        let state = self.state.read(cx);
        let Some(origins) = state.result_origins(self.result).cloned() else {
            return;
        };
        let Some(connection) = state.result_connection(self.result) else {
            return;
        };
        let tables = source_tables(&origins);
        let known: Vec<_> = tables
            .iter()
            .filter_map(|(name, once)| {
                let keys = state.table_keys(connection, name)?;
                Some((name, *once, keys.clone()))
            })
            .collect();
        let same = known.len() == self.keys.linked_from.len()
            && known
                .iter()
                .zip(&self.keys.linked_from)
                .all(|((_, _, keys), seen)| Arc::ptr_eq(keys, seen));
        if same {
            return;
        }
        let mut links = GridLinks::new(origins.len());
        for (name, once, keys) in &known {
            let Details::Keys {
                own, referenced_by, ..
            } = keys.as_ref()
            else {
                continue;
            };
            let positions = |column: &str| {
                let shown = origins.iter().enumerate().filter(|(_, origin)| {
                    origin
                        .as_ref()
                        .is_some_and(|origin| origin.table == **name && origin.column == column)
                });
                shown.map(|(index, _)| index).collect()
            };
            links.add(&SourceTable {
                own,
                referenced_by,
                positions: &positions,
                one_row: *once,
            });
        }
        self.keys.linked_from = known.into_iter().map(|(_, _, keys)| keys).collect();
        table.update(cx, |table, cx| {
            table.update_delegate(cx, |delegate, _| delegate.set_links(Arc::new(links)));
        });
    }

    fn active_cell(&self, cx: &Context<Self>) -> Option<(usize, usize)> {
        self.table.as_ref()?.read(cx).selection(cx).active()
    }

    /// Whether the active cell has a key to follow.
    pub fn can_follow(&self, cx: &gpui::App) -> bool {
        let Some(table) = &self.table else {
            return false;
        };
        let table = table.read(cx);
        let active = table.selection(cx).active();
        active.is_some_and(|(row, column)| table.delegate(cx).has_arrow(row, column, cx))
    }

    /// `F12` and `Shift+F12`: the key of the active cell.
    pub fn follow_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((row, column)) = self.active_cell(cx) {
            self.follow_cell(row, column, window, cx);
        }
    }

    pub(super) fn follow_cell(
        &mut self,
        row: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let jumps = self.key_jumps(row, column, cx, |key| {
            let target = &key.table;
            let columns = key.table_columns.join(", ");
            format!("{}.{} ({columns})", target.schema, target.name)
        });
        match <[(String, Jump); 1]>::try_from(jumps) {
            Ok([(_, jump)]) => self.jump(jump, cx),
            Err(jumps) if jumps.is_empty() => {}
            Err(jumps) => {
                let Some(table) = &self.table else {
                    return;
                };
                let focus = table.focus_handle(cx);
                let corner = table.read(cx).cell_corner(row, column, cx);
                let popup = key_menu::open_keys(jumps, focus, corner, window, cx);
                self.context_menu = Some(popup);
                cx.notify();
            }
        }
    }

    fn key_jumps(
        &self,
        row: usize,
        column: usize,
        cx: &Context<Self>,
        label: impl Fn(&Jump) -> String,
    ) -> Vec<(String, Jump)> {
        let Some(table) = &self.table else {
            return Vec::new();
        };
        let delegate = table.read(cx).delegate(cx);
        let row_ref = delegate.row_ref(row, cx);
        delegate
            .followable(row, column, cx)
            .map(|key| {
                let jump = Jump::along(key, row_ref, true);
                (label(&jump), jump)
            })
            .collect()
    }

    /// What the menu of the active cell can lead to.
    pub(super) fn key_entries(&self, cx: &Context<Self>) -> Option<KeyEntries> {
        let (row, column) = self.active_cell(cx)?;
        let table = self.table.as_ref()?;
        let delegate = table.read(cx).delegate(cx);
        let row_ref = delegate.row_ref(row, cx);
        let keys = self.key_jumps(row, column, cx, |jump| table_label(&jump.table, None));
        let referenced_by = delegate.links().referenced_by.iter().filter(|link| {
            let mut columns = link.columns.iter();
            // @NOTE: the rows referring to another table of the statement are not this cell's.
            link.columns.contains(&column)
                && columns.all(|column| delegate.has_value(row, *column, false, cx))
        });
        let referenced_by = referenced_by.map(|link| (link.label(), Jump::back(link, row_ref)));
        let only_visible = self.keys.linked_from.iter().any(|keys| {
            matches!(
                keys.as_ref(),
                Details::Keys { limits, .. } if limits.contains(&DetailLimit::OnlyVisibleTables)
            )
        });
        Some(KeyEntries {
            always_new_tab: true,
            keys,
            referenced_by: referenced_by.collect(),
            only_visible,
        })
    }

    fn jump(&mut self, jump: Jump, cx: &mut Context<Self>) {
        let Some(start) = jump.row_to_read(|_| None) else {
            return;
        };
        self.keys.pending = Some((start, jump));
        let fetch = Command::FetchRows {
            result: self.result,
            start,
            count: 1,
            whole: true,
        };
        client::dispatch(&self.sink, &self.state, vec![fetch], cx);
    }

    /// True when the window was the row a jump waited for.
    pub(super) fn take_jump_row(
        &mut self,
        start: u64,
        rows: &[Vec<Value>],
        cx: &mut Context<Self>,
    ) -> bool {
        let [row] = rows else {
            return false;
        };
        if self
            .keys
            .pending
            .as_ref()
            .is_none_or(|(at, _)| *at != start)
        {
            return false;
        }
        let Some((_, jump)) = self.keys.pending.take() else {
            return false;
        };
        let Some(filtered) = jump.filtered(|_| None, Some(row)) else {
            return true;
        };
        let result = self.result;
        let opened = self.state.update(cx, |state, cx| {
            cx.notify();
            let connection = state.result_connection(result)?;
            state.open_filtered(connection, jump.table, Some(filtered))
        });
        if let Some((_, commands)) = opened {
            client::dispatch(&self.sink, &self.state, commands, cx);
        }
        true
    }
}

/// What must still be asked for the `reached` columns of a result.
fn wanted(
    state: &mut crate::state::UiState,
    result: dbased_commands::ResultId,
    reached: &HashSet<usize>,
) -> Vec<Command> {
    let mut commands = state.want_origins(result);
    let Some(origins) = state.result_origins(result).cloned() else {
        return commands;
    };
    let Some(connection) = state.result_connection(result) else {
        return commands;
    };
    for column in reached {
        if let Some(Some(origin)) = origins.get(*column) {
            commands.extend(state.want_table_keys(connection, &origin.table));
        }
    }
    commands
}

impl Follows for ResultPanel {
    fn jump_to(&mut self, jump: Jump, _: &mut Window, cx: &mut Context<Self>) {
        self.jump(jump, cx);
    }

    fn close_key_menu(&mut self) {
        self.context_menu = None;
    }
}
