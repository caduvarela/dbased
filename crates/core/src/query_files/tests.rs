#![allow(clippy::unwrap_used)]

use super::*;

fn new_file(folder: &Path, name: &str, text: &str) -> PathBuf {
    let target = QueryTarget::New {
        folder: folder.to_path_buf(),
        name: name.to_string(),
    };
    written(save(target, text).unwrap())
}

fn written(saved: Saved) -> PathBuf {
    match saved {
        Saved::Written { file, .. } => file,
        conflict => panic!("not written: {conflict:?}"),
    }
}

fn over(file: &Path, expected: Option<FileStamp>, text: &str) -> Saved {
    let target = QueryTarget::File {
        file: file.to_path_buf(),
        expected,
    };
    save(target, text).unwrap()
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_new_file_never_replaces_another() {
    let directory = tempfile::tempdir().unwrap();
    let folder = directory.path().join("Documents").join("DBased");

    let first = new_file(&folder, "Query 1", "select 1");
    let second = new_file(&folder, "Query 1", "select 2");
    let third = new_file(&folder, "Query 1", "select 3");

    assert_eq!(first, folder.join("Query 1.sql"));
    assert_eq!(second, folder.join("Query 1 (2).sql"));
    assert_eq!(third, folder.join("Query 1 (3).sql"));
    assert_eq!(fs::read_to_string(first).unwrap(), "select 1");
    assert_eq!(fs::read_to_string(second).unwrap(), "select 2");
    assert_eq!(
        names_in(&folder),
        ["Query 1 (2).sql", "Query 1 (3).sql", "Query 1.sql"]
    );
}

#[test]
fn a_folder_of_that_name_is_passed_over() {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir(directory.path().join("report.sql")).unwrap();

    let file = new_file(directory.path(), "report", "select 1");

    assert_eq!(file, directory.path().join("report (2).sql"));
}

#[test]
fn a_hostile_name_stays_inside_the_folder() {
    let directory = tempfile::tempdir().unwrap();

    let file = new_file(directory.path(), "../../NUL", "select 1");

    assert_eq!(file.parent(), Some(directory.path()));
}

#[test]
fn the_tabs_own_file_is_replaced() {
    let directory = tempfile::tempdir().unwrap();
    let file = new_file(directory.path(), "report", "old");

    written(over(&file, Some(FileStamp::of(b"old")), "new"));

    assert_eq!(fs::read_to_string(file).unwrap(), "new");
    assert_eq!(names_in(directory.path()), ["report.sql"]);
}

#[test]
fn a_failed_write_is_told_and_leaves_what_was_there() {
    let directory = tempfile::tempdir().unwrap();
    let not_a_folder = directory.path().join("taken");
    fs::write(&not_a_folder, "mine").unwrap();
    let target = QueryTarget::New {
        folder: not_a_folder.clone(),
        name: "report".to_string(),
    };

    let error = save(target, "select 1").unwrap_err();

    assert!(
        error
            .to_string()
            .contains(CoreSentence::QueryNotWritten.english())
    );
    assert_eq!(fs::read_to_string(not_a_folder).unwrap(), "mine");
}

#[test]
fn a_relative_folder_is_refused() {
    let target = QueryTarget::New {
        folder: PathBuf::from("relative"),
        name: "report".to_string(),
    };

    assert!(save(target, "select 1").is_err());
}

#[test]
fn rename_keeps_the_text_and_refuses_an_existing_name() {
    let directory = tempfile::tempdir().unwrap();
    let report = new_file(directory.path(), "report", "report text");
    let other = new_file(directory.path(), "other", "other text");

    let error = rename(&report, "other").unwrap_err();

    assert!(
        error
            .to_string()
            .contains(CoreSentence::QueryNameTaken.english())
    );
    assert_eq!(fs::read_to_string(&report).unwrap(), "report text");
    assert_eq!(fs::read_to_string(&other).unwrap(), "other text");

    let renamed = rename(&report, "monthly").unwrap();

    assert_eq!(renamed, directory.path().join("monthly.sql"));
    assert_eq!(fs::read_to_string(renamed).unwrap(), "report text");
    assert_eq!(names_in(directory.path()), ["monthly.sql", "other.sql"]);
}

#[test]
fn rename_may_change_only_the_case() {
    let directory = tempfile::tempdir().unwrap();
    let report = new_file(directory.path(), "report", "text");

    let renamed = rename(&report, "Report").unwrap();

    assert_eq!(fs::read_to_string(renamed).unwrap(), "text");
    assert_eq!(names_in(directory.path()), ["Report.sql"]);
}

#[test]
fn renaming_a_file_that_is_gone_leaves_nothing_behind() {
    let directory = tempfile::tempdir().unwrap();

    let error = rename(&directory.path().join("gone.sql"), "other").unwrap_err();

    assert!(
        error
            .to_string()
            .contains(CoreSentence::QueryNotRenamed.english())
    );
    assert!(names_in(directory.path()).is_empty());
}

#[test]
fn a_file_changed_or_deleted_since_it_was_written_is_left_alone() {
    let directory = tempfile::tempdir().unwrap();
    let file = new_file(directory.path(), "report", "mine");
    let stamp = Some(FileStamp::of(b"mine"));

    fs::write(&file, "theirs").unwrap();
    let changed = over(&file, stamp, "mine, edited");

    let conflict = |conflict| Saved::Conflict {
        file: file.clone(),
        conflict,
    };
    assert_eq!(changed, conflict(FileConflict::Changed));
    assert_eq!(fs::read_to_string(&file).unwrap(), "theirs");

    fs::remove_file(&file).unwrap();
    assert_eq!(over(&file, stamp, "mine"), conflict(FileConflict::Deleted));
    assert!(!file.exists());

    written(over(&file, None, "mine"));
    assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
}

#[test]
fn a_file_only_touched_or_already_holding_the_text_is_written() {
    let directory = tempfile::tempdir().unwrap();
    let file = new_file(directory.path(), "report", "one");

    fs::write(&file, "one").unwrap();
    written(over(&file, Some(FileStamp::of(b"one")), "two"));
    written(over(&file, Some(FileStamp::of(b"something else")), "two"));
}
