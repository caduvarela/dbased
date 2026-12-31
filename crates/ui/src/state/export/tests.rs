use super::*;

const REQUEST: RequestId = RequestId(7);

fn running() -> ExportsModel {
    let mut exports = ExportsModel::default();
    exports.start(REQUEST, PathBuf::from("//nas/tmp/orders.csv"));
    exports
}

fn only_job(exports: &ExportsModel) -> &ExportJob {
    assert_eq!(exports.jobs().len(), 1);
    &exports.jobs()[0]
}

#[test]
fn a_new_form_has_the_contract_defaults() {
    let form = ExportForm::new("//nas/tmp/a.csv".to_string());
    assert_eq!(form.format(None), ExportFormat::Csv(CsvOptions::default()));
}

#[test]
fn the_form_choices_become_options() {
    let mut form = ExportForm::new(String::new());
    form.delimiter = Delimiter::Tab;
    form.header = false;
    form.bom = true;
    let ExportFormat::Csv(options) = form.format(None) else {
        panic!("a CSV export");
    };
    assert_eq!(options.delimiter, '\t');
    assert!(!options.header);
    assert!(options.bom);
}

// @NOTE: a leading double slash is absolute on Windows too (a UNC path).
#[test]
fn the_destination_must_be_an_absolute_file_path() {
    let target = |path: &str| ExportForm::new(path.to_string()).target();
    assert!(target("   ").is_err());
    assert!(target("orders.csv").is_err());
    assert!(target("/").is_err());
    assert!(target("//nas/tmp/exports/").is_err());
    assert_eq!(
        target(" //nas/tmp/a.csv "),
        Ok(PathBuf::from("//nas/tmp/a.csv"))
    );
}

#[test]
fn progress_updates_the_message() {
    let mut exports = running();
    exports.progress(REQUEST, 12_000, 2_048);
    assert_eq!(
        only_job(&exports).message(),
        "Exporting to //nas/tmp/orders.csv: 12,000 rows, 2.0 KiB"
    );
}

#[test]
fn a_finished_export_keeps_its_final_counts() {
    let mut exports = running();
    exports.finished(REQUEST, ExportStatus::Completed, 3, 48, Vec::new());
    exports.progress(REQUEST, 1, 1);
    assert_eq!(
        only_job(&exports).message(),
        "Exported 3 rows (48 B) to //nas/tmp/orders.csv"
    );
}

#[test]
fn cancel_is_sent_once_and_ends_with_the_terminal_event() {
    let mut exports = running();
    assert!(exports.cancelling(REQUEST));
    assert!(!exports.cancelling(REQUEST));
    assert!(only_job(&exports).is_active());
    exports.finished(REQUEST, ExportStatus::Cancelled, 0, 0, Vec::new());
    assert_eq!(only_job(&exports).phase, ExportPhase::Cancelled);
    assert!(!exports.cancelling(REQUEST));
}

#[test]
fn only_an_export_in_progress_can_fail() {
    let mut exports = running();
    assert!(!exports.failed(RequestId(8), "boom"));
    assert!(exports.failed(REQUEST, "boom"));
    assert!(!exports.failed(REQUEST, "again"));
    assert_eq!(
        only_job(&exports).message(),
        "Export to //nas/tmp/orders.csv failed: boom"
    );
}

#[test]
fn dismissing_removes_only_ended_exports() {
    let mut exports = running();
    exports.dismiss(REQUEST);
    assert_eq!(exports.jobs().len(), 1);
    exports.fail_active("the Core stopped");
    exports.dismiss(REQUEST);
    assert!(exports.jobs().is_empty());
}

fn form_of(kind: ExportKind) -> ExportForm {
    let mut form = ExportForm::new("//nas/tmp/a.csv".to_string());
    form.kind = kind;
    form
}

#[test]
fn each_kind_becomes_its_format() {
    let mut excel = form_of(ExportKind::Excel);
    excel.header = false;
    assert_eq!(
        excel.format(Some(7)),
        ExportFormat::Excel {
            header: false,
            columns: Some(7)
        }
    );
    assert_eq!(
        form_of(ExportKind::Json).format(Some(7)),
        ExportFormat::Json
    );
    assert_eq!(
        form_of(ExportKind::JsonLines).format(None),
        ExportFormat::JsonLines
    );
    let mut insert = form_of(ExportKind::SqlInsert);
    insert.table = " public.users ".to_string();
    assert_eq!(
        insert.format(None),
        ExportFormat::SqlInsert {
            table: "public.users".to_string()
        }
    );
}

#[test]
fn only_an_insert_waits_for_a_usable_table_name() {
    let mut insert = form_of(ExportKind::SqlInsert);
    assert!(insert.table_problem().is_some());
    insert.table = "public.".to_string();
    assert!(insert.table_problem().is_some());
    insert.table = "public.users".to_string();
    assert!(insert.table_problem().is_none());
    assert!(form_of(ExportKind::Csv).table_problem().is_none());
}

#[test]
fn the_extension_follows_the_format_only_when_it_was_ours() {
    let changed = |path: &str| with_extension(path, ExportKind::Excel);
    assert_eq!(changed("//nas/a.csv").as_deref(), Some("//nas/a.xlsx"));
    assert_eq!(changed("//nas/a.b.JSON").as_deref(), Some("//nas/a.b.xlsx"));
    assert_eq!(changed("//nas/a.jsonl").as_deref(), Some("//nas/a.xlsx"));
    assert_eq!(changed("orders.sql").as_deref(), Some("orders.xlsx"));
    assert_eq!(changed("//nas/a.txt"), None);
    assert_eq!(changed("//nas/a"), None);
    assert_eq!(changed("//nas.csv/a"), None);
    assert_eq!(changed("//nas/.csv"), None);
    assert_eq!(changed(""), None);
}

#[test]
fn a_finished_export_tells_what_it_left_out() {
    let mut exports = running();
    let notes = vec![ExportNote::ValuesCut(3), ExportNote::GeneratedLeftOut(1)];
    exports.finished(REQUEST, ExportStatus::Completed, 3, 48, notes);
    assert_eq!(
        only_job(&exports).note_lines(),
        [
            "3 values were cut: Excel holds 32,767 characters per cell",
            "1 generated column was left out",
        ]
    );
}
