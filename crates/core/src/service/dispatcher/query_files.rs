//! `SaveQuery` and `RenameQueryFile` (docs/PROJECT.md 32.7).

use std::path::{Path, PathBuf};

use dbased_commands::{Event, QueryTarget, QueryText, RequestId};

use super::Dispatcher;
use crate::query_files;

impl Dispatcher {
    pub(super) fn save_query(&mut self, request: RequestId, target: QueryTarget, text: QueryText) {
        self.answer(request, move || {
            let file = query_files::save(target, &text.0)?;
            Ok(Event::QuerySaved { request, file })
        });
    }

    pub(super) fn rename_query_file(&mut self, request: RequestId, file: PathBuf, name: String) {
        self.answer(request, move || {
            let file = query_files::rename(Path::new(&file), &name)?;
            Ok(Event::QuerySaved { request, file })
        });
    }
}
