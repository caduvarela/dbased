use std::{cell::RefCell, collections::HashMap, rc::Rc};

use dbased_commands::{ConnectionId, ConnectionState, DatabaseKind, Environment, TableName};
use gpui::{
    Action as _, App, AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role, ScrollStrategy,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window,
    div, prelude::FluentBuilder as _, px,
};
use gpui_base::actions::{SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    list::ListItem,
    menu::{PopupMenu, PopupMenuItem},
    tree::{Tree, TreeEvent, TreeItem, TreeState, tree},
    v_flex,
};
use gpui_kit_assets::IconName;

use crate::{
    actions::{EXPLORER_CONTEXT, OpenSelectedTable, RefreshMetadata},
    client::{self, CommandSink},
    environment,
    icons::with_hint,
    menus::{self, EntryState},
    registry::{self, ActionId},
    smooth_scroll::{Scrolled, SmoothScroll},
    state::{ExplorerNode, NodeActivity, NodeKey, NodeKind, UiState, kind_label},
    toolbar,
};

/// What the row renderer needs to know about a tree item, by item id.
#[derive(Clone)]
struct RowInfo {
    key: Option<NodeKey>,
    icon: Option<IconName>,
    /// What the icon stands for, shown on hover.
    hint: SharedString,
    detail: Option<String>,
    badge: Option<&'static str>,
    /// Only on a connection's own row.
    environment: Option<Environment>,
    muted: bool,
    online: bool,
    activity: NodeActivity,
}

/// What the user asked of a connection; the workspace carries it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplorerEvent {
    NewConnection,
    Connect(ConnectionId),
    Disconnect(ConnectionId),
    NewTab(ConnectionId),
}

const UNENCRYPTED: &str = "unencrypted";
const NAME_BESIDE_BADGE_WIDTH: f32 = 130.0;

type RowTable = Rc<RefCell<HashMap<SharedString, RowInfo>>>;

/// Connection and schema tree (docs/PROJECT.md 4.1): children load when a node expands.
pub struct ExplorerPanel {
    state: Entity<UiState>,
    sink: CommandSink,
    tree: Entity<TreeState>,
    keys: HashMap<SharedString, NodeKey>,
    /// The connection each row sits under, including the rows that cannot be expanded.
    owners: HashMap<SharedString, ConnectionId>,
    rows: RowTable,
    focus_handle: FocusHandle,
    smooth_scroll: SmoothScroll,
    _observe_state: Subscription,
    _observe_tree: Subscription,
    _observe_selection: Subscription,
}

