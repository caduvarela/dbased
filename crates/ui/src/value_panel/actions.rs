//! What the panel does with what it shows: copy, save and open (docs/PROJECT.md 23.5).

use std::path::PathBuf;

use dbased_commands::{
    Command, LimitKey, OpenAs, SaveSource, SaveTarget, Value, file_stem, stored_bytes,
};
use gpui::{ClipboardItem, Context, Window};

use super::ValuePanel;
use crate::{
    client,
    state::{RowRef, SaveKind, format_bytes, format_count},
    value_view::{
        detect::{FileType, Shown},
        present::{self, Body},
    },
};

/// Which text a copy takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyWhat {
    /// What is on screen, whole.
    Shown,
    Stored,
}

impl ValuePanel {
    /// The text Copy takes; `None` when there is none, or the value is not all loaded.
    pub(super) fn copy_text(&self, what: CopyWhat) -> Option<String> {
        let shown = self.shown.as_ref().filter(|_| self.is_current())?;
        if shown.part.is_cut() || shown.is_default {
            return None;
        }
        match (&shown.presented.body, what) {
            // @NOTE: a `�` stands for bytes the text no longer has.
            (Body::Text(_), CopyWhat::Shown) if shown.presented.told.invalid_marks > 0 => None,
            (Body::Text(words), CopyWhat::Shown) => Some(words.whole.to_string()),
            (Body::Null | Body::Failed, _) => None,
            _ => Some(present::stored_text(&shown.part.value)),
        }
    }

    pub(super) fn copy(&mut self, what: CopyWhat, cx: &mut Context<Self>) {
        let Some(text) = self.copy_text(what) else {
            return;
        };
        let limits = self.state.read(cx).limits;
        if text.len() as u64 > limits.copy_bytes() {
            let limit = format_count(limits.get(LimitKey::CopyMb));
            self.note = Some(tr!("value.copy_too_large", limit = limit));
            cx.notify();
            return;
        }
        let size = format_bytes(text.len() as u64);
        let key = match (what, self.copies_formatted()) {
            (CopyWhat::Shown, true) => "value.copied_formatted",
            _ => "value.copied_stored",
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.note = Some(rust_i18n::t!(key, locale = crate::i18n::current(), size = size).into());
        cx.notify();
    }

    /// Copy takes a layout, not the stored value.
    pub(super) fn copies_formatted(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| {
            matches!(shown.presented.body, Body::Text(_))
                && (shown.presented.told.formatted || !shown.presented.told.steps.is_empty())
        })
    }

    pub(super) fn copy_tooltip(&self) -> String {
        let formatted = self.shown.as_ref().filter(|_| self.copies_formatted());
        let key = match formatted.map(|shown| &shown.presented.told) {
            Some(told) if told.formatted && told.shown == Shown::Json => "value.copy_json",
            Some(told) if told.formatted && told.shown == Shown::Xml => "value.copy_xml",
            Some(_) => "value.copy_shown",
            None => "value.copy_stored",
        };
        crate::i18n::text(key).to_string()
    }

    /// The bytes and the file name of a save: the decoded file when line 2 says decoded,
    /// else the stored bytes or text. Never a layout.
    fn source(&self, cx: &Context<Self>) -> Option<(SaveSource, String, Option<FileType>)> {
        let shown = self.shown.as_ref().filter(|_| self.is_current())?;
        if shown.is_default || matches!(shown.part.value, Value::Null) {
            return None;
        }
        let header = self.header.as_ref()?;
        let row_number = header.row_number.unwrap_or(0);
        let stem = file_stem(&self.source_name(cx), &header.column, row_number);
        if let Some(decoded) = shown.presented.decoded.as_ref().filter(|_| !shown.stored) {
            let file = FileType::of(decoded);
            return Some((SaveSource::Bytes(decoded.clone()), stem, file));
        }
        let bytes = stored_bytes(&shown.part.value)?;
        let file = FileType::of(&bytes);
        // @NOTE: only the Core has all of a cut value, and a staged one is only here.
        let source = if shown.key.staged.is_some() {
            SaveSource::Bytes(bytes.as_ref().into())
        } else {
            SaveSource::Cell {
                result: shown.key.result,
                row: match shown.key.row {
                    RowRef::Loaded(row) => row,
                    RowRef::New(_) => return None,
                },
                column: shown.key.column,
            }
        };
        Some((source, stem, file))
    }

    pub(super) fn can_save(&self, cx: &Context<Self>) -> bool {
        self.source(cx).is_some()
    }

    /// The name suggested for Save Value As.
    fn file_name(&self, stem: &str, file: Option<FileType>) -> String {
        let shown = self.shown.as_ref().map(|shown| shown.presented.told.shown);
        let extension = match (file, shown) {
            (Some(file), _) => file.extension(),
            (None, Some(Shown::Json)) => "json",
            (None, Some(Shown::Xml)) => "xml",
            (None, Some(Shown::Html)) => "html",
            (None, Some(Shown::Binary)) => "bin",
            _ => "txt",
        };
        format!("{stem}.{extension}")
    }

    pub fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((source, stem, file)) = self.source(cx) else {
            return;
        };
        let name = self.file_name(&stem, file);
        let directory = crate::export_dialog::default_directory();
        let selection = cx.prompt_for_new_path(&directory, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = selection.await else {
                return;
            };
            this.update(cx, |panel, cx| match answer {
                Ok(Some(path)) => panel.send_save(source, SaveTarget::File(path), cx),
                Ok(None) => {}
                Err(error) => {
                    panel.note = Some(tr!("export.no_file_chooser", reason = error));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// What the system's application would be handed, when it may be.
    pub(super) fn open_as(&self, cx: &Context<Self>) -> Option<OpenAs> {
        let (_, _, file) = self.source(cx)?;
        let shown = self.shown.as_ref()?;
        if shown.part.is_cut() && shown.key.staged.is_some() {
            return None;
        }
        match file {
            Some(file) => open_as_file(file),
            // @NOTE: text of any kind opens as text, so nothing in it runs.
            None => matches!(shown.presented.body, Body::Text(_)).then_some(OpenAs::Text),
        }
    }

    pub fn open_copy(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.open_as(cx) else {
            return;
        };
        let Some((source, stem, _)) = self.source(cx) else {
            return;
        };
        self.send_save(source, SaveTarget::Opened { name: stem, kind }, cx);
    }

    fn send_save(&mut self, source: SaveSource, target: SaveTarget, cx: &mut Context<Self>) {
        let request = self.state.update(cx, |state, _| state.new_request());
        let kind = match &target {
            SaveTarget::File(_) => SaveKind::File,
            SaveTarget::Opened { .. } => SaveKind::Opened,
        };
        self.state.update(cx, |state, cx| {
            state.viewer.saving(request, kind);
            cx.notify();
        });
        let command = Command::SaveValue {
            request,
            source,
            target,
        };
        client::dispatch(&self.sink, &self.state, vec![command], cx);
    }

    pub(super) fn show_in_folder(&self, path: &PathBuf, cx: &mut Context<Self>) {
        cx.reveal_path(path);
    }
}

fn open_as_file(file: FileType) -> Option<OpenAs> {
    if !file.opens_outside() {
        return None;
    }
    Some(match file {
        FileType::Png => OpenAs::Png,
        FileType::Jpeg => OpenAs::Jpeg,
        FileType::Gif => OpenAs::Gif,
        FileType::Webp => OpenAs::Webp,
        FileType::Bmp => OpenAs::Bmp,
        FileType::Tiff => OpenAs::Tiff,
        FileType::Pdf => OpenAs::Pdf,
        _ => return None,
    })
}
