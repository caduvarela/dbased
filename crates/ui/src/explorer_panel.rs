use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use dbased_commands::{Command, ConnectionId, ConnectionState, DatabaseKind, FolderId, TableName};
use gpui::{
    Action as _, AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollStrategy,
    SharedString, Styled as _, Subscription, WeakEntity, Window, div,
};
use gpui_base::actions::{SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
    button::ButtonVariants as _,
    menu::ContextMenuExt as _,
    tree::{TreeEvent, TreeItem, TreeState},
    v_flex,
};
use gpui_kit_assets::IconName;

use crate::{
    actions::{EXPLORER_CONTEXT, RefreshMetadata},
    client::{self, CommandSink},
    menus::{self, EntryState},
    popup,
    registry::{self, ActionId},
    smooth_scroll::{Scrolled, SmoothScroll},
    state::{ExplorerItem, ExplorerNode, NodeKey, NodeKind, SourceObject, UiState},
    toolbar,
};

mod clicks;
mod dragging;
mod drawing;
mod menu;
mod pinned;
mod row;

use dragging::{DraggedConnection, RowDrop};
use menu::{RowMenu, folder_menu};
use row::{RowInfo, row_info};

/// What the user asked of a connection; the workspace carries it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplorerEvent {
    NewConnection,
    Connect(ConnectionId),
    Disconnect(ConnectionId),
    NewTab(ConnectionId),
}

type RowTable = Rc<RefCell<HashMap<SharedString, RowInfo>>>;

/// Connection and schema tree (docs/PROJECT.md 4.1): children load when a node expands.
pub struct ExplorerPanel {
    state: Entity<UiState>,
    sink: CommandSink,
    tree: Entity<TreeState>,
    keys: HashMap<SharedString, NodeKey>,
    /// The connection each row sits under, including the rows that cannot be expanded.
    owners: HashMap<SharedString, ConnectionId>,
    /// The rows that open a DDL tab: functions, procedures and the objects of the groups.
    sources: HashMap<SharedString, SourceObject>,
    /// The rows that are folders of connections.
    folders: HashMap<SharedString, FolderId>,
    rows: RowTable,
    /// The shape of the tree, for the pinned path.
    outline: Rc<RefCell<Vec<pinned::Outlined>>>,
    /// The selected row when it was last looked at.
    seen_selection: Option<usize>,
    /// A right click may have left its row outlined.
    menu_opened: Rc<Cell<bool>>,
    /// What the tree was last built from: the models' revisions and the language.
    built_from: Option<(u64, u64, String)>,
    focus_handle: FocusHandle,
    smooth_scroll: SmoothScroll,
    weak_panel: WeakEntity<ExplorerPanel>,
    _observe_state: Subscription,
    _observe_tree: Subscription,
    _observe_selection: Subscription,
    _observe_escape: Subscription,
}

impl ExplorerPanel {
    pub fn new(state: Entity<UiState>, sink: CommandSink, cx: &mut Context<Self>) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        let observe_state = cx.observe(&state, |panel, _, cx| panel.rebuild(cx));
        let observe_tree = cx.subscribe(&tree, |panel, _, event: &TreeEvent, cx| {
            panel.on_tree_event(event, cx);
        });
        // @NOTE: selecting a row only notifies the tree, and the toolbar follows the selection.
        let observe_selection = cx.observe(&tree, |panel, _, cx| {
            panel.reveal_selection(cx);
            cx.notify();
        });
        // @NOTE: the focus may be anywhere while the pointer drags.
        let observe_escape = cx.intercept_keystrokes(|event, window, cx| {
            if event.keystroke.key == "escape" && cx.has_active_drag() {
                cx.stop_active_drag(window);
                cx.stop_propagation();
            }
        });
        let mut panel = Self {
            state,
            sink,
            tree,
            keys: HashMap::new(),
            owners: HashMap::new(),
            sources: HashMap::new(),
            folders: HashMap::new(),
            rows: Rc::new(RefCell::new(HashMap::new())),
            outline: Rc::default(),
            seen_selection: None,
            menu_opened: Rc::default(),
            built_from: None,
            focus_handle: cx.focus_handle(),
            smooth_scroll: SmoothScroll::new(cx),
            weak_panel: cx.weak_entity(),
            _observe_state: observe_state,
            _observe_tree: observe_tree,
            _observe_selection: observe_selection,
            _observe_escape: observe_escape,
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
        let read_only = || crate::i18n::text("explorer.read_only_badge");
        let badge = match (info.unencrypted, info.read_only) {
            (true, _) => Some("unencrypted"),
            (false, true) => Some(read_only()),
            (false, false) => None,
        };
        Some((info.detail.clone(), badge))
    }