impl ExplorerPanel {
    pub fn new(state: Entity<UiState>, sink: CommandSink, cx: &mut Context<Self>) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        let observe_state = cx.observe(&state, |panel, _, cx| panel.rebuild(cx));
        let observe_tree = cx.subscribe(&tree, |panel, _, event: &TreeEvent, cx| {
            panel.on_tree_event(event, cx);
        });
        // @NOTE: selecting a row only notifies the tree, and the toolbar follows the selection.
        let observe_selection = cx.observe(&tree, |_, _, cx| cx.notify());
        let mut panel = Self {
            state,
            sink,
            tree,
            keys: HashMap::new(),
            owners: HashMap::new(),
            rows: Rc::new(RefCell::new(HashMap::new())),
            focus_handle: cx.focus_handle(),
            smooth_scroll: SmoothScroll::new(cx),
            _observe_state: observe_state,
            _observe_tree: observe_tree,
            _observe_selection: observe_selection,
        };
        panel.rebuild(cx);
        panel
    }

    /// Labels of the rows currently in the tree, in display order.
    #[cfg(test)]
    pub fn visible_labels(&self, cx: &App) -> Vec<String> {
        let tree = self.tree.read(cx);
        (0..)
            .map_while(|index| tree.entry(index))
            .map(|entry| entry.item().label.to_string())
            .collect()
    }

    /// The detail and badge drawn next to the row labelled `label`.
    #[cfg(test)]
    pub fn annotations(&self, label: &str, cx: &App) -> Option<(Option<String>, Option<&str>)> {
        let tree = self.tree.read(cx);
        let id = (0..)
            .map_while(|index| tree.entry(index))
            .find(|entry| entry.item().label.as_ref() == label)
            .map(|entry| entry.item().id.clone())?;
        let rows = self.rows.borrow();
        let info = rows.get(&id)?;
        Some((info.detail.clone(), info.badge))
    }

    #[cfg(any(test, feature = "scenarios"))]
    pub fn tree(&self) -> &Entity<TreeState> {
        &self.tree
    }

    pub fn focus_tree(&self, window: &mut Window, cx: &mut App) {
        self.tree.update(cx, |tree, cx| tree.focus(window, cx));
    }

    /// Selects the row with this tree id, scrolls to it and takes the keyboard.
    pub fn select_row(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = SharedString::from(id.to_string());
        self.tree.update(cx, |tree, cx| {
            let Some(index) = tree.index_of(&id) else {
                return;
            };
            tree.set_selected_index(Some(index), cx);
            tree.scroll_to_item(index, ScrollStrategy::Center);
            tree.focus(window, cx);
        });
    }

    /// Whatever the user does in the tree wins over a reveal still loading.
    fn end_reveal(&mut self, cx: &mut Context<Self>) {
        if self.state.read(cx).explorer.is_revealing() {
            self.state
                .update(cx, |state, _| state.explorer.end_reveal());
        }
    }

    /// The connection the selected row belongs to.
    pub fn selected_connection(&self, cx: &App) -> Option<ConnectionId> {
        let item = self.tree.read(cx).selected_item()?;
        self.owners.get(&item.id).copied()
    }

    /// What connect, disconnect, edit and delete act on: the selected row's connection,
    /// else the one of the tab on screen.
    pub fn connection_target(&self, cx: &App) -> Option<ConnectionId> {
        self.selected_connection(cx)
            .or_else(|| self.state.read(cx).active_connection())
    }

    /// The table or view the selected row stands for.
    pub fn selected_table(&self, cx: &App) -> Option<(ConnectionId, TableName)> {
        let item = self.tree.read(cx).selected_item()?;
        let NodeKey::Table {
            connection,
            schema,
            name,
        } = self.keys.get(&item.id)?
        else {
            return None;
        };
        let table = TableName {
            schema: schema.clone(),
            name: name.clone(),
        };
        Some((*connection, table))
    }

    fn emit_for_selection(
        &mut self,
        event: impl Fn(ConnectionId) -> ExplorerEvent,
        cx: &mut Context<Self>,
    ) {
        if let Some(connection) = self.connection_target(cx) {
            cx.emit(event(connection));
        }
    }

    /// The panel's name and what is done to connections most; the rest is on right-click.
    fn render_header(&self, cx: &mut Context<Self>) -> gpui::Div {
        let target = self.connection_target(cx);
        let state = self.state.read(cx).connections.state_of(target);
        let connected = state == Some(ConnectionState::Connected);
        let has_target = state.is_some();
        let refreshable = connected
            || self
                .state
                .read(cx)
                .default_connection()
                .and_then(|id| self.state.read(cx).connections.state_of(Some(id)))
                == Some(ConnectionState::Connected);
        let connection_toggle = if connected {
            toolbar::icon_button(
                "disconnect-connection",
                IconName::Unplug,
                ActionId::Disconnect,
            )
            .on_click(cx.listener(|panel, _, _, cx| {
                panel.emit_for_selection(ExplorerEvent::Disconnect, cx);
            }))
        } else {
            toolbar::icon_button("connect-connection", IconName::Plug, ActionId::Connect).on_click(
                cx.listener(|panel, _, _, cx| {
                    panel.emit_for_selection(ExplorerEvent::Connect, cx);
                }),
            )
        };
        toolbar::bar(cx)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_1()
                    .truncate()
                    .text_sm()
                    .font_semibold()
                    .child(crate::i18n::text("explorer.title")),
            )
            .child(
                toolbar::icon_button("new-connection", IconName::Plus, ActionId::NewConnection)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ExplorerEvent::NewConnection))),
            )
            .child(toolbar::tagged(
                "connection-toggle",
                connection_toggle.disabled(!has_target),
            ))
            .child(
                toolbar::icon_button(
                    "refresh-metadata",
                    IconName::RefreshCw,
                    ActionId::RefreshMetadata,
                )
                .disabled(!refreshable)
                .on_click(|_, window, cx| {
                    window.dispatch_action(RefreshMetadata.boxed_clone(), cx);
                }),
            )
    }

    /// The tree with its right-click menu.
    fn render_tree(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let menu_rows = self.rows.clone();
        let menu_state = self.state.clone();
        let menu_tree = self.tree.clone();
        let menu_focus = self.focus_handle.clone();
        let panel = cx.weak_entity();
        let scrolled = Scrolled {
            vertical: Rc::new(self.tree.read(cx).scroll_handle().clone()),
            horizontal: None,
        };
        let rows_tree =
            self.tree_element(cx)
                .context_menu(move |index, entry, menu, window, cx| {
                    let key = menu_rows
                        .borrow()
                        .get(&entry.item().id)
                        .and_then(|row| row.key.clone());
                    let Some(key) = key else {
                        return menu;
                    };
                    // @NOTE: a right click does not select, and the actions work on the
                    // selection. Deferred, because the tree is borrowed while it builds.
                    let tree = menu_tree.clone();
                    window.defer(cx, move |_, cx| {
                        tree.update(cx, |tree, cx| tree.set_selected_index(Some(index), cx));
                    });
                    let connection = key.connection();
                    let state = menu_state.read(cx).connections.state_of(Some(connection));
                    let target = RowMenu {
                        connection,
                        connected: state == Some(ConnectionState::Connected),
                        disconnected: state == Some(ConnectionState::Disconnected),
                        focus: menu_focus.clone(),
                        panel: panel.clone(),
                    };
                    target.build(menu, &key)
                });
        self.smooth_scroll
            .wrap(scrolled, self.tree.entity_id(), rows_tree)
            .into_any_element()
    }

    fn tree_element(&self, cx: &App) -> Tree {
        let rows = self.rows.clone();
        let success = cx.theme().success;
        let muted_foreground = cx.theme().muted_foreground;
        let foreground = cx.theme().foreground;
        let warning = cx.theme().warning;
        tree(&self.tree, move |index, entry, selected, _window, cx| {
            let info = rows.borrow().get(&entry.item().id).cloned();
            let info = info.unwrap_or(RowInfo {
                key: None,
                icon: None,
                hint: SharedString::default(),
                detail: None,
                badge: None,
                environment: None,
                muted: true,
                online: false,
                activity: NodeActivity::Idle,
            });
            let icon_color = if info.online {
                success
            } else {
                muted_foreground
            };
            let label_color = if info.muted {
                muted_foreground
            } else {
                foreground
            };
            let mut line = h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(chevron(
                    entry.is_folder(),
                    entry.is_expanded(),
                    muted_foreground,
                ))
                .children(
                    info.icon
                        .map(|icon| node_icon(index, icon, icon_color, info.hint)),
                )
                .child(
                    div()
                        .truncate()
                        .text_color(label_color)
                        // @NOTE: beside a badge the engine gives way first, not the name.
                        .map(|name| match info.environment {
                            Some(_) => name.flex_shrink_0().max_w(px(NAME_BESIDE_BADGE_WIDTH)),
                            None => name.min_w_0(),
                        })
                        .child(SharedString::from(entry.item().label.to_string())),
                );
            if let Some(environment) = &info.environment {
                line = line.child(
                    environment::environment_badge(environment, cx)
                        .debug_selector(move || format!("explorer-environment-{index}"))
                        .text_xs(),
                );
            }
            if let Some(detail) = info.detail {
                line = line.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(muted_foreground)
                        .child(SharedString::from(detail)),
                );
            }
            match info.activity {
                NodeActivity::Idle => {}
                NodeActivity::Refreshing => {
                    line = line.child(
                        div()
                            .text_xs()
                            .text_color(muted_foreground)
                            .child(crate::i18n::text("explorer.refreshing")),
                    );
                }
                NodeActivity::RefreshFailed => {
                    line = line.child(
                        div()
                            .text_xs()
                            .text_color(warning)
                            .child(crate::i18n::text("explorer.outdated")),
                    );
                }
            }
            match info.badge {
                Some(UNENCRYPTED) => {
                    line = line
                        .child(div().flex_1())
                        .child(unencrypted_mark(index, warning));
                }
                Some(badge) => {
                    line = line
                        .child(div().flex_1())
                        .child(read_only_badge(index, badge, warning));
                }
                None => {}
            }
            let line = div()
                .debug_selector(move || format!("explorer-row-{index}"))
                .child(line);
            ListItem::new(index)
                .selected(selected)
                .on_click(|event, window, cx| {
                    if event.click_count() != 2 {
                        return;
                    }
                    // @NOTE: deferred so the tree selects the row first.
                    window.defer(cx, |window, cx| {
                        window.dispatch_action(OpenSelectedTable.boxed_clone(), cx);
                    });
                })
                .pl(px(4.0 + 16.0 * entry.depth() as f32))
                .py_0p5()
                .child(line)
        })
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let nodes = {
            let state = self.state.read(cx);
            state.explorer.nodes(&state.connections)
        };
        self.keys.clear();
        self.owners.clear();
        self.rows.borrow_mut().clear();
        let items: Vec<TreeItem> = nodes
            .iter()
            .map(|node| self.tree_item(node, None))
            .collect();
        self.mark_environments(cx);
        let selected = self
            .tree
            .read(cx)
            .selected_item()
            .map(|item| item.id.clone());
        self.tree.update(cx, |tree, cx| {
            tree.set_items(items, cx);
            if let Some(id) = selected
                && let Some(index) = tree.index_of(&id)
            {
                tree.set_selected_index(Some(index), cx);
            }
        });
        cx.notify();
    }

    fn mark_environments(&self, cx: &App) {
        let connections = &self.state.read(cx).connections;
        let mut rows = self.rows.borrow_mut();
        for (id, key) in &self.keys {
            let NodeKey::Connection(connection) = key else {
                continue;
            };
            let (Some(row), Some(known)) = (rows.get_mut(id), connections.get(*connection)) else {
                continue;
            };
            row.environment = known.settings.environment.clone();
            // @NOTE: a server row has no room for both the badge and the engine, which the
            // icon's tooltip also tells; a file row keeps the file's name.
            if row.environment.is_some() && known.settings.kind() != DatabaseKind::Sqlite {
                row.detail = None;
            }
        }
    }

    fn tree_item(&mut self, node: &ExplorerNode, parent: Option<ConnectionId>) -> TreeItem {
        let id = SharedString::from(node.id.clone());
        if let Some(key) = &node.key {
            self.keys.insert(id.clone(), key.clone());
        }
        let owner = node.key.as_ref().map(NodeKey::connection).or(parent);
        if let Some(owner) = owner {
            self.owners.insert(id.clone(), owner);
        }
        self.rows.borrow_mut().insert(id.clone(), row_info(node));
        let children: Vec<TreeItem> = node
            .children
            .iter()
            .map(|child| self.tree_item(child, owner))
            .collect();
        TreeItem::new(id, node.label.clone())
            .expanded(node.expanded)
            .children(children)
    }

    fn on_tree_event(&mut self, event: &TreeEvent, cx: &mut Context<Self>) {
        let (id, expand) = match event {
            TreeEvent::Expanded(id) => (id, true),
            TreeEvent::Collapsed(id) => (id, false),
        };
        let Some(key) = self.keys.get(id).cloned() else {
            return;
        };
        // @NOTE: toggling only when the model disagrees keeps the two views from drifting.
        if self.state.read(cx).explorer.is_expanded(&key) == expand {
            return;
        }
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.toggle_node(&key)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }
}

