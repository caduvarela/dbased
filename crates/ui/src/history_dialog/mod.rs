//! The Query History (docs/PROJECT.md 20.2): find SQL that was run before and have it back in
//! a tab. What it shows lives in `state::history`; this draws it and takes its keys.

mod details;
mod list;
pub(crate) mod texts;

use std::{cell::Cell, time::Duration};

use dbased_commands::{Command, SavedConnection};
use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Point, Render, SharedString, Styled as _,
    Subscription, Task, WeakEntity, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex,
    input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp},
    list::{List, ListState},
    menu::PopupMenuItem,
    v_flex,
};
use gpui_kit_assets::IconName;

use crate::{
    actions::{CopyHistoryEntry, HISTORY_CONTEXT, RemoveHistoryEntry},
    client::{self, CommandSink},
    discard_alert, modal,
    popup::Popup,
    state::{HistoryContent, UiState},
    toolbar,
    workspace::Workspace,
};

const WIDTH: f32 = 860.0;
/// Left free around the dialog on a small window.
const MARGIN: f32 = 32.0;
const TOP: f32 = 64.0;
/// Typing is searched this long after the last key (20.3).
const SEARCH_DELAY: Duration = Duration::from_millis(100);

pub struct HistoryDialog {
    state: Entity<UiState>,
    sink: CommandSink,
    workspace: WeakEntity<Workspace>,
    input: Entity<InputState>,
    list: Entity<ListState<list::HistoryList>>,
    /// The filter's choices or a row's actions.
    menu: Option<Popup>,
    /// The open menu hangs from the filter button rather than from the pointer.
    menu_under_filter: bool,
    debounce: Task<()>,
    /// Enter was pressed before the rows of the typed text arrived.
    open_when_found: bool,
    seen_revision: u64,
    _subscriptions: [Subscription; 2],
}

pub fn open(
    state: Entity<UiState>,
    sink: CommandSink,
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<HistoryDialog> {
    let dialog = cx.new(|cx| HistoryDialog::new(state, sink, workspace, window, cx));
    let content = dialog.clone();
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            content.read(cx).input.clone().update(cx, |input, cx| {
                input.focus(window, cx);
            });
        }
        let available = window.viewport_size().width - px(MARGIN);
        shell
            .close_button(false)
            .p_0()
            .margin_top(px(TOP))
            .w(px(WIDTH).min(available))
            .child(content.clone())
    });
    dialog
}

