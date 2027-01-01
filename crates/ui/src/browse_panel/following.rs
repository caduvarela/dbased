//! Following foreign keys from a table tab (docs/PROJECT.md 33.1): the steps the tab keeps,
//! the jump from a cell, the filter strip and the menu entries.

use std::{collections::HashMap, sync::Arc};

use dbased_commands::{
    BrowseId, Command, DetailLimit, Details, EditValue, ResultId, TableName, Value,
};
use gpui::{
    AnyElement, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, Styled as _, Subscription, Window, div,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _, button::ButtonVariants as _,
};
use gpui_kit_assets::IconName;

use super::{BrowsePanel, DetailsPane};
use crate::{
    client, export_dialog,
    follow::{Jump, table_label},
    grid::Grid,
    key_menu::{self, Follows, KeyEntries},
    registry::{self, ActionId},
    state::{GridLinks, UiState},
    toolbar,
};

/// What a tab keeps of a step it has left: its rows, selection and scroll are in the grid.
pub(super) struct KeptStep {
    table: Option<(ResultId, Entity<Grid>)>,
    details: Entity<DetailsPane>,
    seen_reloads: u64,
    observe_table: Option<Subscription>,
    linked_from: Option<Arc<Details>>,
}

impl BrowsePanel {
    /// Shows another step of this tab. Returns the structure views made for one seen for the
    /// first time, which the workspace has to listen to.
    pub fn switch_to(
        &mut self,
        browse: BrowseId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<DetailsPane>> {
        if browse == self.browse {
            return None;
        }
        let had_keyboard = self.has_keyboard(window, cx);
        self.cancel_pending_edit(window, cx);
        self.pending_jump = None;
        self.context_menu = None;
        self.copy.forget();
        self.viewer.drop_panel(window, cx);
        let left = KeptStep {
            table: self.table.take(),
            details: self.details.clone(),
            seen_reloads: self.seen_reloads,
            observe_table: self._observe_table.take(),
            linked_from: self.linked_from.take(),
        };
        self.kept.insert(self.browse, left);
        self.browse = browse;
        let made = match self.kept.remove(&browse) {
            Some(step) => {
                self.table = step.table;
                self.details = step.details;
                self.seen_reloads = step.seen_reloads;
                self._observe_table = step.observe_table;
                self.linked_from = step.linked_from;
                None
            }
            None => {
                let state = self.state.clone();
                let sink = self.sink.clone();
                let details = cx.new(|cx| DetailsPane::new(browse, state, sink, window, cx));
                self.details = details.clone();
                self.seen_reloads = 0;
                Some(details)
            }
        };
        self.sync_from_state(window, cx);
        if had_keyboard {
            self.focus(window, cx);
        }
        made
    }

    /// Frees the grids of steps the tab no longer has.
    pub(super) fn drop_closed_steps(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        self.kept.retain(|id, _| state.browse(*id).is_some());
    }

    /// Rows that arrived for a step that is not on screen.
    pub fn apply_hidden_window(
        &mut self,
        result: ResultId,
        start: u64,
        rows: Vec<Vec<Value>>,
        characters: usize,
        cx: &mut Context<Self>,
    ) {
        let mut tables = self.kept.values().filter_map(|step| step.table.as_ref());
        let Some((_, table)) = tables.find(|(known, _)| *known == result) else {
            return;
        };
        table.update(cx, |table, cx| {
            table.update_delegate(cx, |delegate, _| {
                delegate.apply_window(start, rows, characters)
            });
        });
    }

    pub fn holds_result(&self, result: ResultId) -> bool {
        let mut kept = self.kept.values().filter_map(|step| step.table.as_ref());
        self.result() == Some(result) || kept.any(|(known, _)| *known == result)
    }

    /// Hands the grid the keys that are known and what to say when it is empty.
    pub(super) fn sync_links(&mut self, cx: &mut Context<Self>) {
        let Some((_, table)) = &self.table else {
            return;
        };
        let state = self.state.read(cx);
        let Some(model) = state.browse(self.browse) else {
            return;
        };
        let empty = model.no_row_text().map(SharedString::from);
        let keys = state.browse_keys(self.browse).cloned();
        let same = match (&self.linked_from, &keys) {
            (Some(known), Some(keys)) => Arc::ptr_eq(known, keys),
            (None, None) => true,
            _ => false,
        };
        let links = (!same).then(|| table_links(keys.as_deref(), model));
        self.linked_from = keys;
        table.update(cx, |table, cx| {
            table.update_delegate(cx, |delegate, _| {
                delegate.set_empty_text(empty);
                if let Some(links) = links {
                    delegate.set_links(Arc::new(links));
                }
            });
        });
    }

    fn schema_on_screen(&self, cx: &Context<Self>) -> Option<String> {
        let state = self.state.read(cx);
        Some(state.browse(self.browse)?.table.schema.clone())
    }

    /// Whether the active cell has a key to follow.
    pub fn can_follow(&self, cx: &gpui::App) -> bool {
        let Some((_, table)) = &self.table else {
            return false;
        };
        let table = table.read(cx);
        let active = table.selection(cx).active();
        active.is_some_and(|(row, column)| table.delegate(cx).has_arrow(row, column, cx))
    }

    pub fn can_export(&self, cx: &gpui::App) -> bool {
        let model = self.state.read(cx).browse(self.browse);
        model.is_some_and(|model| model.info.is_some() && model.failure.is_none())
    }

    pub fn open_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        let state = self.state.clone();
        let sink = self.sink.clone();
        export_dialog::open_table(state, sink, self.browse, window, cx);
    }

