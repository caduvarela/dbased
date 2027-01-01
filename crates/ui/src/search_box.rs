//! The search box (docs/PROJECT.md Part 14): commands, tabs, connections and database objects
//! in one dialog. It gathers what is searched from the state and draws what
//! `state::search` answers; it never asks the database anything while the user types.

use std::cell::Cell;

use gpui::{
    Action as _, AnyElement, App, AppContext as _, Context, Entity, HighlightStyle,
    InteractiveElement as _, IntoElement, Keystroke, MouseButton, MouseMoveEvent,
    ParentElement as _, Pixels, Point, Render, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledText, Subscription, WeakEntity, Window, div, px,
};
use gpui_base::actions::Cancel;
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, IndexPath, Sizable as _, WindowExt as _,
    button::ButtonVariants as _,
    command::{Command, CommandGroup, CommandItem, CommandState},
    h_flex,
    kbd::Kbd,
};
use gpui_kit_assets::IconName;

use crate::{
    actions::{InsertSelectedName, OpenSearch, SEARCH_CONTEXT},
    client::{self, CommandSink},
    environment,
    icons::with_hint,
    modal,
    registry::{self, ActionId, INSERT_NAME_KEYS},
    smooth_scroll::SmoothScroll,
    state::{
        COMMAND_PREFIX, CommandSource, RowKind, SearchResults, SearchRow, SearchSources,
        SearchStatus, SectionTitle, Target, UiState, format_count, search,
    },
    toolbar,
    workspace::Workspace,
};

const WIDTH: f32 = 600.0;
const LIST_HEIGHT: f32 = 380.0;

pub struct SearchBox {
    command: Entity<CommandState>,
    state: Entity<UiState>,
    sink: CommandSink,
    workspace: WeakEntity<Workspace>,
    commands: Vec<CommandSource>,
    sources: SearchSources,
    status: Option<SearchStatus>,
    query: String,
    results: SearchResults,
    /// The row the user moved to, kept while names arrive; `None` leaves the first one.
    moved_to: Option<Target>,
    restore_highlight: bool,
    /// Where the pointer was when the rows last changed under it; `None` once it moved.
    resting_pointer: Option<Point<Pixels>>,
    smooth_scroll: SmoothScroll,
    _observe_state: Subscription,
}

/// Opens the box with `text` typed. `commands` says which actions make sense right now.
pub fn open(
    state: Entity<UiState>,
    sink: CommandSink,
    workspace: WeakEntity<Workspace>,
    commands: Vec<CommandSource>,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SearchBox> {
    let command = cx.new(|cx| CommandState::new(window, cx));
    let text = text.to_string();
    let search_box = cx.new(|cx| {
        let observe_state = cx.observe_in(
            &state,
            window,
            |search_box: &mut SearchBox, _, window, cx| {
                search_box.load_names(false, cx);
                search_box.refresh(window, cx);
            },
        );
        let mut search_box = SearchBox {
            command: command.clone(),
            state,
            sink,
            workspace,
            commands,
            sources: SearchSources::default(),
            status: None,
            query: text.clone(),
            results: SearchResults::default(),
            moved_to: None,
            restore_highlight: false,
            resting_pointer: Some(window.mouse_position()),
            smooth_scroll: SmoothScroll::new(cx),
            _observe_state: observe_state,
        };
        search_box.load_names(true, cx);
        search_box.refresh(window, cx);
        search_box
    });
    command.update(cx, |command, cx| command.set_query(text, window, cx));
    let content = search_box.clone();
    let initial_focus = Cell::new(true);
    modal::open_instant(window, cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            command.update(cx, |command, cx| command.focus(window, cx));
        }
        shell
            .close_button(false)
            .p_0()
            .w(px(WIDTH))
            .child(content.clone())
    });
    search_box
}

impl SearchBox {
    fn load_names(&mut self, retry_failed: bool, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            let commands = state.load_all_object_names(retry_failed);
            if !commands.is_empty() {
                cx.notify();
            }
            commands
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    /// Searches again only when something that is searched or said about it changed.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let sources = state.search_sources(&self.commands);
        let status = state.search_status();
        if sources == self.sources && status == self.status {
            return;
        }
        let loading = matches!(status, Some(SearchStatus::Loading(_)));
        self.results = search(&sources, &self.query);
        self.sources = sources;
        self.status = status;
        self.restore_highlight = self.moved_to.is_some();
        self.command.update(cx, |command, cx| {
            if command.is_loading() != loading {
                command.set_loading(loading, window, cx);
            }
        });
        cx.notify();
    }

