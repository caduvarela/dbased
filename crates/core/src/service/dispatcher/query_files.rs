//! `SaveQuery` and `RenameQueryFile` (docs/PROJECT.md 32.7).

use std::path::{Path, PathBuf};

use dbased_commands::{Event, QueryTarget, QueryText, RequestId};

use super::Dispatcher;
use crate::query_files::{self, Saved};

impl Dispatcher {
    pub(super) fn save_query(&mut self, request: RequestId, target: QueryTarget, text: QueryText) {
        self.answer(request, move || {
            let event = match query_files::save(target, &text.0)? {
                Saved::Written { file, stamp } => Event::QuerySaved {
                    request,
                    file,
                    stamp: Some(stamp),
                },
                Saved::Conflict { file, conflict } => Event::QueryConflict {
                    request,
                    file,
                    conflict,
                },
            };
            Ok(event)
        });
    }

    pub(super) fn rename_query_file(&mut self, request: RequestId, file: PathBuf, name: String) {
        self.answer(request, move || {
            let file = query_files::rename(Path::new(&file), &name)?;
            Ok(Event::QuerySaved {
                request,
                file,
                stamp: None,
            })
        });
    }
}