/// The right-click menu of one row.
struct RowMenu {
    connection: ConnectionId,
    connected: bool,
    disconnected: bool,
    focus: FocusHandle,
    panel: WeakEntity<ExplorerPanel>,
}

impl RowMenu {
    fn build(&self, menu: PopupMenu, key: &NodeKey) -> PopupMenu {
        let menu = match key {
            NodeKey::Connection(_) => self.connection_entries(menu),
            NodeKey::Table { .. } => self
                .entry(menu, ActionId::OpenTable, self.connected)
                .separator(),
            _ => menu,
        };
        self.entry(menu, ActionId::RefreshMetadata, self.connected)
    }

    fn connection_entries(&self, menu: PopupMenu) -> PopupMenu {
        let panel = self.panel.clone();
        let connection = self.connection;
        let new_tab = PopupMenuItem::new(crate::i18n::text("explorer.new_query_tab")).on_click(
            move |_, _, cx| {
                panel
                    .update(cx, |_, cx| cx.emit(ExplorerEvent::NewTab(connection)))
                    .ok();
            },
        );
        let toggle = if self.disconnected {
            ActionId::Connect
        } else {
            ActionId::Disconnect
        };
        let menu = menu.item(new_tab).separator();
        let menu = self.entry(menu, toggle, true);
        let menu = self.entry(menu, ActionId::EditConnection, true);
        self.entry(menu, ActionId::DeleteConnection, true)
            .separator()
    }

