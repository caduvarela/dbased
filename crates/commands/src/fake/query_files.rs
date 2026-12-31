//! Fake query files: kept in memory, nothing is written.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::{FakeCore, failed};
use crate::{
    CoreSentence, ErrorKind, Event, FileConflict, FileStamp, QueryTarget, QueryText, RequestId,
    numbered_query_file, query_file_stem,
};

#[derive(Default)]
pub(super) struct QueryFiles {
    files: BTreeMap<PathBuf, QueryText>,
    refuses: bool,
}

impl FakeCore {
    /// Refuses every `SaveQuery` and `RenameQueryFile`, as a read-only folder would.
    pub fn with_failing_query_files() -> Self {
        let mut core = Self::new();
        core.query_files.refuses = true;
        core
    }

    /// Changes a query file behind the app's back, as another program would; `None`
    /// deletes it.
    pub fn change_query_file(&mut self, file: PathBuf, text: Option<&str>) {
        match text {
            Some(text) => {
                let text = QueryText(text.into());
                self.query_files.files.insert(file, text);
            }
            None => {
                self.query_files.files.remove(&file);
            }
        }
    }

    /// What was written, by file.
    pub fn query_files(&self) -> impl Iterator<Item = (&PathBuf, &str)> {
        let files = self.query_files.files.iter();
        files.map(|(file, text)| (file, &*text.0))
    }

    pub(super) fn save_query(
        &mut self,
        request: RequestId,
        target: QueryTarget,
        text: QueryText,
    ) -> Vec<Event> {
        if self.query_files.refuses {
            let message = format!("{}read-only", CoreSentence::QueryNotWritten.english());
            return vec![failed(request, ErrorKind::Storage, &message)];
        }
        let file = match target {
            QueryTarget::File { file, expected } => {
                if let Some(expected) = expected {
                    let conflict = match self.query_files.files.get(&file) {
                        None => Some(FileConflict::Deleted),
                        Some(held) if *held == text => None,
                        Some(held) if FileStamp::of(held.0.as_bytes()) == expected => None,
                        Some(_) => Some(FileConflict::Changed),
                    };
                    if let Some(conflict) = conflict {
                        return vec![Event::QueryConflict {
                            request,
                            file,
                            conflict,
                        }];
                    }
                }
                file
            }
            QueryTarget::New { folder, name } => {
                let stem = query_file_stem(&name);
                let mut number = 1;
                let mut file = folder.join(numbered_query_file(&stem, number));
                while self.query_files.files.contains_key(&file) {
                    number += 1;
                    file = folder.join(numbered_query_file(&stem, number));
                }
                file
            }
        };
        let stamp = Some(FileStamp::of(text.0.as_bytes()));
        self.query_files.files.insert(file.clone(), text);
        vec![Event::QuerySaved {
            request,
            file,
            stamp,
        }]
    }

    pub(super) fn rename_query_file(
        &mut self,
        request: RequestId,
        file: PathBuf,
        name: &str,
    ) -> Vec<Event> {
        let extension = file.extension().unwrap_or_default();
        let mut target = file.with_file_name(query_file_stem(name));
        if !extension.is_empty() {
            let mut with_extension = target.into_os_string();
            with_extension.push(".");
            with_extension.push(extension);
            target = with_extension.into();
        }
        if target != file && self.query_files.files.contains_key(&target) {
            let message = format!(
                "{}{}",
                CoreSentence::QueryNameTaken.english(),
                target.display()
            );
            return vec![failed(request, ErrorKind::Storage, &message)];
        }
        if let Some(text) = self.query_files.files.remove(&file) {
            self.query_files.files.insert(target.clone(), text);
        }
        vec![Event::QuerySaved {
            request,
            file: target,
            stamp: None,
        }]
    }
}