impl HistoryDialog {
    fn new(
        state: Entity<UiState>,
        sink: CommandSink,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::text("history.search_placeholder"))
        });
        let delegate = list::HistoryList::new(state.clone(), cx.weak_entity());
        let list = cx.new(|cx| ListState::new(delegate, window, cx));
        let typed = cx.subscribe_in(
            &input,
            window,
            |dialog, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    dialog.search_soon(window, cx);
                }
            },
        );
        let follow = cx.observe_in(&state, window, |dialog, _, window, cx| {
            dialog.sync_list(window, cx);
        });
        Self {
            state,
            sink,
            workspace,
            input,
            list,
            menu: None,
            menu_under_filter: false,
            debounce: Task::ready(()),
            open_when_found: false,
            seen_revision: 0,
            _subscriptions: [typed, follow],
        }
    }

    /// Changes the state and sends what comes of it.
    fn send(&mut self, change: impl FnOnce(&mut UiState) -> Vec<Command>, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            change(state)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    fn search_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_when_found = false;
        self.debounce = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SEARCH_DELAY).await;
            this.update(cx, |dialog, cx| {
                let text = dialog.input.read(cx).value().to_string();
                dialog.send(|state| state.ask_history(&text), cx);
            })
            .ok();
        });
    }

    /// Brings the list to the rows and the highlight of the state.
    fn sync_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let history = &self.state.read(cx).history;
        let (selected, revision) = (history.selected(), history.revision());
        let new_rows = revision != self.seen_revision;
        self.seen_revision = revision;
        self.list.update(cx, |list, cx| {
            list.set_selected_index(Some(list::index_of(selected)), window, cx);
            if new_rows {
                list.scroll_to_selected_item(window, cx);
            }
            cx.notify();
        });
        if self.open_when_found && self.has_answer(cx) {
            self.open_when_found = false;
            self.open_entry(window, cx);
        }
        cx.notify();
    }

    fn has_answer(&self, cx: &App) -> bool {
        let text = self.input.read(cx).value();
        self.state.read(cx).history.has_answer_for(&text)
    }

    /// Opens the highlighted entry, or the first one of a search that is still on its way.
    fn open_found(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_answer(cx) {
            self.open_entry(window, cx);
            return;
        }
        self.debounce = Task::ready(());
        self.open_when_found = true;
        let text = self.input.read(cx).value().to_string();
        self.send(|state| state.ask_history(&text), cx);
    }

    fn move_highlight(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.open_when_found = false;
        let history = &self.state.read(cx).history;
        let target = history.selected().saturating_add_signed(step);
        self.state.update(cx, |state, cx| {
            state.history.select(target);
            cx.notify();
        });
        let selected = self.state.read(cx).history.selected();
        self.list.update(cx, |list, cx| {
            list.set_selected_index(Some(list::index_of(selected)), window, cx);
            list.scroll_to_selected_item(window, cx);
        });
        cx.notify();
    }

    fn open_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let history = &self.state.read(cx).history;
        if !history.keeping() {
            return;
        }
        let Some(row) = history.selected_row().cloned() else {
            return;
        };
        let words = history.words();
        let workspace = self.workspace.clone();
        window.close_dialog(cx);
        workspace
            .update(cx, |workspace, cx| {
                workspace.open_history_entry(&row, &words, window, cx);
            })
            .ok();
    }

    fn copy_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.state.read(cx).history.selected_row() else {
            return;
        };
        let sql = row.entry.sql.to_string();
        cx.write_to_clipboard(ClipboardItem::new_string(sql));
        self.focus_search(window, cx);
    }

    fn remove_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send(UiState::delete_history_entry, cx);
        self.sync_list(window, cx);
        self.focus_search(window, cx);
    }

    fn ask_to_clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.weak_entity();
        confirm_clearing(
            move |_, cx| {
                dialog
                    .update(cx, |dialog, cx| dialog.send(UiState::clear_history, cx))
                    .ok();
            },
            window,
            cx,
        );
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        window.close_dialog(cx);
        workspace
            .update(cx, |workspace, cx| workspace.open_settings(window, cx))
            .ok();
    }

    fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn open_popup(
        &mut self,
        items: Vec<PopupMenuItem>,
        position: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = gpui::Focusable::focus_handle(self.input.read(cx), cx);
        let popup = Popup::open(
            previous,
            move |menu| items.into_iter().fold(menu, |menu, item| menu.item(item)),
            |dialog: &mut Self, cx| {
                dialog.menu = None;
                cx.notify();
            },
            window,
            cx,
        );
        self.menu_under_filter = position.is_none();
        self.menu = Some(match position {
            Some(position) => popup.at(position),
            None => popup,
        });
        cx.notify();
    }

    /// The same three actions as the keys and buttons.
    fn open_row_menu(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.history.select(index);
            cx.notify();
        });
        let dialog = cx.weak_entity();
        let item = |key: &'static str, act: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let dialog = dialog.clone();
            PopupMenuItem::new(crate::i18n::text(key)).on_click(move |_, window, cx| {
                dialog.update(cx, |dialog, cx| act(dialog, window, cx)).ok();
            })
        };
        let items = vec![
            item("history.open", Self::open_entry),
            item("common.copy", Self::copy_entry),
            item("common.delete", Self::remove_entry),
        ];
        let position = window.mouse_position();
        self.open_popup(items, Some(position), window, cx);
    }

    fn open_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let history = &self.state.read(cx).history;
        let current = history.connection().cloned();
        let choices: Vec<Option<SavedConnection>> = std::iter::once(None)
            .chain(history.connections().iter().cloned().map(Some))
            .collect();
        let dialog = cx.weak_entity();
        let items = choices
            .into_iter()
            .map(|choice| {
                let dialog = dialog.clone();
                let checked = choice == current;
                let name = filter_name(choice.as_ref());
                PopupMenuItem::new(name)
                    .checked(checked)
                    .on_click(move |_, _, cx| {
                        let choice = choice.clone();
                        dialog
                            .update(cx, |dialog, cx| {
                                dialog.send(|state| state.filter_history(choice), cx);
                            })
                            .ok();
                    })
            })
            .collect();
        self.open_popup(items, None, window, cx);
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let history = &self.state.read(cx).history;
        let filter = filter_name(history.connection());
        let off = !history.keeping();
        let button = crate::focus::button("history-filter", cx)
            .small()
            .outline()
            .dropdown_caret(true)
            .tooltip(crate::i18n::text("history.filter_tooltip"))
            .child(div().max_w(px(220.0)).truncate().child(filter))
            .on_click(cx.listener(|dialog, _, window, cx| dialog.open_filter(window, cx)));
        h_flex()
            .px_3()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.input)
                        .prefix(Icon::new(IconName::Search).text_color(cx.theme().muted_foreground))
                        .disabled(off)
                        .appearance(false),
                ),
            )
            .child(
                v_flex()
                    .child(toolbar::tagged("history-filter", button))
                    // @NOTE: its own box, so the menu starts below the button, not over it.
                    .child(div().children(self.menu_element(true, cx))),
            )
    }

    fn menu_element(&self, under_filter: bool, cx: &App) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let here = self.menu_under_filter == under_filter;
        here.then(|| menu.element(cx).into_any_element())
    }

    /// A line in place of the list, and what can be done about it.
    fn message(
        &self,
        text: String,
        action: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .px_6()
            .text_sm()
            .text_center()
            .text_color(cx.theme().muted_foreground)
            .child(
                div()
                    .debug_selector(|| "history-message".to_string())
                    .child(text),
            )
            .children(action)
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // @NOTE: a fixed height, so that the dialog does not jump while typing.
        let list_height = details::list_height(window);
        let height = list_height + details::DETAIL_HEIGHT;
        let content = self.state.read(cx).history.content();
        let message: (String, Option<AnyElement>) = match content {
            HistoryContent::Rows => {
                return v_flex()
                    .child(div().h(px(list_height)).child(List::new(&self.list).py_1()))
                    .child(self.detail(cx))
                    .into_any_element();
            }
            HistoryContent::Loading => (String::new(), None),
            HistoryContent::Empty => (tr!("history.empty"), None),
            HistoryContent::NoMatch => (tr!("history.no_match"), None),
            HistoryContent::Off => {
                let button = crate::focus::button("history-open-settings", cx)
                    .label(crate::i18n::text("history.open_settings"))
                    .small()
                    .outline()
                    .on_click(
                        cx.listener(|dialog, _, window, cx| dialog.open_settings(window, cx)),
                    );
                let button = toolbar::tagged("history-open-settings", button);
                (tr!("history.off"), Some(button.into_any_element()))
            }
            HistoryContent::Failed(error) => {
                let reason = crate::i18n::error_message(error);
                let button = crate::focus::button("history-retry", cx)
                    .label(crate::i18n::text("history.retry"))
                    .small()
                    .outline()
                    .on_click(cx.listener(|dialog, _, window, cx| {
                        dialog.send(UiState::search_history, cx);
                        dialog.focus_search(window, cx);
                    }));
                let button = toolbar::tagged("history-retry", button);
                (reason, Some(button.into_any_element()))
            }
        };
        div()
            .h(px(height))
            .child(self.message(message.0, message.1, cx))
            .into_any_element()
    }
}