    #[cfg(any(test, feature = "scenarios"))]
    pub fn tree(&self) -> &Entity<TreeState> {
        &self.tree
    }

    /// Scrolls until the row of this node is the first one on screen.
    #[cfg(feature = "perf")]
    pub fn scroll_to_row(&mut self, key: &NodeKey, cx: &mut Context<Self>) {
        let id = SharedString::from(key.tree_id());
        self.tree.update(cx, |tree, cx| {
            if let Some(index) = tree.index_of(&id) {
                tree.scroll_to_item(index, ScrollStrategy::Top);
                cx.notify();
            }
        });
    }

    pub fn focus_tree(&self, window: &mut Window, cx: &mut App) {
        self.tree.update(cx, |tree, cx| tree.focus(window, cx));
    }

    /// Selects the row with this tree id, scrolls to it and takes the keyboard.
    pub fn select_row(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = SharedString::from(id.to_string());
        let tree = self.tree.clone();
        tree.update(cx, |tree, cx| {
            let Some(index) = tree.index_of(&id) else {
                return;
            };
            self.seen_selection = Some(index);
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

    /// The folder the selected row is.
    pub fn selected_folder(&self, cx: &App) -> Option<FolderId> {
        let item = self.tree.read(cx).selected_item()?;
        self.folders.get(&item.id).copied()
    }

    /// The selected row, where the user chooses its place.
    pub fn selected_item(&self, cx: &App) -> Option<ExplorerItem> {
        if let Some(folder) = self.selected_folder(cx) {
            return Some(ExplorerItem::Folder(folder));
        }
        let item = self.tree.read(cx).selected_item()?;
        match self.keys.get(&item.id)? {
            NodeKey::Connection(connection) => Some(ExplorerItem::Connection(*connection)),
            _ => None,
        }
    }

    /// What connect, disconnect, edit and delete act on: the selected row's connection,
    /// else the one of the tab on screen. A selected folder is no connection.
    pub fn connection_target(&self, cx: &App) -> Option<ConnectionId> {
        if self.selected_folder(cx).is_some() {
            return None;
        }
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

    /// The object with a DDL tab the selected row stands for.
    pub fn selected_source(&self, cx: &App) -> Option<(ConnectionId, SourceObject)> {
        let item = self.tree.read(cx).selected_item()?;
        let source = self.sources.get(&item.id)?;
        let connection = self.owners.get(&item.id)?;
        Some((*connection, source.clone()))
    }

    /// Changes the state and sends what it asks for.
    fn send(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut UiState) -> Vec<Command>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            change(state)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    fn move_connection(
        &mut self,
        id: ConnectionId,
        folder: Option<FolderId>,
        before: Option<ConnectionId>,
        cx: &mut Context<Self>,
    ) {
        self.send(cx, |state| state.move_connection(id, folder, before));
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
                cx,
            )
            .on_click(cx.listener(|panel, _, _, cx| {
                panel.emit_for_selection(ExplorerEvent::Disconnect, cx);
            }))
        } else {
            toolbar::icon_button("connect-connection", IconName::Plug, ActionId::Connect, cx)
                .on_click(cx.listener(|panel, _, _, cx| {
                    panel.emit_for_selection(ExplorerEvent::Connect, cx);
                }))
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
                toolbar::icon_button(
                    "new-connection",
                    IconName::Plus,
                    ActionId::NewConnection,
                    cx,
                )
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
                    cx,
                )
                .disabled(!refreshable)
                .on_click(|_, window, cx| {
                    window.dispatch_action(RefreshMetadata.boxed_clone(), cx);
                }),
            )
    }

    /// The tree with its right-click menu.
    fn render_tree(&self, cx: &mut Context<Self>) -> AnyElement {
        let menu_rows = self.rows.clone();
        let menu_state = self.state.clone();
        let menu_tree = self.tree.clone();
        let menu_focus = self.focus_handle.clone();
        let panel = cx.weak_entity();
        let menu_opened = self.menu_opened.clone();
        let scrolled = Scrolled {
            vertical: Rc::new(self.tree.read(cx).scroll_handle().clone()),
            horizontal: None,
        };
        let rows_tree =
            self.tree_element(cx)
                .context_menu(move |index, entry, menu, window, cx| {
                    let menu = popup::fit(menu, window);
                    let row = menu_rows.borrow().get(&entry.item().id).cloned();
                    let Some(row) = row else {
                        return menu;
                    };
                    let folder = match row.drop {
                        RowDrop::Folder(folder) => Some(folder),
                        RowDrop::Connection(_) | RowDrop::IntoFolder(_) | RowDrop::Nothing => None,
                    };
                    if row.key.is_none() && folder.is_none() && row.source.is_none() {
                        return menu;
                    }
                    // @NOTE: a right click does not select, and the actions work on the
                    // selection. Deferred, because the tree is borrowed while it builds.
                    menu_opened.set(true);
                    let tree = menu_tree.clone();
                    window.defer(cx, move |_, cx| {
                        tree.update(cx, |tree, cx| tree.set_selected_index(Some(index), cx));
                    });
                    if let Some((connection, source)) = row.source {
                        let state = menu_state.read(cx).connections.state_of(Some(connection));
                        let target = RowMenu {
                            connection,
                            connected: state == Some(ConnectionState::Connected),
                            disconnected: state == Some(ConnectionState::Disconnected),
                            focus: menu_focus.clone(),
                            panel: panel.clone(),
                        };
                        return target.build_for_source(menu, &source);
                    }
                    let Some(key) = row.key else {
                        let folder = folder.map(|folder| (folder, menu_state.read(cx)));
                        return match folder {
                            Some((folder, state)) => folder_menu(menu, folder, state, &menu_focus),
                            None => menu,
                        };
                    };
                    let connection = key.connection();
                    let state = menu_state.read(cx).connections.state_of(Some(connection));
                    let target = RowMenu {
                        connection,
                        connected: state == Some(ConnectionState::Connected),
                        disconnected: state == Some(ConnectionState::Disconnected),
                        focus: menu_focus.clone(),
                        panel: panel.clone(),
                    };
                    target.build(menu, &key, menu_state.read(cx))
                });
        let wrapped = self
            .smooth_scroll
            .wrap(scrolled, self.tree.entity_id(), rows_tree);
        div()
            .relative()
            .size_full()
            .child(wrapped)
            .child(self.pinned_path(cx))
            .into_any_element()
    }

    /// Follows a change of the state: the toolbar every time, the tree only when what it
    /// shows changed, since building it costs time in proportion to every row.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let source = {
            let state = self.state.read(cx);
            let language = rust_i18n::locale().to_string();
            (
                state.connections.revision(),
                state.explorer.revision(),
                language,
            )
        };
        if self.built_from.as_ref() == Some(&source) {
            return;
        }
        self.built_from = Some(source);
        let nodes = {
            let state = self.state.read(cx);
            state.explorer.nodes(&state.connections)
        };
        self.keys.clear();
        self.owners.clear();
        self.sources.clear();
        self.folders.clear();
        self.rows.borrow_mut().clear();
        let items: Vec<TreeItem> = nodes
            .iter()
            .map(|node| self.tree_item(node, None, None))
            .collect();
        self.mark_environments(cx);
        let selected = self
            .tree
            .read(cx)
            .selected_item()
            .map(|item| item.id.clone());
        self.seen_selection = self.tree.update(cx, |tree, cx| {
            tree.set_items(items, cx);
            if let Some(id) = selected
                && let Some(index) = tree.index_of(&id)
            {
                tree.set_selected_index(Some(index), cx);
            }
            tree.selected_index()
        });
        self.outline_tree(cx);
    }

    fn outline_tree(&self, cx: &App) {
        let tree = self.tree.read(cx);
        let depths = (0..)
            .map_while(|index| tree.entry(index))
            .map(|entry| entry.depth());
        *self.outline.borrow_mut() = pinned::outline(depths);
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
            // @NOTE: a server row has no room for both the environment and the engine, which the
            // icon's tooltip also tells; a file row keeps the file's name.
            if row.environment.is_some() && known.settings.kind() != DatabaseKind::Sqlite {
                row.detail = None;
            }
        }
    }

    fn tree_item(
        &mut self,
        node: &ExplorerNode,
        parent: Option<ConnectionId>,
        folder: Option<FolderId>,
    ) -> TreeItem {
        let id = SharedString::from(node.id.clone());
        if let Some(key) = &node.key {
            self.keys.insert(id.clone(), key.clone());
        }
        let owner = node.key.as_ref().map(NodeKey::connection).or(parent);
        if let Some(owner) = owner {
            self.owners.insert(id.clone(), owner);
        }
        let mut info = row_info(node);
        if let Some(source) = node.source() {
            self.sources.insert(id.clone(), source.clone());
            info.source = owner.map(|owner| (owner, source));
        }
        let inside = match node.kind {
            NodeKind::Folder { id: folder } => {
                self.folders.insert(id.clone(), folder);
                info.drop = RowDrop::Folder(folder);
                Some(folder)
            }
            _ => None,
        };
        if let Some(NodeKey::Connection(connection)) = &node.key {
            info.drop = RowDrop::Connection(*connection);
        }
        if let (NodeKind::Placeholder, Some(folder)) = (&node.kind, folder) {
            info.drop = RowDrop::IntoFolder(folder);
        }
        self.rows.borrow_mut().insert(id.clone(), info);
        let children: Vec<TreeItem> = node
            .children
            .iter()
            .map(|child| self.tree_item(child, owner, inside))
            .collect();
        TreeItem::new(id, node.label.clone())
            .expanded(node.expanded)
            .children(children)
    }

    /// The tree opened or closed a row itself, from the keyboard.
    fn on_tree_event(&mut self, event: &TreeEvent, cx: &mut Context<Self>) {
        let (id, open) = match event {
            TreeEvent::Expanded(id) => (id, true),
            TreeEvent::Collapsed(id) => (id, false),
        };
        self.outline_tree(cx);
        self.set_row_open(id, open, cx);
    }
}