    /// `F12` and `Shift+F12`: the key of the active cell.
    pub fn follow_selected(&mut self, new_tab: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((row, column)) = self.active_cell(cx) {
            self.follow_cell(row, column, new_tab, window, cx);
        }
    }

    fn active_cell(&self, cx: &Context<Self>) -> Option<(usize, usize)> {
        let (_, table) = self.table.as_ref()?;
        table.read(cx).selection(cx).active()
    }

    pub(super) fn follow_cell(
        &mut self,
        row: usize,
        column: usize,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let jumps = self.key_jumps(row, column, new_tab, cx);
        match <[(String, Jump); 1]>::try_from(jumps) {
            Ok([(_, jump)]) => self.jump(jump, window, cx),
            Err(jumps) if jumps.is_empty() => {}
            Err(jumps) => self.open_key_menu(jumps, row, column, window, cx),
        }
    }

    /// The keys a cell leads along, each with `schema.table (columns)`.
    fn key_jumps(
        &self,
        row: usize,
        column: usize,
        new_tab: bool,
        cx: &Context<Self>,
    ) -> Vec<(String, Jump)> {
        let Some((_, table)) = &self.table else {
            return Vec::new();
        };
        let delegate = table.read(cx).delegate(cx);
        let row_ref = delegate.row_ref(row, cx);
        delegate
            .followable(row, column, cx)
            .map(|key| {
                let columns = key.target_columns.join(", ");
                let target = &key.target;
                let label = format!("{}.{} ({columns})", target.schema, target.name);
                (label, Jump::along(key, row_ref, new_tab))
            })
            .collect()
    }

    fn staged_of(&self, jump: &Jump, cx: &Context<Self>) -> HashMap<usize, EditValue> {
        let Some((_, table)) = &self.table else {
            return HashMap::new();
        };
        let delegate = table.read(cx).delegate(cx);
        let columns = jump.columns.iter();
        columns
            .filter_map(|column| Some((*column, delegate.staged_value(jump.row, *column, cx)?)))
            .collect()
    }

    /// Reads the whole row first, so that no value goes cut into a filter.
    pub(super) fn jump(&mut self, jump: Jump, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        let staged = self.staged_of(&jump, cx);
        let read = jump.row_to_read(|column| staged.get(&column).cloned());
        let Some((start, result)) = read.zip(self.result()) else {
            self.finish_jump(jump, None, cx);
            return;
        };
        self.pending_jump = Some((start, jump));
        let fetch = Command::FetchRows {
            result,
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
            .pending_jump
            .as_ref()
            .is_none_or(|(at, _)| *at != start)
        {
            return false;
        }
        if let Some((_, jump)) = self.pending_jump.take() {
            self.finish_jump(jump, Some(row), cx);
        }
        true
    }

    fn finish_jump(&mut self, jump: Jump, row: Option<&Vec<Value>>, cx: &mut Context<Self>) {
        let staged = self.staged_of(&jump, cx);
        let row = row.map(Vec::as_slice);
        let filtered = jump.filtered(|column| staged.get(&column).cloned(), row);
        let Some(filtered) = filtered else {
            return;
        };
        let from = self.browse;
        self.run(cx, |state| {
            state.follow_from_browse(from, jump.table, Some(filtered), jump.new_tab)
        });
    }

    fn run(
        &mut self,
        cx: &mut Context<Self>,
        intent: impl FnOnce(&mut UiState) -> Option<(BrowseId, Vec<Command>)>,
    ) {
        let done = self.state.update(cx, |state, cx| {
            cx.notify();
            intent(state)
        });
        if let Some((_, commands)) = done {
            client::dispatch(&self.sink, &self.state, commands, cx);
        }
    }

    /// `Alt+Left` and `Alt+Right`.
    pub fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        let browse = self.browse;
        self.run(cx, |state| state.step_browse(browse, forward));
    }

    pub fn can_step(&self, forward: bool, cx: &gpui::App) -> bool {
        let browses = &self.state.read(cx).browses;
        browses.neighbor(self.browse, forward).is_some()
    }