/// Asks before every entry is deleted.
pub fn confirm_clearing(
    on_confirm: impl Fn(&mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    discard_alert::confirm(
        crate::i18n::text("history.clear_title"),
        tr!("history.clear_explanation"),
        crate::i18n::text("history.clear_ok"),
        on_confirm,
        window,
        cx,
    );
}

fn filter_name(connection: Option<&SavedConnection>) -> SharedString {
    match connection {
        Some(connection) => connection.name.clone().into(),
        None => crate::i18n::text("history.all_connections").into(),
    }
}

impl Render for HistoryDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.header(cx);
        let body = self.body(window, cx);
        let notices = self.notices(cx);
        let footer = self.footer(cx);
        div()
            .key_context(HISTORY_CONTEXT)
            .capture_action(cx.listener(|dialog, _: &MoveUp, window, cx| {
                dialog.move_highlight(-1, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|dialog, _: &MoveDown, window, cx| {
                dialog.move_highlight(1, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|dialog, _: &Enter, window, cx| {
                dialog.open_found(window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|dialog, _: &Escape, window, cx| {
                if dialog.input.read(cx).value().is_empty() {
                    cx.propagate();
                    return;
                }
                dialog
                    .input
                    .update(cx, |input, cx| input.set_value("", window, cx));
                // @NOTE: `set_value` emits no change.
                dialog.search_soon(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|dialog, _: &CopyHistoryEntry, window, cx| {
                dialog.copy_entry(window, cx);
            }))
            .on_action(cx.listener(|dialog, _: &RemoveHistoryEntry, window, cx| {
                dialog.remove_entry(window, cx);
            }))
            .child(header)
            .child(body)
            .children(notices)
            .child(footer)
            .children(self.menu_element(false, cx))
    }
}

#[cfg(feature = "scenarios")]
impl HistoryDialog {
    pub fn type_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value(text.to_string(), window, cx)
        });
        self.search_soon(window, cx);
    }

    pub fn show_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_filter(window, cx);
    }
}

#[cfg(test)]
impl HistoryDialog {
    pub fn search_text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub fn built_rows(&self, cx: &App) -> usize {
        self.list.read(cx).delegate().built.len()
    }
}
