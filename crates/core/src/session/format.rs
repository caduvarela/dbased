//! `session.json`, versioned, and how it maps to the contract's types.

use std::path::PathBuf;

use dbased_commands::{
    ConnectionId, FileStamp, FolderId, MetadataNode, SavedConnection, SavedEditor, SavedNode,
    SavedPane, SavedPanel, SavedSide, SavedTab, SavedTabId, SavedWindow, SessionLayout,
    SplitDirection, TableName,
};
use serde::{Deserialize, Deserializer, Serialize};

use crate::CoreError;
use crate::saved_parameters::{ParameterRecord, parameters, records};

const VERSION: u32 = 1;

pub(super) enum Unreadable {
    /// Written by a newer DBased.
    Newer,
    Damaged,
}

#[derive(Deserialize)]
struct Version {
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct SessionFile {
    version: u32,
    #[serde(default)]
    tabs: Vec<TabRecord>,
    #[serde(default)]
    active: Option<usize>,
    // @NOTE: an older DBased ignores it and shows one group, so the version stays.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "readable_or_none"
    )]
    layout: Option<PaneRecord>,
    #[serde(default)]
    closed: Vec<EditorRecord>,
    #[serde(default)]
    window: WindowRecord,
    #[serde(default)]
    explorer: Option<PanelRecord>,
    #[serde(default)]
    results: Option<PanelRecord>,
    #[serde(default)]
    viewer: Option<PanelRecord>,
    #[serde(default)]
    closed_folders: Vec<u64>,
    #[serde(default)]
    expanded: Vec<NodeRecord>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum TabRecord {
    Editor(EditorRecord),
    Browse {
        connection: ConnectionRecord,
        schema: String,
        name: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum PaneRecord {
    Split {
        direction: DirectionRecord,
        sides: Vec<SideRecord>,
    },
    Group {
        tabs: Vec<usize>,
        #[serde(default)]
        active: usize,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum DirectionRecord {
    Row,
    Column,
}

#[derive(Serialize, Deserialize)]
struct SideRecord {
    share: f32,
    pane: PaneRecord,
}

/// A damaged arrangement costs only the arrangement, never the list of tabs around it.
fn readable_or_none<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<PaneRecord>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

#[derive(Serialize, Deserialize)]
struct ConnectionRecord {
    id: u64,
    name: String,
}

#[derive(Serialize, Deserialize)]
struct EditorRecord {
    id: u64,
    connection: Option<ConnectionRecord>,
    number: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    /// The length and hash of `file` when it was last written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_stamp: Option<(u64, u64)>,
    #[serde(default)]
    anchor: usize,
    #[serde(default)]
    cursor: usize,
    #[serde(default)]
    scroll: (f32, f32),
    // @NOTE: both are absent in the usual case, and an older DBased ignores them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    parameters: Vec<ParameterRecord>,
    #[serde(default = "asks_by_default", skip_serializing_if = "is_asking")]
    asks_parameters: bool,
}

fn asks_by_default() -> bool {
    true
}

fn is_asking(asks: &bool) -> bool {
    *asks
}

#[derive(Default, Serialize, Deserialize)]
struct WindowRecord {
    bounds: Option<(f32, f32, f32, f32)>,
    #[serde(default)]
    maximized: bool,
}

#[derive(Serialize, Deserialize)]
struct PanelRecord {
    size: f32,
    open: bool,
}

#[derive(Serialize, Deserialize)]
struct NodeRecord {
    connection: ConnectionRecord,
    node: NodeKind,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum NodeKind {
    Connection,
    Schema { schema: String },
    Table { schema: String, name: String },
    Functions { schema: String },
    Procedures { schema: String },
}

pub(super) fn encode(layout: &SessionLayout) -> Result<Vec<u8>, CoreError> {
    serde_json::to_vec_pretty(&SessionFile::from(layout))
        .map_err(|error| CoreError::Internal(format!("cannot encode the session: {error}")))
}

pub(super) fn decode(bytes: &[u8]) -> Result<SessionLayout, Unreadable> {
    let Version { version } = serde_json::from_slice(bytes).map_err(|_| Unreadable::Damaged)?;
    if version > VERSION {
        return Err(Unreadable::Newer);
    }
    let file: SessionFile = serde_json::from_slice(bytes).map_err(|_| Unreadable::Damaged)?;
    Ok(file.into())
}

// @NOTE: JSON has no infinity or NaN; writing one would make the whole list unreadable.
fn finite(number: f32) -> f32 {
    if number.is_finite() { number } else { 0.0 }
}

impl From<&SessionLayout> for SessionFile {
    fn from(layout: &SessionLayout) -> Self {
        let panel = |panel: SavedPanel| {
            Some(PanelRecord {
                size: finite(panel.size),
                open: panel.open,
            })
        };
        let bounds = layout.window.bounds.map(|(left, top, width, height)| {
            (finite(left), finite(top), finite(width), finite(height))
        });
        Self {
            version: VERSION,
            tabs: layout.tabs.iter().map(TabRecord::from).collect(),
            active: layout.active,
            layout: layout.panes.as_ref().map(PaneRecord::from),
            closed: layout.closed.iter().map(EditorRecord::from).collect(),
            window: WindowRecord {
                bounds,
                maximized: layout.window.maximized,
            },
            explorer: panel(layout.explorer),
            results: panel(layout.results),
            viewer: panel(layout.viewer),
            closed_folders: layout.closed_folders.iter().map(|id| id.0).collect(),
            expanded: layout.expanded.iter().filter_map(NodeRecord::of).collect(),
        }
    }
}

impl From<SessionFile> for SessionLayout {
    fn from(file: SessionFile) -> Self {
        let panel = |record: Option<PanelRecord>| {
            record.map_or_else(SavedPanel::default, |record| SavedPanel {
                size: record.size,
                open: record.open,
            })
        };
        let tabs: Vec<SavedTab> = file.tabs.into_iter().map(SavedTab::from).collect();
        let panes = file
            .layout
            .map(SavedPane::from)
            .filter(|panes| panes.fits(tabs.len()));
        Self {
            tabs,
            active: file.active,
            panes,
            closed: file.closed.into_iter().map(SavedEditor::from).collect(),
            window: SavedWindow {
                bounds: file.window.bounds,
                maximized: file.window.maximized,
            },
            explorer: panel(file.explorer),
            results: panel(file.results),
            viewer: file.viewer.map_or(SavedPanel::CLOSED, |record| SavedPanel {
                size: record.size,
                open: record.open,
            }),
            closed_folders: file.closed_folders.into_iter().map(FolderId).collect(),
            expanded: file.expanded.into_iter().map(SavedNode::from).collect(),
        }
    }
}

impl From<&SavedPane> for PaneRecord {
    fn from(pane: &SavedPane) -> Self {
        match pane {
            SavedPane::Split { direction, sides } => Self::Split {
                direction: match direction {
                    SplitDirection::Row => DirectionRecord::Row,
                    SplitDirection::Column => DirectionRecord::Column,
                },
                sides: sides
                    .iter()
                    .map(|side| SideRecord {
                        share: finite(side.share),
                        pane: (&side.pane).into(),
                    })
                    .collect(),
            },
            SavedPane::Group { tabs, active } => Self::Group {
                tabs: tabs.clone(),
                active: *active,
            },
        }
    }
}

impl From<PaneRecord> for SavedPane {
    fn from(record: PaneRecord) -> Self {
        match record {
            PaneRecord::Split { direction, sides } => Self::Split {
                direction: match direction {
                    DirectionRecord::Row => SplitDirection::Row,
                    DirectionRecord::Column => SplitDirection::Column,
                },
                sides: sides
                    .into_iter()
                    .map(|side| SavedSide {
                        share: side.share,
                        pane: side.pane.into(),
                    })
                    .collect(),
            },
            PaneRecord::Group { tabs, active } => Self::Group { tabs, active },
        }
    }
}

impl From<&SavedConnection> for ConnectionRecord {
    fn from(connection: &SavedConnection) -> Self {
        Self {
            id: connection.id.0,
            name: connection.name.clone(),
        }
    }
}

impl From<ConnectionRecord> for SavedConnection {
    fn from(record: ConnectionRecord) -> Self {
        Self {
            id: ConnectionId(record.id),
            name: record.name,
        }
    }
}

impl From<&SavedEditor> for EditorRecord {
    fn from(editor: &SavedEditor) -> Self {
        Self {
            id: editor.id.0,
            connection: editor.connection.as_ref().map(ConnectionRecord::from),
            number: editor.number,
            name: editor.name.clone(),
            // @NOTE: a path that is not UTF-8 cannot go into JSON, and must not fail the save
            // of everything else.
            file: editor
                .file
                .as_ref()
                .and_then(|file| file.to_str())
                .map(str::to_string),
            file_stamp: editor.file_stamp.map(|stamp| (stamp.length, stamp.hash)),
            anchor: editor.anchor,
            cursor: editor.cursor,
            scroll: (finite(editor.scroll.0), finite(editor.scroll.1)),
            parameters: records(&editor.parameters),
            asks_parameters: editor.asks_parameters,
        }
    }
}

impl From<EditorRecord> for SavedEditor {
    fn from(record: EditorRecord) -> Self {
        Self {
            parameters: parameters(record.parameters),
            asks_parameters: record.asks_parameters,
            id: SavedTabId(record.id),
            connection: record.connection.map(SavedConnection::from),
            number: record.number,
            name: record.name,
            file: record.file.map(PathBuf::from),
            file_stamp: record
                .file_stamp
                .map(|(length, hash)| FileStamp { length, hash }),
            anchor: record.anchor,
            cursor: record.cursor,
            scroll: record.scroll,
        }
    }
}

impl From<&SavedTab> for TabRecord {
    fn from(tab: &SavedTab) -> Self {
        match tab {
            SavedTab::Editor(editor) => Self::Editor(editor.into()),
            SavedTab::Browse { connection, table } => Self::Browse {
                connection: connection.into(),
                schema: table.schema.clone(),
                name: table.name.clone(),
            },
        }
    }
}

impl From<TabRecord> for SavedTab {
    fn from(record: TabRecord) -> Self {
        match record {
            TabRecord::Editor(editor) => Self::Editor(editor.into()),
            TabRecord::Browse {
                connection,
                schema,
                name,
            } => Self::Browse {
                connection: connection.into(),
                table: TableName { schema, name },
            },
        }
    }
}

impl NodeRecord {
    /// `None` for the groups of 0.4: an older version would refuse the whole file over them.
    fn of(saved: &SavedNode) -> Option<Self> {
        let node = match saved.node.clone() {
            MetadataNode::Connection => NodeKind::Connection,
            MetadataNode::Schema { schema } => NodeKind::Schema { schema },
            MetadataNode::Table { schema, name } => NodeKind::Table { schema, name },
            MetadataNode::Functions { schema } => NodeKind::Functions { schema },
            MetadataNode::Procedures { schema } => NodeKind::Procedures { schema },
            MetadataNode::Triggers { .. }
            | MetadataNode::Sequences { .. }
            | MetadataNode::Events { .. }
            | MetadataNode::Roles => return None,
        };
        Some(Self {
            connection: (&saved.connection).into(),
            node,
        })
    }
}

impl From<NodeRecord> for SavedNode {
    fn from(record: NodeRecord) -> Self {
        let node = match record.node {
            NodeKind::Connection => MetadataNode::Connection,
            NodeKind::Schema { schema } => MetadataNode::Schema { schema },
            NodeKind::Table { schema, name } => MetadataNode::Table { schema, name },
            NodeKind::Functions { schema } => MetadataNode::Functions { schema },
            NodeKind::Procedures { schema } => MetadataNode::Procedures { schema },
        };
        Self {
            connection: record.connection.into(),
            node,
        }
    }
}
