//! What a column's header does (docs/PROJECT.md 32.5): a click sorts, and its menu sorts,
//! hides and fits columns.

use gpui::{ClickEvent, ClipboardItem, Context, MouseButton, Pixels, Point, Window, px};
use gpui_component::menu::{PopupMenu, PopupMenuItem};

use super::view::GridView;
use crate::{popup::Popup, state::GridSelection};
use dbased_commands::{SortDirection, SortKey};

/// A pointer that moved further than this was selecting columns, not clicking one.
const CLICK_SLACK: Pixels = px(4.);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    Ascending,
    Descending,
    Unsorted,
    Hide,
    ShowAll,
    Fit,
    CopyName,
}

impl Entry {
    fn label(self) -> &'static str {
        let key = match self {
            Self::Ascending => "sort.ascending",
            Self::Descending => "sort.descending",
            Self::Unsorted => "sort.remove",
            Self::Hide => "sort.hide",
            Self::ShowAll => "sort.show_all",
            Self::Fit => "sort.fit",
            Self::CopyName => "sort.copy_name",
        };
        crate::i18n::text(key)
    }
}

impl GridView {
    /// A plain click sorts by the column: ascending, descending, then not at all.
    pub(super) fn header_clicked(
        &mut self,
        column: usize,
        event: &ClickEvent,
        cx: &mut Context<Self>,
    ) {
        let ClickEvent::Mouse(mouse) = event else {
            return;
        };
        let (down, up) = (&mouse.down, &mouse.up);
        let moved = up.position - down.position;
        let still = moved.x.abs() <= CLICK_SLACK && moved.y.abs() <= CLICK_SLACK;
        let plain = !down.modifiers.shift && !down.modifiers.secondary(cx);
        if down.button == MouseButton::Left && still && plain {
            self.sort_next(column, cx);
        }
    }

    pub(super) fn sort_next(&mut self, column: usize, cx: &mut Context<Self>) {
        let sort = SortKey::after_click(self.delegate.sort_mark(cx), column as u32);
        self.delegate.request_sort(sort, cx);
    }

    pub(super) fn open_header_menu(
        &mut self,
        column: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entries = self.header_entries(column, cx);
        let view = cx.entity();
        let popup = Popup::open(
            self.focus_handle.clone(),
            move |menu: PopupMenu| {
                entries.into_iter().fold(menu, |menu, (entry, enabled)| {
                    let menu = match entry {
                        Entry::Hide | Entry::CopyName => menu.separator(),
                        _ => menu,
                    };
                    let view = view.clone();
                    let item = PopupMenuItem::new(entry.label())
                        .disabled(!enabled)
                        .on_click(move |_, window, cx| {
                            view.update(cx, |view, cx| {
                                view.run_entry(entry, column, window, cx);
                            });
                        });
                    menu.item(item)
                })
            },
            |view: &mut Self, cx| {
                view.menu = None;
                cx.notify();
            },
            window,
            cx,
        );
        self.menu = Some(popup.at(position));
        cx.notify();
    }

    fn header_entries(&self, column: usize, cx: &Context<Self>) -> [(Entry, bool); 7] {
        let sort = self.delegate.sort_mark(cx);
        let here = sort.filter(|sort| sort.column as usize == column);
        let direction = here.map(|sort| sort.direction);
        let shown = self.delegate.shown_column_count();
        let hidden = shown < self.delegate.columns_count();
        [
            (
                Entry::Ascending,
                direction != Some(SortDirection::Ascending),
            ),
            (
                Entry::Descending,
                direction != Some(SortDirection::Descending),
            ),
            (Entry::Unsorted, sort.is_some()),
            (Entry::Hide, shown > 1),
            (Entry::ShowAll, hidden),
            (Entry::Fit, true),
            (Entry::CopyName, true),
        ]
    }

    fn run_entry(
        &mut self,
        entry: Entry,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = |direction| {
            Some(SortKey {
                column: column as u32,
                direction,
            })
        };
        match entry {
            Entry::Ascending => self
                .delegate
                .request_sort(key(SortDirection::Ascending), cx),
            Entry::Descending => self
                .delegate
                .request_sort(key(SortDirection::Descending), cx),
            Entry::Unsorted => self.delegate.request_sort(None, cx),
            Entry::Hide => self.hide_column(column, cx),
            Entry::ShowAll => self.show_all_columns(cx),
            Entry::Fit => self.fit_column(column, window, cx),
            Entry::CopyName => {
                let name = self.delegate.column(column).name.to_string();
                cx.write_to_clipboard(ClipboardItem::new_string(name));
            }
        }
    }

    pub(super) fn hide_column(&mut self, column: usize, cx: &mut Context<Self>) {
        if self.delegate.shown_column_count() <= 1 {
            return;
        }
        self.delegate.set_column_hidden(column, true);
        // @NOTE: a selection is never left in a column nobody sees.
        self.selection = GridSelection::None;
        self.dragging = None;
        cx.notify();
    }

    pub(super) fn show_all_columns(&mut self, cx: &mut Context<Self>) {
        for column in 0..self.delegate.columns_count() {
            self.delegate.set_column_hidden(column, false);
        }
        cx.notify();
    }
}
