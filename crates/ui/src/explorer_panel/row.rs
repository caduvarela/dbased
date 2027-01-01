//! How one row of the tree is drawn, in the tree and in the pinned path (docs/PROJECT.md 32.4).

use dbased_commands::{ConnectionId, ConnectionState, DatabaseKind, Environment};
use gpui::{
    AnyElement, App, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Rems, Role, SharedString, StatefulInteractiveElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit_assets::IconName;

use crate::{
    colors::Palette,
    environment,
    icons::with_hint,
    look,
    state::{ExplorerNode, NodeActivity, NodeKey, NodeKind, SourceObject, kind_label},
};

use super::{dragging::RowDrop, pinned::SCROLLBAR_ROOM};

const CONNECTION_NAME_WIDTH: f32 = 130.0;
/// How much more than its neighbours a connection's detail shrinks.
const DETAIL_SHRINK: f32 = 1000.0;
/// How far each level sits to the right of its parent.
const INDENT: f32 = 16.0;

/// What the row renderer needs to know about a tree item, by item id.
#[derive(Clone)]
pub(super) struct RowInfo {
    pub key: Option<NodeKey>,
    /// What the row opens the DDL of, and on which connection.
    pub source: Option<(ConnectionId, SourceObject)>,
    pub icon: Option<IconName>,
    tint: Tint,
    /// What the icon stands for, shown on hover.
    hint: SharedString,
    pub detail: Option<String>,
    pub unencrypted: bool,
    pub read_only: bool,
    /// Only on a connection's own row.
    pub environment: Option<Environment>,
    /// Only on a connection's own row.
    pub connection: Option<ConnectionState>,
    muted: bool,
    /// The label is a sentence, shown whole on hover.
    whole_on_hover: bool,
    pub activity: NodeActivity,
    pub drop: RowDrop,
}

impl Default for RowInfo {
    fn default() -> Self {
        Self {
            key: None,
            source: None,
            icon: None,
            tint: Tint::Plain,
            hint: SharedString::default(),
            detail: None,
            unencrypted: false,
            read_only: false,
            environment: None,
            connection: None,
            muted: true,
            whole_on_hover: false,
            activity: NodeActivity::Idle,
            drop: RowDrop::Nothing,
        }
    }
}

/// Which rows have a colored icon (docs/PROJECT.md 32.2): few, so that they stand out.
#[derive(Clone, Copy)]
enum Tint {
    Folder,
    Table,
    View,
    Plain,
}

impl Tint {
    fn of(kind: &NodeKind) -> Self {
        match kind {
            NodeKind::Folder { .. } => Self::Folder,
            NodeKind::Table => Self::Table,
            NodeKind::View => Self::View,
            _ => Self::Plain,
        }
    }
}

/// The colors and sizes of every row, read once for a frame.
#[derive(Clone, Copy)]
pub(super) struct RowStyle {
    palette: Palette,
    pub height: Pixels,
    text: Rems,
    pub muted: Hsla,
    foreground: Hsla,
    warning: Hsla,
}

impl RowStyle {
    pub fn of(cx: &App) -> Self {
        let theme = cx.theme();
        let sizes = look::sizes(cx);
        Self {
            palette: Palette::of(cx),
            height: sizes.tree_row(theme.font_size),
            text: sizes.tree_text,
            muted: theme.muted_foreground,
            foreground: theme.foreground,
            warning: theme.warning,
        }
    }
}

/// One row on screen.
pub(super) struct Row {
    /// Where it is drawn, as its parts are named.
    pub place: &'static str,
    pub index: usize,
    pub depth: usize,
    pub label: SharedString,
    pub info: RowInfo,
    pub chevron: AnyElement,
}

/// The whole row, padded to its depth.
pub(super) fn row_line(row: Row, style: RowStyle, cx: &App) -> Div {
    let Row {
        place,
        index,
        depth,
        label,
        info,
        chevron,
    } = row;
    let icon = icon_of(place, index, &info, style, cx);
    let label_color = if info.muted {
        style.muted
    } else {
        style.foreground
    };
    let is_connection = matches!(info.drop, RowDrop::Connection(_));
    let marked = info.environment.is_some();
    let sentence = info.whole_on_hover.then(|| label.clone());
    let name = div()
        .debug_selector(move || format!("{place}-name-{index}"))
        .truncate()
        .text_color(label_color)
        // @NOTE: a connection's detail gives way before its name; its environment
        // never does.
        .map(|name| match is_connection && !marked {
            true => name.flex_shrink_0().max_w(px(CONNECTION_NAME_WIDTH)),
            false => name.min_w_0(),
        })
        .child(label);
    let name = match sentence {
        Some(sentence) => with_hint(("limit", index), sentence, name)
            .min_w_0()
            .into_any_element(),
        None => name.into_any_element(),
    };
    // @NOTE: one element for the padding and the line: every element of a row is laid out
    // again for each row on screen, each frame.
    // @NOTE: the pinned path already stops short of the scrollbar, so its rows pad less.
    let end = match place {
        "pinned" => look::TREE_END_MARGIN - SCROLLBAR_ROOM,
        _ => look::TREE_END_MARGIN,
    };
    let mut line = h_flex()
        .debug_selector(move || format!("{place}-row-{index}"))
        .w_full()
        .min_w_0()
        .h(style.height)
        .pl(px(4.0 + INDENT * depth as f32))
        .pr(end)
        .text_size(style.text)
        .gap_1p5()
        .items_center()
        .child(chevron)
        .children(icon)
        .child(name);
    if let Some(detail) = &info.detail {
        let mut shown = div()
            .debug_selector(move || format!("{place}-detail-{index}"))
            .min_w_0()
            .truncate()
            .text_xs()
            .text_color(style.muted)
            .child(SharedString::from(detail.clone()));
        // @NOTE: it takes practically all of the shrinking, so the name stays whole.
        shown.style().flex_shrink = Some(DETAIL_SHRINK);
        line = line.child(shown);
    }
    let activity = match info.activity {
        NodeActivity::Idle => None,
        NodeActivity::Refreshing => Some(("explorer.refreshing", style.muted)),
        NodeActivity::RefreshFailed => Some(("explorer.outdated", style.warning)),
    };
    line = line.children(activity.map(|(text, color)| {
        div()
            .text_xs()
            .text_color(color)
            .child(crate::i18n::text(text))
    }));
    let trailing = trailing(place, index, &info, style, cx);
    line.children(trailing)
}

/// What sits at the right end of a row: what to watch out for, and the environment.
fn trailing(
    place: &'static str,
    index: usize,
    info: &RowInfo,
    style: RowStyle,
    cx: &App,
) -> Option<Div> {
    if !info.unencrypted && !info.read_only && info.environment.is_none() {
        return None;
    }
    let unencrypted = info
        .unencrypted
        .then(|| unencrypted_mark(index, style.warning).into_any_element());
    let read_only = info
        .read_only
        .then(|| read_only_mark(index, style.muted).into_any_element());
    let environment = info.environment.as_ref().map(|shown| {
        environment::environment_name(shown, cx)
            .debug_selector(move || format!("{place}-environment-{index}"))
            .into_any_element()
    });
    // @NOTE: pushed right by its margin, not by a spacer, which would cost a gap.
    Some(
        h_flex()
            .ml_auto()
            .flex_shrink_0()
            .gap_1()
            .items_center()
            .children(unencrypted)
            .children(read_only)
            .children(environment),
    )
}

/// The slot before a row's icon; empty on rows that cannot be opened, so icons line up.
pub(super) fn chevron_slot(expandable: bool, expanded: bool, color: Hsla) -> Div {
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

/// A connection's icon says its environment and state; any other says what the row is.
fn icon_of(
    place: &'static str,
    index: usize,
    info: &RowInfo,
    style: RowStyle,
    cx: &App,
) -> Option<AnyElement> {
    let icon = info.icon?;
    let hint = info.hint.clone();
    let drawn = match info.connection {
        Some(state) => {
            environment::connection_icon(info.environment.as_ref(), state, cx).into_any_element()
        }
        None => {
            let color = match info.tint {
                Tint::Folder => style.palette.folder(),
                Tint::Table => style.palette.table(),
                Tint::View => style.palette.view(),
                Tint::Plain => style.muted,
            };
            Icon::new(icon).small().text_color(color).into_any_element()
        }
    };
    let element = with_hint(("node-icon", index), hint.clone(), drawn)
        .debug_selector(move || match place {
            "explorer" => format!("node-icon-{index}"),
            _ => format!("{place}-icon-{index}"),
        })
        .flex_shrink_0()
        .role(Role::Image)
        .aria_label(hint);
    Some(element.into_any_element())
}

fn unencrypted_mark(index: usize, color: Hsla) -> impl IntoElement {
    with_hint(
        ("unencrypted", index),
        crate::i18n::text("explorer.unencrypted"),
        Icon::new(IconName::LockOpen).small().text_color(color),
    )
    .flex_shrink_0()
    .role(Role::Image)
    .aria_label(crate::i18n::text("explorer.unencrypted"))
}

fn read_only_mark(index: usize, color: Hsla) -> impl IntoElement {
    with_hint(
        ("read-only", index),
        crate::i18n::text("explorer.read_only"),
        Icon::new(IconName::PencilOff).small().text_color(color),
    )
    .debug_selector(move || format!("explorer-read-only-{index}"))
    .flex_shrink_0()
    .role(Role::Image)
    .aria_label(crate::i18n::text("explorer.read_only"))
}

pub(super) fn row_info(node: &ExplorerNode) -> RowInfo {
    let icon = match &node.kind {
        NodeKind::Folder { .. } if node.expanded => Some(IconName::FolderOpen),
        NodeKind::Folder { .. } => Some(IconName::Folder),
        NodeKind::Connection { .. } => Some(IconName::Database),
        NodeKind::Schema => Some(IconName::Layers),
        NodeKind::Table => Some(IconName::Table),
        NodeKind::View => Some(IconName::Eye),
        NodeKind::Group => Some(IconName::Folder),
        NodeKind::Object { source, can_log_in } => Some(object_icon(source, *can_log_in)),
        NodeKind::Function(_) => Some(IconName::SquareFunction),
        NodeKind::Procedure(_) => Some(IconName::SquareTerminal),
        NodeKind::Column { .. } => Some(IconName::Columns3),
        NodeKind::Placeholder | NodeKind::Limit => None,
    };
    let mut info = RowInfo {
        key: node.key.clone(),
        icon,
        tint: Tint::of(&node.kind),
        hint: node.description().unwrap_or_default().into(),
        detail: node.detail.clone(),
        muted: matches!(node.kind, NodeKind::Placeholder | NodeKind::Limit),
        whole_on_hover: node.kind == NodeKind::Limit,
        activity: node.activity,
        ..RowInfo::default()
    };
    if let NodeKind::Connection {
        database,
        state,
        read_only,
        unencrypted,
    } = node.kind
    {
        info.detail = Some(connection_detail(database, node.detail.as_deref()));
        info.connection = Some(state);
        info.read_only = read_only;
        info.unencrypted = unencrypted;
    }
    info
}

fn object_icon(source: &SourceObject, can_log_in: bool) -> IconName {
    match source {
        SourceObject::Trigger { .. } => IconName::Zap,
        SourceObject::Sequence { .. } => IconName::ListOrdered,
        SourceObject::Event { .. } => IconName::CalendarClock,
        SourceObject::Role { .. } if can_log_in => IconName::User,
        SourceObject::Role { .. } => IconName::Users,
        SourceObject::Routine(routine) if routine.procedure => IconName::SquareTerminal,
        SourceObject::Routine(_) => IconName::SquareFunction,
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