impl ExplorerPanel {
    /// The rows, over the space that takes what is dropped or right-clicked below them.
    fn render_body(&self, body: AnyElement, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus_handle.clone();
        div()
            .id("explorer-body")
            .debug_selector(|| "explorer-body".to_string())
            .flex_1()
            .min_h_0()
            .on_drop(cx.listener(|panel, dragged: &DraggedConnection, _, cx| {
                panel.drop_on_empty_space(dragged, cx);
            }))
            .child(body)
            .context_menu(move |menu, window, _| {
                let menu = popup::fit(menu, window);
                let entry = |menu, id| menus::entry(menu, EntryState::new(id, true), &focus);
                let menu = entry(menu, ActionId::NewConnection);
                let menu = entry(menu, ActionId::NewFolder).separator();
                let menu = entry(menu, ActionId::ExportConnections);
                entry(menu, ActionId::ImportConnections)
            })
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
        let connections = &self.state.read(cx).connections;
        let nothing = connections.is_empty() && connections.folders().is_empty();
        let body = if nothing {
            v_flex()
                .p_3()
                .gap_2()
                .items_start()
                .text_sm()
                .text_color(muted_foreground)
                .child(crate::i18n::text("explorer.empty"))
                .child(
                    crate::focus::button("first-connection", cx)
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
            .child(self.render_body(body, cx))
    }
}
