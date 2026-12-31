//! The Limits page of the settings (docs/PROJECT.md Part 24) on `FakeCore`.

use dbased_commands::{Command, LimitKey, Limits, fake::FakeCore};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{Sent, click, commands, confirm_alert, dialog_open, launch_on, settle};
use crate::workspace::Workspace;

fn press(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

fn open_limits(cx: &mut VisualTestContext) {
    press("ctrl-,", cx);
    click("settings-limits", cx);
}

/// Replaces what a field holds, as a user would, without leaving it.
fn type_in(field: &'static str, text: &str, cx: &mut VisualTestContext) {
    click(field, cx);
    press("ctrl-a", cx);
    cx.simulate_input(text);
    settle(cx);
}

fn limit(workspace: &Entity<Workspace>, key: LimitKey, cx: &mut VisualTestContext) -> u64 {
    workspace.read_with(cx, |workspace, cx| workspace.limits(cx).get(key))
}

fn changes(sent: &Sent) -> Vec<(LimitKey, u64)> {
    let requests = commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::SetLimits { changes, .. } => Some(changes),
            _ => None,
        });
    requests.flatten().collect()
}

fn on_screen(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector).is_some()
}

#[gpui::test]
fn enter_takes_the_value_keeps_the_dialog_and_offers_the_reset(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_limits(cx);
    assert!(!on_screen("limit-reset-rows_per_load", cx));

    type_in("limit-rows_per_load", "1,500", cx);
    press("enter", cx);

    assert!(dialog_open(cx));
    assert_eq!(changes(&sent), [(LimitKey::RowsPerLoad, 1500)]);
    assert_eq!(limit(&workspace, LimitKey::RowsPerLoad, cx), 1500);

    click("limit-reset-rows_per_load", cx);

    assert_eq!(limit(&workspace, LimitKey::RowsPerLoad, cx), 200);
    assert!(!on_screen("limit-reset-rows_per_load", cx));
}

#[gpui::test]
fn a_value_outside_the_range_is_adjusted_and_says_so(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    open_limits(cx);

    type_in("limit-rows_per_load", "1", cx);
    press("enter", cx);

    assert_eq!(limit(&workspace, LimitKey::RowsPerLoad, cx), 50);
    assert!(on_screen("limit-note-rows_per_load", cx));
}

#[gpui::test]
fn closing_the_dialog_takes_what_was_typed(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_limits(cx);
    type_in("limit-cell_characters", "128", cx);

    press("escape", cx);

    assert!(!dialog_open(cx));
    assert_eq!(limit(&workspace, LimitKey::CellCharacters, cx), 128);
    assert_eq!(changes(&sent), [(LimitKey::CellCharacters, 128)]);
}

#[gpui::test]
fn text_that_is_no_number_changes_nothing(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_limits(cx);
    type_in("limit-rows_per_load", "many", cx);

    press("enter", cx);

    assert_eq!(limit(&workspace, LimitKey::RowsPerLoad, cx), 200);
    assert!(changes(&sent).is_empty());
}

#[gpui::test]
fn a_copy_over_the_x11_size_gets_its_note(cx: &mut TestAppContext) {
    let (_, _, cx) = launch_on(FakeCore::new(), cx);
    open_limits(cx);
    assert!(!on_screen("limit-note-copy_mb", cx));

    type_in("limit-copy_mb", "16", cx);
    press("enter", cx);

    assert!(on_screen("limit-note-copy_mb", cx));
}

#[gpui::test]
fn the_filter_leaves_only_what_matches(cx: &mut TestAppContext) {
    let (_, _, cx) = launch_on(FakeCore::new(), cx);
    open_limits(cx);

    type_in("limits-filter", "history", cx);

    assert!(on_screen("limit-history_days", cx));
    assert!(!on_screen("limit-rows_per_load", cx));

    type_in("limits-filter", "nothing at all", cx);
    assert!(on_screen("limits-no-match", cx));
}

#[gpui::test]
fn reset_all_returns_every_default_and_back_returns_to_the_settings(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    open_limits(cx);
    for (field, text) in [("limit-rows_per_load", "300"), ("limit-copy_mb", "20")] {
        type_in(field, text, cx);
        press("enter", cx);
    }

    click("limits-reset-all", cx);

    let in_force = workspace.read_with(cx, |workspace, cx| workspace.limits(cx));
    assert_eq!(in_force, Limits::default());

    click("limits-back", cx);
    assert!(on_screen("settings-limits", cx));
}

#[gpui::test]
fn lowering_a_history_limit_under_the_entries_asks_first(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::with_generated_history(150), cx);
    open_limits(cx);

    type_in("limit-history_entries", "100", cx);
    press("enter", cx);
    assert!(changes(&sent).is_empty(), "nothing before the answer");

    press("escape", cx);
    assert_eq!(limit(&workspace, LimitKey::HistoryEntries, cx), 10_000);
    assert!(changes(&sent).is_empty());

    type_in("limit-history_entries", "100", cx);
    press("enter", cx);
    press("enter", cx);
    assert!(changes(&sent).is_empty(), "an unaimed Enter cancels");

    type_in("limit-history_entries", "100", cx);
    press("enter", cx);
    confirm_alert(cx);

    assert_eq!(changes(&sent), [(LimitKey::HistoryEntries, 100)]);
    assert_eq!(limit(&workspace, LimitKey::HistoryEntries, cx), 100);
}

#[gpui::test]
fn lowering_a_history_limit_that_deletes_nothing_does_not_ask(cx: &mut TestAppContext) {
    let (_, sent, cx) = launch_on(FakeCore::with_history(), cx);
    open_limits(cx);

    type_in("limit-history_entries", "100", cx);
    press("enter", cx);

    assert_eq!(changes(&sent), [(LimitKey::HistoryEntries, 100)]);
}

#[gpui::test]
fn the_page_opens_in_portuguese_too(cx: &mut TestAppContext) {
    let (_, _, cx) = launch_on(FakeCore::new(), cx);
    cx.update(|_, _| crate::i18n::set_locale(crate::i18n::PORTUGUESE));

    open_limits(cx);

    assert!(on_screen("limit-rows_per_load", cx));
    assert_eq!(crate::i18n::text("limits.title"), "Limites");
}

#[test]
fn every_key_group_and_unit_has_a_text_in_both_languages() {
    for locale in [crate::i18n::ENGLISH, crate::i18n::PORTUGUESE] {
        crate::i18n::set_locale(locale);
        for spec in dbased_commands::LIMIT_SPECS.iter() {
            let texts = [
                crate::limits_page::texts::name(spec.key),
                crate::limits_page::texts::group(spec.group),
                crate::limits_page::texts::unit(spec.unit),
            ];
            for text in texts {
                assert!(!text.starts_with("limits."), "{locale}: {text}");
            }
        }
    }
}
