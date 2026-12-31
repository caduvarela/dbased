//! `Ctrl+S` and "Rename" on a query tab (docs/PROJECT.md 32.7).

use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use dbased_commands::{
    QUERY_EXTENSION, QueryTarget, QueryText, SavedTabId, TabId, query_file_stem,
};
use gpui::{App, Context, InteractiveElement, PathPromptOptions, Window};

use super::Workspace;
use crate::{
    actions::{NewQueryHere, PickConnection, RenameQuery, RunIntoNewTab, SaveQuery},
    editor_panel::RunMode,
    query_conflict_dialog::{self, Choice},
    query_folder, rename_query_dialog,
    state::{Conflict, UiState},
};

const QUERY_FOLDER: &str = "query_folder";

impl Workspace {
    pub(super) fn register_query_actions<E: InteractiveElement>(
        element: E,
        cx: &mut Context<Self>,
    ) -> E {
        element
            .on_action(cx.listener(|workspace, _: &NewQueryHere, _, cx| {
                workspace.new_query_here(cx);
            }))
            .on_action(cx.listener(|workspace, _: &RunIntoNewTab, window, cx| {
                workspace.run(RunMode::NewResult, window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &PickConnection, window, cx| {
                if let Some(editor) = workspace.editor_on_screen(cx) {
                    editor.update(cx, |editor, cx| editor.open_connection_picker(window, cx));
                }
            }))
            .on_action(cx.listener(|workspace, _: &SaveQuery, window, cx| {
                workspace.save_query(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &RenameQuery, window, cx| {
                workspace.rename_query(window, cx);
            }))
    }

    /// The connection of the tab on screen, else the one selected in the explorer.
    pub(super) fn connection_here(&self, cx: &App) -> Option<dbased_commands::ConnectionId> {
        let active = self.state.read(cx).active_connection();
        active.or_else(|| self.explorer.read(cx).selected_connection(cx))
    }

    fn new_query_here(&mut self, cx: &mut Context<Self>) {
        if let Some(connection) = self.connection_here(cx) {
            self.new_tab_on(connection, cx);
        }
    }

    pub fn save_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor_on_screen(cx) else {
            return;
        };
        let tab = editor.read(cx).tab();
        self.save_tab(tab, window, cx);
    }

    fn save_tab(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(model) = self.state.read(cx).tabs.get(tab) else {
            return;
        };
        if let Some(file) = model.file.clone() {
            let expected = model.file_stamp;
            self.write_query(tab, QueryTarget::File { file, expected }, cx);
            return;
        }
        let name = model.title.clone();
        let saved = model.saved;
        let Some(folder) = self.query_folder(cx) else {
            self.show_notice(crate::i18n::text("query.no_folder").to_string(), cx);
            return;
        };
        if !self.settings.ask_query_name {
            self.write_query(tab, QueryTarget::New { folder, name }, cx);
            return;
        }
        let suggested = format!("{}.{QUERY_EXTENSION}", query_file_stem(&name));
        let picked = cx.prompt_for_new_path(&folder, Some(&suggested));
        cx.spawn_in(window, async move |workspace, cx| {
            let Ok(Ok(Some(mut file))) = picked.await else {
                return;
            };
            if file.extension().is_none() {
                file.set_extension(QUERY_EXTENSION);
            }
            workspace
                .update(cx, |workspace, cx| {
                    if let Some(tab) = workspace.state.read(cx).tab_of_saved(saved) {
                        // @NOTE: the system's dialog already asked about replacing it.
                        let expected = None;
                        let target = QueryTarget::File { file, expected };
                        workspace.write_query(tab, target, cx);
                    }
                })
                .ok();
        })
        .detach();
    }

    pub(super) fn write_query(&mut self, tab: TabId, target: QueryTarget, cx: &mut Context<Self>) {
        let Some(editor) = self.editor_for(tab, cx) else {
            return;
        };
        let text = QueryText(editor.read(cx).tab_text(cx).to_shared());
        let command = self.state.update(cx, |state, cx| {
            cx.notify();
            state.save_query(tab, target, text)
        });
        self.dispatch(command.into_iter().collect(), cx);
    }

    /// Saves again what was asked for while a write ran.
    pub(super) fn sync_query_resave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.read(cx).query_resave.is_none() {
            return;
        }
        let tab = self.state.update(cx, |state, _| state.query_resave.take());
        if let Some(tab) = tab {
            self.save_tab(tab, window, cx);
        }
    }

    /// Asks what to do about a save that found the file changed or gone.
    pub(super) fn sync_query_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.read(cx).query_conflict.is_none() {
            return;
        }
        let conflict = self
            .state
            .update(cx, |state, _| state.query_conflict.take());
        let Some(conflict) = conflict else {
            return;
        };
        let Conflict { tab, file, problem } = conflict;
        let overwrite = {
            let file = file.clone();
            let expected = None;
            self.write_choice(tab, QueryTarget::File { file, expected }, cx)
        };
        let save_copy = {
            let folder = file.parent().unwrap_or(Path::new("")).to_path_buf();
            let name = file.file_stem().unwrap_or_default().to_string_lossy();
            let name = name.into_owned();
            self.write_choice(tab, QueryTarget::New { folder, name }, cx)
        };
        query_conflict_dialog::open(&file, problem, overwrite, save_copy, window, cx);
    }

    /// Writes the tab's text, as it is by then, to `target`.
    fn write_choice(
        &self,
        saved: SavedTabId,
        target: QueryTarget,
        cx: &mut Context<Self>,
    ) -> Choice {
        let workspace = cx.weak_entity();
        Rc::new(move |_, cx| {
            let target = target.clone();
            workspace
                .update(cx, |workspace, cx| {
                    if let Some(tab) = workspace.state.read(cx).tab_of_saved(saved) {
                        workspace.write_query(tab, target, cx);
                    }
                })
                .ok();
        })
    }

    fn rename_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor_on_screen(cx) else {
            return;
        };
        let tab = editor.read(cx).tab();
        rename_query_dialog::open(self.state.clone(), self.sink.clone(), tab, window, cx);
    }

    /// The folder of the settings, else the default one.
    pub fn query_folder(&self, cx: &App) -> Option<PathBuf> {
        let chosen = self.state.read(cx).query_folder.clone();
        chosen.or_else(query_folder::default_query_folder)
    }

    /// `None` goes back to the default folder.
    pub fn set_query_folder(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        // @NOTE: the settings file is text, where nothing means the default folder.
        let text = match &folder {
            Some(folder) => folder.to_str(),
            None => Some(""),
        };
        let Some(text) = text.map(str::to_string) else {
            self.show_notice(crate::i18n::text("query.folder_not_text").to_string(), cx);
            return;
        };
        let command = self.state.update(cx, |state: &mut UiState, cx| {
            state.query_folder = folder;
            cx.notify();
            state.save_text_setting(QUERY_FOLDER, text)
        });
        self.dispatch(vec![command], cx);
    }

    pub fn choose_query_folder(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |workspace, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            workspace
                .update(cx, |workspace, cx| {
                    workspace.set_query_folder(Some(folder), cx);
                })
                .ok();
        })
        .detach();
    }

    fn show_notice(&mut self, message: String, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.show_notice(message);
            cx.notify();
        });
    }
}
