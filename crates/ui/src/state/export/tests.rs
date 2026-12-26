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
    assert_eq!(form.options(), CsvOptions::default());
}

#[test]
fn the_form_choices_become_options() {
    let mut form = ExportForm::new(String::new());
    form.delimiter = Delimiter::Tab;
    form.header = false;
    form.bom = true;
    let options = form.options();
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
    exports.finished(REQUEST, ExportStatus::Completed, 3, 48);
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
    exports.finished(REQUEST, ExportStatus::Cancelled, 0, 0);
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