    fn query_changed(&mut self, query: &str, cx: &mut Context<Self>) {
        self.query = query.to_string();
        self.results = search(&self.sources, query);
        self.moved_to = None;
        cx.notify();
    }

    fn row(&self, path: IndexPath) -> Option<&SearchRow> {
        self.results.sections.get(path.section)?.rows.get(path.row)
    }

    fn path_of(&self, target: &Target) -> Option<IndexPath> {
        self.results
            .sections
            .iter()
            .enumerate()
            .find_map(|(section, shown)| {
                let row = shown.rows.iter().position(|row| row.target == *target)?;
                Some(IndexPath::new(row).section(section))
            })
    }

    /// The row Enter would act on.
    fn highlighted_target(&self) -> Option<&Target> {
        self.moved_to.as_ref().or_else(|| {
            let rows = self
                .results
                .sections
                .iter()
                .flat_map(|section| &section.rows);
            rows.into_iter()
                .find(|row| row.enabled)
                .map(|row| &row.target)
        })
    }

    /// Writes the highlighted name into the editor; the box stays when it cannot.
    fn insert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.highlighted_target().cloned() else {
            return;
        };
        if self.state.read(cx).insertion(&target).is_none() {
            return;
        }
        let workspace = self.workspace.clone();
        window.close_dialog(cx);
        workspace
            .update(cx, |workspace, cx| {
                workspace.insert_search_target(&target, window, cx);
            })
            .ok();
    }

    /// Runs the row's action once the box is closed, so that an action which moves the focus
    /// or opens a dialog wins.
    fn confirm(&mut self, path: IndexPath, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.row(path).map(|row| row.target.clone()) else {
            return;
        };
        let workspace = self.workspace.clone();
        window.close_dialog(cx);
        workspace
            .update(cx, |workspace, cx| {
                workspace.open_search_target(&target, window, cx);
            })
            .ok();
    }

    /// The list keeps its highlight by position; this puts it back on the row it was on.
    fn keep_highlight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.restore_highlight) {
            return;
        }
        let path = self
            .moved_to
            .as_ref()
            .and_then(|target| self.path_of(target));
        let Some(path) = path else {
            self.moved_to = None;
            return;
        };
        let command = self.command.clone();
        // @NOTE: deferred until the list has the new rows.
        window.defer(cx, move |window, cx| {
            command.update(cx, |command, cx| {
                command.set_selected_index(Some(path), window, cx);
            });
        });
    }

    fn footer(&self, cx: &App) -> Footer {
        let listing_commands = self.query.trim_start().starts_with(COMMAND_PREFIX);
        let status = self
            .status
            .as_ref()
            .filter(|_| !listing_commands)
            .map(status_text);
        let shown = self.results.shown();
        let count = (self.results.total > shown).then(|| {
            tr!(
                "search.count",
                shown = format_count(shown as u64),
                total = format_count(self.results.total as u64)
            )
        });
        let insertable = self
            .highlighted_target()
            .is_some_and(|target| self.state.read(cx).insertion(target).is_some());
        let hint = insertable
            .then(|| Keystroke::parse(INSERT_NAME_KEYS).ok())
            .flatten()
            .map(|keys| tr!("search.insert_hint", keys = Kbd::format(&keys)));
        Footer {
            status,
            hint,
            count,
        }
    }

    #[cfg(feature = "scenarios")]
    pub fn type_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let command = self.command.clone();
        let text = text.to_string();
        // @NOTE: deferred, because the query callback updates this box.
        window.defer(cx, move |window, cx| {
            command.update(cx, |command, cx| command.set_query(text, window, cx));
        });
    }

    #[cfg(test)]
    pub fn visible_titles(&self) -> Vec<String> {
        self.results.rows().map(|row| row.name.clone()).collect()
    }

    #[cfg(test)]
    pub fn visible_details(&self) -> Vec<String> {
        self.results.rows().map(|row| row.detail.clone()).collect()
    }

    #[cfg(test)]
    pub fn is_enabled(&self, id: ActionId) -> bool {
        self.commands
            .iter()
            .any(|command| command.id == id && command.enabled)
    }

    #[cfg(test)]
    pub fn footer_status(&self, cx: &App) -> Option<String> {
        self.footer(cx).status
    }

    #[cfg(test)]
    pub fn footer_hint(&self, cx: &App) -> Option<String> {
        self.footer(cx).hint
    }

    #[cfg(test)]
    pub fn highlighted(&self, cx: &App) -> Option<String> {
        let path = self.command.read(cx).selected_index()?;
        self.row(path).map(|row| row.name.clone())
    }
}