    fn entry(&self, menu: PopupMenu, id: ActionId, enabled: bool) -> PopupMenu {
        menus::entry(menu, EntryState::new(id, enabled), &self.focus)
    }
}

/// The slot before a row's icon; empty on rows that cannot be opened, so icons line up.
fn chevron(expandable: bool, expanded: bool, color: Hsla) -> Div {
    let icon = if expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    div()
        .w(px(14.0))
        .flex_shrink_0()
        .children(expandable.then(|| Icon::new(icon).small().text_color(color)))
}

fn node_icon(
    row_index: usize,
    icon: IconName,
    color: Hsla,
    hint: SharedString,
) -> impl IntoElement {
    with_hint(
        ("node-icon", row_index),
        hint.clone(),
        Icon::new(icon).small().text_color(color),
    )
    .debug_selector(move || format!("node-icon-{row_index}"))
    .flex_shrink_0()
    .role(Role::Image)
    .aria_label(hint)
}

fn unencrypted_mark(row_index: usize, color: Hsla) -> impl IntoElement {
    with_hint(
        ("unencrypted", row_index),
        crate::i18n::text("explorer.unencrypted"),
        Icon::new(IconName::LockOpen).small().text_color(color),
    )
    .flex_shrink_0()
    .role(Role::Image)
    .aria_label(crate::i18n::text("explorer.unencrypted"))
}

