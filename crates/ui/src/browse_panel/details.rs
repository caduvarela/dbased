//! The body of a structure view (docs/PROJECT.md 19.1 to 19.3): the lists, or the sentence
//! that stands for them. One per browse tab; the tab draws the toolbar.

use std::sync::Arc;

use dbased_commands::{
    BrowseId, ConnectionId, DetailSection, DetailUnavailable, Details, TableName,
};
use gpui::{
    App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, FocusHandle,
    Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _,
    Subscription, Window, div,
};
use gpui_component::{
    h_flex,
    table::{TableEvent, TableState},
};

use super::{
    details_list::ListDelegate,
    details_text::{self, Body, List},
};
use crate::{
    actions::{CopyDefinition, DETAIL_LIST_CONTEXT, FollowReference, NextList},
    client::{self, CommandSink},
    menus::{self, EntryState},
    popup::Popup,
    registry::ActionId,
    smooth_scroll::SmoothScroll,
    state::{DetailView, SourceObject, UiState},
};
use ddl::DdlView;

mod ddl;
mod render;

/// What the user asked that the workspace must carry out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailsEvent {
    /// `Enter` on a foreign key: the other table, on its Keys.
    Follow(TableName),
    /// The DDL, to be put in a new query tab of this connection.
    OpenInQuery(ConnectionId, String),
}

struct ListView {
    title: Option<&'static str>,
    empty: &'static str,
    table: Entity<TableState<ListDelegate>>,
    smooth_scroll: SmoothScroll,
    _events: Subscription,
}

enum Shown {
    Lists {
        lists: Vec<ListView>,
        footer: Vec<&'static str>,
    },
    Message(Vec<String>),
    Ddl(DdlView),
}

/// What one view was built from, so that it is only built again when that changes.
struct Built {
    content: Arc<Details>,
    language: &'static str,
    shown: Shown,
}

pub struct DetailsPane {
    id: BrowseId,
    state: Entity<UiState>,
    sink: CommandSink,
    built: [Option<Built>; 5],
    context_menu: Option<Popup>,
    focus_handle: FocusHandle,
    _observe_state: Subscription,
}

impl EventEmitter<DetailsEvent> for DetailsPane {}

impl DetailsPane {
    pub fn new(
        id: BrowseId,
        state: Entity<UiState>,
        sink: CommandSink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe_state = cx.observe_in(&state, window, |pane, _, window, cx| {
            pane.sync(window, cx);
            cx.notify();
        });
        Self {
            id,
            state,
            sink,
            built: Default::default(),
            context_menu: None,
            focus_handle: cx.focus_handle(),
            _observe_state: observe_state,
        }
    }

    fn view(&self, cx: &App) -> DetailView {
        let details = self.state.read(cx).details(self.id);
        details.map_or(DetailView::Data, |(_, views)| views.shown)
    }

    fn connection(&self, cx: &App) -> Option<ConnectionId> {
        let details = self.state.read(cx).details(self.id);
        details.map(|(connection, _)| connection)
    }

    fn content(&self, section: DetailSection, cx: &App) -> Option<Arc<Details>> {
        let (_, views) = self.state.read(cx).details(self.id)?;
        views.section(section).content.clone()
    }