#[derive(Clone)]
struct Footer {
    status: Option<String>,
    hint: Option<String>,
    count: Option<String>,
}

impl Footer {
    fn is_empty(&self) -> bool {
        self.status.is_none() && self.hint.is_none() && self.count.is_none()
    }

    fn render(&self, cx: &App) -> AnyElement {
        if self.is_empty() {
            return div().into_any_element();
        }
        h_flex()
            .w_full()
            .px_3()
            .py_1p5()
            .gap_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .children(self.status.clone().map(SharedString::from)),
            )
            .children(self.hint.clone().map(SharedString::from))
            .children(self.count.clone().map(SharedString::from))
            .into_any_element()
    }
}

fn status_text(status: &SearchStatus) -> String {
    match status {
        SearchStatus::Loading(connection) => tr!("search.loading", connection = connection),
        SearchStatus::Failed {
            connection,
            message,
        } => tr!("search.failed", connection = connection, message = message),
        SearchStatus::Outdated {
            connection,
            message,
        } => tr!(
            "search.outdated",
            connection = connection,
            message = message
        ),
        SearchStatus::RoutinesFailed {
            connection,
            message,
        } => tr!(
            "search.routines_failed",
            connection = connection,
            message = message
        ),
        SearchStatus::Truncated(connection, limit) => tr!(
            "search.truncated",
            count = format_count(*limit),
            connection = connection
        ),
        SearchStatus::NotConnected(count) => tr_count!("search.not_connected", *count),
    }
}

fn section_label(title: SectionTitle) -> &'static str {
    crate::i18n::text(match title {
        SectionTitle::Recent => "search.recent",
        SectionTitle::OpenTabs => "search.open_tabs",
        SectionTitle::Connections => "search.connections",
        SectionTitle::Commands => "search.commands",
    })
}

/// The explorer's icon for the kind, and what hovering it says.
fn kind_mark(kind: RowKind) -> (IconName, &'static str) {
    use dbased_commands::ObjectKind;
    let (icon, key) = match kind {
        RowKind::Command => (IconName::Command, "search.kind_command"),
        RowKind::EditorTab => (IconName::FileCode, "search.kind_editor_tab"),
        RowKind::BrowseTab => (IconName::Table, "search.kind_browse_tab"),
        RowKind::Connection => (IconName::Database, "search.kind_connection"),
        RowKind::Schema => (IconName::Layers, "node.schema"),
        RowKind::Object(ObjectKind::Table) => (IconName::Table, "node.table"),
        RowKind::Object(ObjectKind::View) => (IconName::Eye, "node.view"),
        RowKind::Object(ObjectKind::Function) => (IconName::SquareFunction, "node.function"),
        RowKind::Object(ObjectKind::Procedure) => (IconName::SquareTerminal, "node.procedure"),
    };
    (icon, crate::i18n::text(key))
}

