//! The connection dialog's fields for a database file (docs/PROJECT.md 12.2): the path, the
//! native file prompts and the explicit creation of a new database.

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, PathPromptOptions, SharedString, Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::Button,
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputState},
    v_flex,
};

use super::{ConnectionDialog, DialogTab, LABEL_WIDTH, PromptRow};
use crate::{
    client,
    state::{CreateFileStatus, FormErrors},
};

const NEW_FILE_NAME: &str = "database.db";

impl ConnectionDialog {
    /// Asks the platform for an existing database file. The path stays editable if it has no
    /// prompt.
    pub fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = crate::i18n::text("form.open_prompt");
        self.pick_file(PromptRow::Database, prompt, Self::use_path, window, cx);
    }

    /// The platform's prompt for one existing file, handed to `on_path`. `row` is where a
    /// failure is told.
    pub(super) fn pick_file(
        &mut self,
        row: PromptRow,
        prompt: &'static str,
        on_path: fn(&mut Self, PathBuf, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = selection.await else {
                return;
            };
            this.update_in(cx, |dialog, window, cx| match answer {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        on_path(dialog, path, window, cx);
                    }
                }
                Ok(None) => {}
                Err(error) => dialog.prompt_failed(row, &error.to_string(), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Asks where to create a new database, then has the Core create it. This is the only
    /// way the app creates one (docs/PROJECT.md 12.2).
    pub fn create_new_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = PathBuf::from(self.collect(cx).path);
        let directory = current
            .parent()
            .filter(|parent| parent.is_absolute())
            .map_or_else(
                || std::env::home_dir().unwrap_or_default(),
                Path::to_path_buf,
            );
        let selection = cx.prompt_for_new_path(&directory, Some(NEW_FILE_NAME));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = selection.await else {
                return;
            };
            this.update_in(cx, |dialog, _, cx| match answer {
                Ok(Some(path)) => dialog.request_file(path, cx),
                Ok(None) => {}
                Err(error) => {
                    dialog.prompt_failed(PromptRow::Database, &error.to_string(), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn request_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.prompt_error = None;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.create_database_file(path)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
        cx.notify();
    }

    pub(super) fn use_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.path.clone();
        self.fill_path(PromptRow::Database, &input, path, window, cx);
    }

    pub(super) fn use_ca_file(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.ca_file.clone();
        self.fill_path(PromptRow::Certificate, &input, path, window, cx);
        // @NOTE: it may have been picked from under the test result, on the other tab.
        self.tab = DialogTab::Connection;
    }

    pub(super) fn fill_path(
        &mut self,
        row: PromptRow,
        input: &Entity<InputState>,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = path.to_str().map(str::to_owned) else {
            self.prompt_error = Some((row, tr!("form.chosen_not_utf8")));
            cx.notify();
            return;
        };
        input.update(cx, |input, cx| input.set_value(text, window, cx));
        self.edited(cx);
        cx.notify();
    }

    fn prompt_failed(&mut self, row: PromptRow, reason: &str, cx: &mut Context<Self>) {
        self.prompt_error = Some((row, tr!("form.no_file_chooser", reason = reason)));
        cx.notify();
    }

    /// Why the last file prompt of `row` gave nothing usable.
    pub(super) fn prompt_error_of(&self, row: PromptRow) -> Option<String> {
        let (failed, message) = self.prompt_error.as_ref()?;
        (*failed == row).then(|| message.clone())
    }

    /// What is wrong with the path as it stands. An empty one is only reported after a
    /// failed submit, like every missing field.
    pub(super) fn shown_path_error(
        &self,
        submitted: &FormErrors,
        cx: &App,
    ) -> Option<&'static str> {
        let mut form = self.form.clone();
        form.path = self.path.read(cx).value().to_string();
        if form.path.is_empty() {
            return submitted.path;
        }
        form.path_error()
    }

    pub(super) fn render_file_fields(
        &self,
        errors: &FormErrors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path_error = self.shown_path_error(errors, cx);
        let creating = matches!(
            self.state.read(cx).flow.create_file,
            CreateFileStatus::Creating { .. }
        );
        let create_error = match &self.state.read(cx).flow.create_file {
            CreateFileStatus::Failed(message) => Some(message.clone()),
            _ => None,
        };
        let file_error = create_error.or_else(|| self.prompt_error_of(PromptRow::Database));
        let danger = cx.theme().danger;
        let path = h_flex()
            .gap_1()
            .child(div().flex_1().child(Input::new(&self.path)))
            .child(
                div()
                    .debug_selector(|| "browse-database".to_string())
                    .child(
                        Button::new("browse-database")
                            .label(crate::i18n::text("form.browse"))
                            .outline()
                            .on_click(
                                cx.listener(|dialog, _, window, cx| dialog.browse(window, cx)),
                            ),
                    ),
            )
            .into_any_element();
        let read_only = Checkbox::new("read-only")
            .label(crate::i18n::text("form.read_only"))
            .checked(self.form.read_only)
            .on_click(cx.listener(|dialog, checked: &bool, _, cx| {
                dialog.set_read_only(*checked, cx);
            }));
        let create = div()
            .debug_selector(|| "create-database".to_string())
            .child(
                Button::new("create-database")
                    .label(crate::i18n::text("form.create_file"))
                    .small()
                    .outline()
                    .disabled(creating)
                    .on_click(cx.listener(|dialog, _, window, cx| {
                        dialog.create_new_file(window, cx);
                    })),
            );
        v_flex()
            .gap_2()
            .child(self.field(crate::i18n::text("form.path"), path, path_error, cx))
            .child(h_flex().pl(px(LABEL_WIDTH + 8.0)).child(read_only))
            .child(h_flex().pl(px(LABEL_WIDTH + 8.0)).child(create))
            .children(file_error.map(|message| {
                div()
                    .text_sm()
                    .text_color(danger)
                    .child(SharedString::from(message))
            }))
            .into_any_element()
    }
}