    /// Builds the view on screen from the answer it holds.
    pub fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(section) = self.view(cx).section() else {
            return;
        };
        let Some(content) = self.content(section, cx) else {
            return;
        };
        let index = section as usize;
        let language = crate::i18n::current();
        let current = self.built[index].as_ref().is_some_and(|built| {
            built.language == language && Arc::ptr_eq(&built.content, &content)
        });
        if current {
            return;
        }
        let previous = self.built[index].take().map(|built| built.shown);
        let shown = match details_text::body(section, &content) {
            Body::Lists { lists, footer } => Shown::Lists {
                lists: self.build_lists(lists, previous, window, cx),
                footer,
            },
            Body::Message(mut lines) => {
                lines.extend(self.aggregate_lines(&content, cx));
                Shown::Message(lines)
            }
            Body::Ddl(ddl) => {
                let previous = match previous {
                    Some(Shown::Ddl(view)) => Some(view),
                    _ => None,
                };
                Shown::Ddl(DdlView::new(&ddl, previous, window, cx))
            }
        };
        self.built[index] = Some(Built {
            content,
            language,
            shown,
        });
        // @NOTE: the pane held the focus while there was nothing to give it to.
        if self.focus_handle.is_focused(window) {
            self.focus(window, cx);
        }
    }

    /// An aggregate has no source, so what the explorer listed stands for it.
    fn aggregate_lines(&self, content: &Details, cx: &App) -> Vec<String> {
        let aggregate = Details::Unavailable(DetailUnavailable::Aggregate);
        if *content != aggregate {
            return Vec::new();
        }
        let open = self.state.read(cx).browses.routine(self.id);
        let Some(SourceObject::Routine(routine)) = open.map(|open| &open.routine) else {
            return Vec::new();
        };
        let result = routine.result.clone();
        let result = result.unwrap_or_else(|| crate::i18n::text("detail.not_reported").to_string());
        vec![
            tr!("detail.arguments", arguments = routine.arguments),
            tr!("detail.returns", result = result),
        ]
    }

    /// New tables, or the old ones with new rows: a reload keeps the place and the cell.
    fn build_lists(
        &mut self,
        lists: Vec<List>,
        previous: Option<Shown>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<ListView> {
        let mut old = match previous {
            Some(Shown::Lists { lists, .. }) => lists.into_iter(),
            _ => Vec::new().into_iter(),
        };
        lists
            .into_iter()
            .map(|list| {
                let delegate = ListDelegate::new(&list);
                if let Some(view) = old.next() {
                    view.table.update(cx, |table, cx| {
                        *table.delegate_mut() = delegate;
                        table.refresh(cx);
                        cx.notify();
                    });
                    return ListView {
                        title: list.title,
                        empty: list.empty,
                        ..view
                    };
                }
                self.new_list(&list, delegate, window, cx)
            })
            .collect()
    }

    fn new_list(
        &mut self,
        list: &List,
        delegate: ListDelegate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ListView {
        let table = cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .sortable(false)
                .col_movable(false)
                .loop_selection(false)
                .cell_selectable(true)
                .row_header(false)
        });
        let events = cx.subscribe_in(
            &table,
            window,
            |pane, table, event: &TableEvent, window, cx| match event {
                TableEvent::DoubleClickedCell(row, _) => pane.follow(table, *row, cx),
                TableEvent::RightClickedCell(row, column) => {
                    pane.open_context_menu(table.clone(), *row, *column, window, cx);
                }
                TableEvent::ColumnWidthsChanged(widths) => {
                    let widths = widths.iter().map(|width| f32::from(*width)).collect();
                    table.update(cx, |table, _| table.delegate_mut().set_widths(widths));
                }
                _ => {}
            },
        );
        ListView {
            title: list.title,
            empty: list.empty,
            table,
            smooth_scroll: SmoothScroll::new(cx),
            _events: events,
        }
    }

    /// The tables of the view on screen that have rows.
    fn tables(&self, cx: &App) -> Vec<Entity<TableState<ListDelegate>>> {
        let Some(section) = self.view(cx).section() else {
            return Vec::new();
        };
        let built = self.built[section as usize].as_ref();
        let Some(Shown::Lists { lists, .. }) = built.map(|built| &built.shown) else {
            return Vec::new();
        };
        lists
            .iter()
            .filter(|list| {
                let table = list.table.read(cx);
                gpui_component::table::TableDelegate::rows_count(table.delegate(), cx) > 0
            })
            .map(|list| list.table.clone())
            .collect()
    }

    fn focused_table(&self, window: &Window, cx: &App) -> Option<Entity<TableState<ListDelegate>>> {
        self.tables(cx)
            .into_iter()
            .find(|table| table.focus_handle(cx).is_focused(window))
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(editor) = self.ddl_editor(cx) {
            editor.focus_handle(cx).focus(window, cx);
            return;
        }
        match self.tables(cx).first() {
            Some(table) => give_keyboard(table, window, cx),
            None => self.focus_handle.clone().focus(window, cx),
        }
    }

    /// The sentences on screen in place of a list.
    #[cfg(test)]
    pub fn shown_lines(&self, cx: &App) -> Vec<String> {
        let section = self.view(cx).section();
        let built = section.and_then(|section| self.built[section as usize].as_ref());
        match built.map(|built| &built.shown) {
            Some(Shown::Message(lines)) => lines.clone(),
            _ => Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn ddl_is_highlighted(&self) -> Option<bool> {
        self.built
            .iter()
            .flatten()
            .find_map(|built| match &built.shown {
                Shown::Ddl(view) => Some(view.highlighted),
                _ => None,
            })
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        let editor = self.ddl_editor(cx);
        editor.is_some_and(|editor| editor.focus_handle(cx).is_focused(window))
            || self.focused_table(window, cx).is_some()
            || self.focus_handle.is_focused(window)
    }

    #[cfg(test)]
    pub fn list_tables(&self, cx: &App) -> Vec<Entity<TableState<ListDelegate>>> {
        self.tables(cx)
    }

    /// Whether a list of the view on screen has a selected cell and the keyboard.
    pub fn has_cell(&self, focused: &FocusHandle, cx: &App) -> bool {
        self.tables(cx).iter().any(|table| {
            table.focus_handle(cx) == *focused && table.read(cx).selected_cell().is_some()
        })
    }

    fn follow(
        &mut self,
        table: &Entity<TableState<ListDelegate>>,
        row: usize,
        cx: &mut Context<Self>,
    ) {
        let target = table.read(cx).delegate().row(row);
        if let Some(target) = target.and_then(|row| row.target.clone()) {
            cx.emit(DetailsEvent::Follow(target));
        }
    }

    fn selected(&self, window: &Window, cx: &App) -> Option<(usize, usize, ListTable)> {
        let table = self.focused_table(window, cx)?;
        let (row, column) = table.read(cx).selected_cell()?;
        Some((row, column, table))
    }

    fn follow_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((row, _, table)) = self.selected(window, cx) {
            self.follow(&table, row, cx);
        }
    }

    /// The statement of the selected row of any list of the view on screen.
    fn definition(&self, cx: &App) -> Option<String> {
        self.tables(cx).iter().find_map(|table| {
            let table = table.read(cx);
            let (row, _) = table.selected_cell()?;
            table.delegate().row(row)?.definition.clone()
        })
    }

    pub fn has_definition(&self, cx: &App) -> bool {
        self.definition(cx).is_some()
    }

    pub fn copy_ddl(&mut self, cx: &mut Context<Self>) {
        if let Some(sql) = self.shown_ddl(cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(sql));
        }
    }

    pub fn open_ddl_in_query(&mut self, cx: &mut Context<Self>) {
        if let (Some(connection), Some(sql)) = (self.connection(cx), self.shown_ddl(cx)) {
            cx.emit(DetailsEvent::OpenInQuery(connection, sql));
        }
    }

    pub fn copy_definition(&mut self, cx: &mut Context<Self>) {
        if let Some(definition) = self.definition(cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(definition));
        }
    }

    fn focus_next_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tables = self.tables(cx);
        let focused = tables
            .iter()
            .position(|table| table.focus_handle(cx).is_focused(window));
        let next = focused.map_or(0, |index| (index + 1) % tables.len());
        if let Some(table) = tables.get(next) {
            give_keyboard(table, window, cx);
            cx.notify();
        }
    }

    fn open_context_menu(
        &mut self,
        table: Entity<TableState<ListDelegate>>,
        row: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        table.update(cx, |table, cx| table.set_selected_cell(row, column, cx));
        let has_definition = table
            .read(cx)
            .delegate()
            .row(row)
            .is_some_and(|row| row.definition.is_some());
        let focus = table.focus_handle(cx);
        focus.focus(window, cx);
        let target = focus.clone();
        let popup = Popup::open(
            focus,
            move |menu| {
                let entry = |menu, state| menus::entry(menu, state, &target);
                let menu = entry(menu, EntryState::new(ActionId::Copy, true));
                if !has_definition {
                    return menu;
                }
                entry(menu, EntryState::new(ActionId::CopyDefinition, true))
            },
            |pane: &mut Self, cx| {
                pane.context_menu = None;
                cx.notify();
            },
            window,
            cx,
        );
        self.context_menu = Some(popup.at(window.mouse_position()));
        cx.notify();
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        let Some(connection) = self.connection(cx) else {
            return;
        };
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.connect(connection)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let id = self.id;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.reload_view(id)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }
}