fn item(serial: usize, row: &SearchRow) -> CommandItem {
    let drawn = row.clone();
    let keystroke = match row.target {
        Target::Command(id) => registry::find(id).and_then(|spec| spec.keystroke()),
        _ => None,
    };
    CommandItem::new()
        .label(SharedString::from(row.name.clone()))
        .disabled(!row.enabled)
        .child(move |_, cx| {
            let (icon, hint) = kind_mark(drawn.kind);
            let muted = cx.theme().muted_foreground;
            let highlight = HighlightStyle {
                color: Some(cx.theme().link),
                font_weight: Some(gpui::FontWeight::BOLD),
                ..HighlightStyle::default()
            };
            let highlights = drawn
                .highlight
                .iter()
                .map(|range| (range.clone(), highlight));
            h_flex()
                .debug_selector(move || format!("search-row-{serial}"))
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(match drawn.connection {
                    Some(state) => environment::marked_icon(
                        "search-connection",
                        serial as u64,
                        drawn.environment.as_ref(),
                        state,
                        cx,
                    )
                    .into_any_element(),
                    None => with_hint(("search-kind", serial), hint, Icon::new(icon).small())
                        .flex_shrink_0()
                        .text_color(muted)
                        .role(Role::Image)
                        .aria_label(hint)
                        .into_any_element(),
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(StyledText::new(drawn.name.clone()).with_highlights(highlights)),
                )
                .children(drawn.environment.as_ref().map(|environment| {
                    environment::environment_name(environment, cx)
                        .debug_selector(|| "search-environment".to_string())
                }))
                .child(
                    div()
                        .max_w(px(WIDTH / 2.0))
                        .truncate()
                        .text_xs()
                        .text_color(muted)
                        .child(SharedString::from(drawn.detail.clone())),
                )
                .children(keystroke.clone().map(Kbd::new))
        })
}

impl Render for SearchBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_highlight(window, cx);
        let footer = self.footer(cx);
        let typed = self.query.clone();
        let on_query = cx.weak_entity();
        let on_select = cx.weak_entity();
        let on_confirm = cx.weak_entity();
        let mut command = Command::new(&self.command)
            .bordered(false)
            // @NOTE: the built-in filter only matches substrings, and the rows are ours.
            .filterable(false)
            // @NOTE: the wheel is eased as over the grids, which have no bounce.
            .scroll_bounce(false)
            .max_h(px(LIST_HEIGHT))
            .placeholder(crate::i18n::text("search.placeholder"))
            .on_query(move |query, window, cx| {
                on_query
                    .update(cx, |search_box, cx| {
                        search_box.resting_pointer = Some(window.mouse_position());
                        search_box.query_changed(query, cx);
                    })
                    .ok();
            })
            .on_select(move |path, _, cx| {
                on_select
                    .update(cx, |search_box, cx| {
                        search_box.moved_to = search_box.row(path).map(|row| row.target.clone());
                        cx.notify();
                    })
                    .ok();
            })
            .on_confirm(move |path, window, cx| {
                on_confirm
                    .update(cx, |search_box, cx| search_box.confirm(path, window, cx))
                    .ok();
            })
            .empty(move |_, _, cx| {
                div()
                    .py_6()
                    .px_3()
                    .w_full()
                    .text_center()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(SharedString::from(tr!("search.no_matches", text = typed)))
            })
            .footer(move |_, _, cx| footer.render(cx));
        let mut serial = 0;
        for section in &self.results.sections {
            let items: Vec<CommandItem> = section
                .rows
                .iter()
                .map(|row| {
                    serial += 1;
                    item(serial, row)
                })
                .collect();
            command = match section.title {
                Some(title) => {
                    command.group(CommandGroup::new().label(section_label(title)).items(items))
                }
                None => command.items(items),
            };
        }
        // @NOTE: a lone prefix was not typed by the user, so one Esc closes, as before.
        div()
            .key_context(SEARCH_CONTEXT)
            .on_action(
                cx.listener(|search_box, _: &InsertSelectedName, window, cx| {
                    search_box.insert(window, cx);
                }),
            )
            .capture_action(cx.listener(|search_box, _: &Cancel, window, cx| {
                if search_box.query.trim() == COMMAND_PREFIX.to_string() {
                    window.close_dialog(cx);
                    cx.stop_propagation();
                }
            }))
            .relative()
            .child(self.smooth_scroll.relay(cx.entity_id(), command))
            .children(
                self.resting_pointer
                    .map(|resting| resting_pointer_shield(resting, cx)),
            )
    }
}

/// Covers the rows until the pointer really moves.
// @NOTE: the list highlights the row that appears under a pointer at rest, and Enter would
// then open something the user did not choose.
fn resting_pointer_shield(resting: Point<Pixels>, cx: &mut Context<SearchBox>) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .block_mouse_except_scroll()
        .on_mouse_move(
            cx.listener(move |search_box, event: &MouseMoveEvent, _, cx| {
                if event.position != resting {
                    search_box.resting_pointer = None;
                    cx.notify();
                }
            }),
        )
}

/// The visible way into the box: it says what it does and by which keys.
pub fn entry_button(cx: &App) -> impl IntoElement {
    let spec = registry::find(ActionId::Search);
    let button = crate::focus::button("search-entry", cx)
        .small()
        .ghost()
        .icon(IconName::Search)
        .tooltip(registry::tooltip(ActionId::Search))
        .child(crate::i18n::text("search.entry"))
        .children(spec.and_then(|spec| spec.keystroke()).map(Kbd::new))
        .on_click(|_, window, cx| window.dispatch_action(OpenSearch.boxed_clone(), cx));
    // @NOTE: the editor keeps the keyboard, so that closing the box gives it back, and the
    // title bar under it takes no part.
    toolbar::tagged("search-entry", button)
        .flex_shrink_0()
        .px_1()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
}