fn read_only_badge(row_index: usize, badge: &'static str, color: Hsla) -> impl IntoElement {
    let label = div()
        .px_1()
        .rounded_sm()
        .border_1()
        .border_color(color)
        .text_xs()
        .text_color(color)
        .child(badge);
    with_hint(
        ("read-only", row_index),
        crate::i18n::text("explorer.read_only"),
        label,
    )
    .flex_shrink_0()
}

fn row_info(node: &ExplorerNode) -> RowInfo {
    let icon = match &node.kind {
        NodeKind::Connection { .. } => Some(IconName::Database),
        NodeKind::Schema => Some(IconName::Layers),
        NodeKind::Table => Some(IconName::Table),
        NodeKind::View => Some(IconName::Eye),
        NodeKind::RoutineGroup => Some(IconName::Folder),
        NodeKind::Function => Some(IconName::SquareFunction),
        NodeKind::Procedure => Some(IconName::SquareTerminal),
        NodeKind::Column { .. } => Some(IconName::Columns3),
        NodeKind::Placeholder => None,
    };
    let muted = node.kind == NodeKind::Placeholder;
    let online = matches!(
        node.kind,
        NodeKind::Connection {
            state: ConnectionState::Connected,
            ..
        }
    );
    let detail = match &node.kind {
        NodeKind::Connection { database, .. } => {
            Some(connection_detail(*database, node.detail.as_deref()))
        }
        _ => node.detail.clone(),
    };
    let badge = match node.kind {
        NodeKind::Connection {
            unencrypted: true, ..
        } => Some(UNENCRYPTED),
        NodeKind::Connection {
            read_only: true, ..
        } => Some(crate::i18n::text("explorer.read_only_badge")),
        _ => None,
    };
    RowInfo {
        key: node.key.clone(),
        icon,
        hint: node.description().unwrap_or_default().into(),
        detail,
        badge,
        environment: None,
        muted,
        online,
        activity: node.activity,
    }
}

/// The driver, plus the file name when the connection is a file.
fn connection_detail(database: DatabaseKind, endpoint: Option<&str>) -> String {
    let driver = kind_label(database);
    match endpoint {
        Some(file_name) if database == DatabaseKind::Sqlite => format!("{driver} · {file_name}"),
        _ => driver.to_string(),
    }
}

impl EventEmitter<ExplorerEvent> for ExplorerPanel {}

impl Focusable for ExplorerPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ExplorerPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted_foreground = cx.theme().muted_foreground;
        let body = if self.state.read(cx).connections.is_empty() {
            v_flex()
                .p_3()
                .gap_2()
                .items_start()
                .text_sm()
                .text_color(muted_foreground)
                .child(crate::i18n::text("explorer.empty"))
                .child(
                    Button::new("first-connection")
                        .icon(IconName::Plus)
                        .label(crate::i18n::text("explorer.new_connection"))
                        .small()
                        .primary()
                        .tooltip(registry::tooltip(ActionId::NewConnection))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(ExplorerEvent::NewConnection);
                        })),
                )
                .into_any_element()
        } else {
            self.render_tree(cx)
        };
        let header = self.render_header(cx);
        v_flex()
            .size_full()
            .key_context(EXPLORER_CONTEXT)
            .track_focus(&self.focus_handle)
            .capture_any_mouse_down(cx.listener(|panel, _, _, cx| panel.end_reveal(cx)))
            .capture_key_down(cx.listener(|panel, _, _, cx| panel.end_reveal(cx)))
            .capture_action(cx.listener(|panel, _: &SelectUp, _, cx| panel.end_reveal(cx)))
            .capture_action(cx.listener(|panel, _: &SelectDown, _, cx| panel.end_reveal(cx)))
            .capture_action(cx.listener(|panel, _: &SelectLeft, _, cx| panel.end_reveal(cx)))
            .capture_action(cx.listener(|panel, _: &SelectRight, _, cx| panel.end_reveal(cx)))
            .bg(cx.theme().sidebar)
            .child(header)
            .child(div().flex_1().min_h_0().child(body))
    }
}