type ListTable = Entity<TableState<ListDelegate>>;

fn copy_selected_cell(table: &ListTable, cx: &mut App) {
    let table = table.read(cx);
    let Some((row, column)) = table.selected_cell() else {
        return;
    };
    if let Some(text) = table.delegate().text(row, column).map(str::to_string) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
}

fn give_keyboard(table: &ListTable, window: &mut Window, cx: &mut App) {
    // @NOTE: without a selected cell the arrows select whole rows, which cannot be copied.
    table.update(cx, |table, cx| {
        if table.selected_cell().is_none() {
            table.set_selected_cell(0, 0, cx);
        }
    });
    table.focus_handle(cx).focus(window, cx);
}

impl Render for DetailsPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync(window, cx);
        let section = self.view(cx).section();
        let built = section.and_then(|section| {
            self.content(section, cx)?;
            self.built[section as usize].as_ref()
        });
        let has_body = !self.tables(cx).is_empty() || self.ddl_editor(cx).is_some();
        let body = match built {
            Some(built) => self.render_shown(&built.shown, cx),
            None => self.render_waiting(cx),
        };
        let context_menu = self.context_menu.as_ref().map(|popup| popup.element(cx));
        let mut root = h_flex()
            .size_full()
            .items_start()
            .key_context(DETAIL_LIST_CONTEXT)
            .on_action(cx.listener(|pane, _: &CopyDefinition, _, cx| pane.copy_definition(cx)))
            .on_action(cx.listener(|pane, _: &FollowReference, window, cx| {
                pane.follow_selected(window, cx);
            }))
            .on_action(cx.listener(|pane, _: &NextList, window, cx| {
                pane.focus_next_list(window, cx);
            }));
        // @NOTE: a table or editor tracks its own focus; without one the pane has to.
        if !has_body {
            root = root.track_focus(&self.focus_handle);
        }
        root.child(div().size_full().child(body))
            .children(context_menu)
    }
}
