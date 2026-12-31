//! The files of query tabs (docs/PROJECT.md 32.7). A new name is first taken with an empty
//! file that only this process can have made, so nothing already there is ever replaced.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use dbased_commands::{
    CoreSentence, FileConflict, FileStamp, QueryTarget, numbered_query_file, query_file_stem,
};

use crate::CoreError;
use crate::files::{Access, replace_atomically};

/// A folder with this many files of one name is not being numbered on purpose.
const NUMBERS: u32 = 10_000;

/// What became of a save.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Saved {
    Written {
        file: PathBuf,
        stamp: FileStamp,
    },
    /// The file is not what was expected and was left as it is.
    Conflict {
        file: PathBuf,
        conflict: FileConflict,
    },
}

pub(crate) fn save(target: QueryTarget, text: &str) -> Result<Saved, CoreError> {
    let failed = |error: io::Error| storage(CoreSentence::QueryNotWritten, &error);
    let file = match target {
        QueryTarget::File { file, expected } => {
            let conflict = match expected {
                Some(expected) => conflict_in(&file, expected, text).map_err(failed)?,
                None => None,
            };
            if let Some(conflict) = conflict {
                return Ok(Saved::Conflict { file, conflict });
            }
            write(&file, text).map_err(failed)?;
            file
        }
        QueryTarget::New { folder, name } => write_new(&folder, &name, text).map_err(failed)?,
    };
    let stamp = FileStamp::of(text.as_bytes());
    Ok(Saved::Written { file, stamp })
}

/// How `file` differs from `expected`. A file that already holds `text` loses nothing by
/// being written.
fn conflict_in(file: &Path, expected: FileStamp, text: &str) -> io::Result<Option<FileConflict>> {
    let held = match fs::read(file) {
        Ok(held) => held,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Some(FileConflict::Deleted));
        }
        Err(error) => return Err(error),
    };
    let unchanged = held == text.as_bytes() || FileStamp::of(&held) == expected;
    Ok((!unchanged).then_some(FileConflict::Changed))
}

pub(crate) fn rename(file: &Path, name: &str) -> Result<PathBuf, CoreError> {
    let target = renamed(file, name);
    if target == file {
        return Ok(target);
    }
    let failed = |error: io::Error| storage(CoreSentence::QueryNotRenamed, &error);
    if only_the_case_differs(file, &target) {
        fs::rename(file, &target).map_err(failed)?;
        return Ok(target);
    }
    match reserve(&target) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let taken = target.display();
            return Err(storage(CoreSentence::QueryNameTaken, &taken));
        }
        Err(error) => return Err(failed(error)),
    }
    if let Err(error) = fs::rename(file, &target) {
        fs::remove_file(&target).ok();
        return Err(failed(error));
    }
    Ok(target)
}

fn write(file: &Path, text: &str) -> io::Result<()> {
    replace_atomically(file, text.as_bytes(), Access::Unchanged)
}

fn write_new(folder: &Path, name: &str, text: &str) -> io::Result<PathBuf> {
    // @NOTE: a relative folder would be somewhere different at each start of the app.
    if !folder.is_absolute() {
        return Err(io::Error::other("the folder is not a full path"));
    }
    fs::create_dir_all(folder)?;
    let file = reserve_numbered(folder, &query_file_stem(name))?;
    if let Err(error) = write(&file, text) {
        fs::remove_file(&file).ok();
        return Err(error);
    }
    Ok(file)
}

fn reserve_numbered(folder: &Path, stem: &str) -> io::Result<PathBuf> {
    for number in 1..=NUMBERS {
        let file = folder.join(numbered_query_file(stem, number));
        match reserve(&file) {
            Ok(()) => return Ok(file),
            Err(error) if is_taken(&file, &error) => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

// @NOTE: Windows answers "access denied", not "already exists", where a folder has the name.
fn is_taken(file: &Path, error: &io::Error) -> bool {
    match error.kind() {
        io::ErrorKind::AlreadyExists => true,
        io::ErrorKind::PermissionDenied => fs::symlink_metadata(file).is_ok(),
        _ => false,
    }
}

fn reserve(file: &Path) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file)
        .map(drop)
}

/// The same folder and extension with another name.
fn renamed(file: &Path, name: &str) -> PathBuf {
    let mut file_name = query_file_stem(name);
    if let Some(extension) = file.extension().and_then(|extension| extension.to_str()) {
        file_name.push('.');
        file_name.push_str(extension);
    }
    file.with_file_name(file_name)
}

// @NOTE: where names ignore case the new name already "exists": it is the file itself.
fn only_the_case_differs(file: &Path, target: &Path) -> bool {
    let lowercase = |path: &Path| path.to_string_lossy().to_lowercase();
    let same_file = match (fs::canonicalize(file), fs::canonicalize(target)) {
        (Ok(file), Ok(target)) => file == target,
        _ => false,
    };
    same_file && lowercase(file) == lowercase(target)
}

fn storage(sentence: CoreSentence, detail: &dyn std::fmt::Display) -> CoreError {
    CoreError::Storage(format!("{}{detail}", sentence.english()))
}

#[cfg(test)]
mod tests;