    fn show_all_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        let browse = self.browse;
        let Some(table) = self.table_name(cx) else {
            return;
        };
        self.run(cx, |state| {
            state.follow_from_browse(browse, table, None, false)
        });
    }

    fn table_name(&self, cx: &Context<Self>) -> Option<TableName> {
        let state = self.state.read(cx);
        Some(state.browse(self.browse)?.table.clone())
    }

    fn cancel_read(&mut self, cx: &mut Context<Self>) {
        let commands = self
            .state
            .read(cx)
            .browse(self.browse)
            .map(|model| model.id);
        let commands = commands.map(|browse| {
            self.state
                .update(cx, |state, _| state.cancel_browse_read(browse))
        });
        client::dispatch(&self.sink, &self.state, commands.unwrap_or_default(), cx);
    }

    /// `table · column = value`, the way back and the way out of the filter.
    pub(super) fn render_filter_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.state.read(cx);
        let model = state.browse(self.browse)?;
        let filtered = model.filtered.as_ref()?;
        let text = format!("{} · {}", model.table.name, filtered.condition());
        let reading = model.filtered_read().is_some();
        let has_back = self.can_step(false, cx);
        let shown = SharedString::from(text.clone());
        let back = crate::focus::button("filter-back", cx)
            .icon(IconName::ArrowLeft)
            .tooltip(registry::tooltip(ActionId::StepBack))
            .ghost()
            .xsmall()
            .disabled(!has_back)
            .on_click(cx.listener(|panel, _, window, cx| panel.step(false, window, cx)));
        let show_all = crate::focus::button("filter-show-all", cx)
            .label(crate::i18n::text("keys.show_all"))
            .ghost()
            .xsmall()
            .on_click(cx.listener(|panel, _, window, cx| panel.show_all_rows(window, cx)));
        let cancel = reading.then(|| {
            let button = crate::focus::button("filter-cancel", cx)
                .label(crate::i18n::text("common.cancel"))
                .ghost()
                .xsmall()
                .on_click(cx.listener(|panel, _, _, cx| panel.cancel_read(cx)));
            toolbar::tagged("filter-cancel", button)
        });
        let strip = toolbar::strip(cx)
            .px_3()
            .gap_3()
            .child(toolbar::tagged("filter-back", back))
            .child(
                div()
                    .debug_selector(move || format!("filter-strip:{text}"))
                    .min_w_0()
                    .truncate()
                    .text_color(cx.theme().foreground)
                    .child(shown),
            )
            .child(toolbar::tagged("filter-show-all", show_all))
            .children(cancel);
        Some(strip.into_any_element())
    }

    /// What the menu of the active cell can lead to.
    pub(super) fn key_entries(&self, cx: &Context<Self>) -> Option<KeyEntries> {
        let (row, column) = self.active_cell(cx)?;
        let (_, table) = self.table.as_ref()?;
        let delegate = table.read(cx).delegate(cx);
        let row_ref = delegate.row_ref(row, cx);
        let schema = self.schema_on_screen(cx);
        let keys = delegate.followable(row, column, cx).map(|key| {
            let label = table_label(&key.target, schema.as_deref());
            (label, Jump::along(key, row_ref, false))
        });
        let referenced_by = delegate.links().referenced_by.iter().filter(|link| {
            let columns = link.columns.iter();
            columns
                .into_iter()
                .all(|column| delegate.has_value(row, *column, false, cx))
        });
        let referenced_by = referenced_by.map(|link| (link.label(), Jump::back(link, row_ref)));
        let only_visible = matches!(
            self.linked_from.as_deref(),
            Some(Details::Keys { limits, .. }) if limits.contains(&DetailLimit::OnlyVisibleTables)
        );
        Some(KeyEntries {
            always_new_tab: false,
            keys: keys.collect(),
            referenced_by: referenced_by.collect(),
            only_visible,
        })
    }

    fn open_key_menu(
        &mut self,
        jumps: Vec<(String, Jump)>,
        row: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, table)) = &self.table else {
            return;
        };
        let focus = table.focus_handle(cx);
        let corner = table.read(cx).cell_corner(row, column, cx);
        self.context_menu = Some(key_menu::open_keys(jumps, focus, corner, window, cx));
        cx.notify();
    }
}

impl Follows for BrowsePanel {
    fn jump_to(&mut self, jump: Jump, window: &mut Window, cx: &mut Context<Self>) {
        self.jump(jump, window, cx);
    }

    fn close_key_menu(&mut self) {
        self.context_menu = None;
    }
}

fn table_links(keys: Option<&Details>, model: &crate::state::BrowseModel) -> GridLinks {
    let Some(Details::Keys {
        own, referenced_by, ..
    }) = keys
    else {
        return GridLinks::default();
    };
    let columns: Vec<String> = model
        .info
        .iter()
        .flat_map(|info| &info.columns)
        .map(|column| column.meta.name.clone())
        .collect();
    GridLinks::of_table(&columns, own, referenced_by)
}
