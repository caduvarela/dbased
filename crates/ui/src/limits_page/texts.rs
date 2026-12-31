//! The words of the Limits page, per key, group and unit.

use dbased_commands::{LimitGroup, LimitKey, LimitUnit};

use crate::i18n;

pub fn name(key: LimitKey) -> &'static str {
    i18n::text(match key {
        LimitKey::RowsPerLoad => "limits.name.rows_per_load",
        LimitKey::CellCharacters => "limits.name.cell_characters",
        LimitKey::CopyMb => "limits.name.copy_mb",
        LimitKey::MaxRows => "limits.name.max_rows",
        LimitKey::MaxResultMb => "limits.name.max_result_mb",
        LimitKey::RowsPerQuery => "limits.name.rows_per_query",
        LimitKey::LoadAllAskRows => "limits.name.load_all_ask_rows",
        LimitKey::PauseSeconds => "limits.name.pause_seconds",
        LimitKey::HistoryDays => "limits.name.history_days",
        LimitKey::HistoryEntries => "limits.name.history_entries",
        LimitKey::HistoryMb => "limits.name.history_mb",
        LimitKey::HistoryEntryKb => "limits.name.history_entry_kb",
        LimitKey::ClosedTabs => "limits.name.closed_tabs",
        LimitKey::SavedTabMb => "limits.name.saved_tab_mb",
        LimitKey::Cursors => "limits.name.cursors",
        LimitKey::SearchResults => "limits.name.search_results",
        LimitKey::Suggestions => "limits.name.suggestions",
        LimitKey::SuggestionRows => "limits.name.suggestion_rows",
        LimitKey::IndexedObjects => "limits.name.indexed_objects",
        LimitKey::ConnectSeconds => "limits.name.connect_seconds",
        LimitKey::ViewerLoadMb => "limits.name.viewer_load_mb",
        LimitKey::ViewerLoadAllMb => "limits.name.viewer_load_all_mb",
        LimitKey::ViewerFormatMb => "limits.name.viewer_format_mb",
        LimitKey::ViewerLines => "limits.name.viewer_lines",
        LimitKey::ViewerImageMegapixels => "limits.name.viewer_image_megapixels",
        LimitKey::SshKeepaliveSeconds => "limits.name.ssh_keepalive_seconds",
        LimitKey::TransactionCancelWaitSeconds => "limits.name.transaction_cancel_wait_seconds",
        LimitKey::IdleMinutes => "limits.name.idle_minutes",
        LimitKey::ServerKeepaliveSeconds => "limits.name.server_keepalive_seconds",
        LimitKey::TransactionReminderMinutes => "limits.name.transaction_reminder_minutes",
        LimitKey::BackSteps => "limits.name.back_steps",
        LimitKey::TreeObjects => "limits.name.tree_objects",
        LimitKey::BackgroundSeconds => "limits.name.background_seconds",
        LimitKey::FinishedTasks => "limits.name.finished_tasks",
        LimitKey::UpdateCheckHours => "limits.name.update_check_hours",
        LimitKey::UpdateMb => "limits.name.update_mb",
    })
}

pub fn group(group: LimitGroup) -> &'static str {
    i18n::text(match group {
        LimitGroup::Results => "limits.group.results",
        LimitGroup::History => "limits.group.history",
        LimitGroup::EditorAndSearch => "limits.group.editor",
        LimitGroup::Connections => "limits.group.connections",
        LimitGroup::ValueViewer => "limits.group.viewer",
        LimitGroup::BackgroundAndUpdates => "limits.group.background",
    })
}

pub fn unit(unit: LimitUnit) -> &'static str {
    i18n::text(match unit {
        LimitUnit::Rows => "limits.unit.rows",
        LimitUnit::Characters => "limits.unit.characters",
        LimitUnit::Megabytes => "limits.unit.megabytes",
        LimitUnit::Kilobytes => "limits.unit.kilobytes",
        LimitUnit::Days => "limits.unit.days",
        LimitUnit::Entries => "limits.unit.entries",
        LimitUnit::Tabs => "limits.unit.tabs",
        LimitUnit::Results => "limits.unit.results",
        LimitUnit::Suggestions => "limits.unit.suggestions",
        LimitUnit::Names => "limits.unit.names",
        LimitUnit::Seconds => "limits.unit.seconds",
        LimitUnit::Lines => "limits.unit.lines",
        LimitUnit::Megapixels => "limits.unit.megapixels",
        LimitUnit::Minutes => "limits.unit.minutes",
        LimitUnit::Cursors => "limits.unit.cursors",
        LimitUnit::Steps => "limits.unit.steps",
        LimitUnit::Hours => "limits.unit.hours",
    })
}
