//! The export and import dialogs of the screenshot scenarios.

use std::path::PathBuf;

use super::scenario::Step;
use crate::share_dialog;

// @NOTE: given to the dialogs, since no platform file chooser answers on a virtual display.
const EXPORTED: &str = "//dbased-fake/share/dbased-connections.toml";
/// The fake Core refuses a file of this name as too new.
const NEWER: &str = "//dbased-fake/share/newer.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareShot {
    Export,
    ExportDone,
    Import,
    ImportReplace,
    ImportDone,
    ImportError,
}

impl ShareShot {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "share-export" => Self::Export,
            "share-export-done" => Self::ExportDone,
            "share-import" => Self::Import,
            "share-import-replace" => Self::ImportReplace,
            "share-import-done" => Self::ImportDone,
            "share-import-error" => Self::ImportError,
            _ => return None,
        })
    }

    pub(super) fn steps(self) -> Vec<Step> {
        use Step::Key;
        let export = Step::Workspace(|workspace, window, cx| {
            workspace.export_connections(window, cx);
        });
        let import = Step::Workspace(|workspace, window, cx| {
            let (state, sink) = (workspace.state.clone(), workspace.sink.clone());
            share_dialog::open_import(state, sink, PathBuf::from(EXPORTED), window, cx);
        });
        match self {
            // @NOTE: one connection unmarked, so a folder shows the mixed mark.
            Self::Export => vec![export, Key("down"), Key("space")],
            Self::ExportDone => vec![Step::Workspace(|workspace, window, cx| {
                let (state, sink) = (workspace.state.clone(), workspace.sink.clone());
                let dialog = share_dialog::open_export(state, sink, window, cx);
                dialog.update(cx, |dialog, cx| dialog.send(PathBuf::from(EXPORTED), cx));
            })],
            Self::Import => vec![import],
            Self::ImportReplace => vec![import, Key("down"), Key("left")],
            Self::ImportDone => vec![import, Key("enter")],
            Self::ImportError => vec![Step::Workspace(|workspace, window, cx| {
                let (state, sink) = (workspace.state.clone(), workspace.sink.clone());
                share_dialog::open_import(state, sink, PathBuf::from(NEWER), window, cx);
            })],
        }
    }
}
