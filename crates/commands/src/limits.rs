//! The numbers a user may change (docs/PROJECT.md Part 24). `LIMIT_SPECS` is the one table the
//! config file, the settings page and the tests are made from. Adding a number is one variant
//! of `LimitKey` and one row of the table.

use std::time::Duration;

/// The section of the config file that holds them.
pub const LIMITS_TABLE: &str = "limits";

const MEGABYTE: u64 = 1024 * 1024;
const KILOBYTE: u64 = 1024;
const DAY_SECONDS: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LimitKey {
    RowsPerLoad,
    CellCharacters,
    CopyMb,
    MaxRows,
    MaxResultMb,
    RowsPerQuery,
    LoadAllAskRows,
    PauseSeconds,
    HistoryDays,
    HistoryEntries,
    HistoryMb,
    HistoryEntryKb,
    ClosedTabs,
    SavedTabMb,
    Cursors,
    SearchResults,
    Suggestions,
    SuggestionRows,
    IndexedObjects,
    ConnectSeconds,
    ViewerLoadMb,
    ViewerLoadAllMb,
    ViewerFormatMb,
    ViewerLines,
    ViewerImageMegapixels,
    SshKeepaliveSeconds,
    TransactionReminderMinutes,
    TransactionCancelWaitSeconds,
    IdleMinutes,
    ServerKeepaliveSeconds,
    BackSteps,
    TreeObjects,
    BackgroundSeconds,
    FinishedTasks,
    UpdateCheckHours,
    UpdateMb,
}

/// Where the settings page lists a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitGroup {
    Results,
    History,
    EditorAndSearch,
    Connections,
    ValueViewer,
    BackgroundAndUpdates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitUnit {
    Rows,
    Characters,
    Megabytes,
    Kilobytes,
    Days,
    Entries,
    Tabs,
    Results,
    Suggestions,
    Names,
    Seconds,
    Lines,
    Megapixels,
    Minutes,
    Cursors,
    Steps,
    Hours,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitSpec {
    pub key: LimitKey,
    /// The key in the config file.
    pub name: &'static str,
    pub group: LimitGroup,
    pub unit: LimitUnit,
    pub default: u64,
    pub min: u64,
    pub max: u64,
}

macro_rules! specs {
    ($(($key:ident, $name:literal, $group:ident, $unit:ident, $default:literal, $min:literal, $max:literal),)*) => {
        &[$(LimitSpec {
            key: LimitKey::$key,
            name: $name,
            group: LimitGroup::$group,
            unit: LimitUnit::$unit,
            default: $default,
            min: $min,
            max: $max,
        },)*]
    };
}

// @NOTE: in the order of `LimitKey`, which indexes it; a test checks that.
#[rustfmt::skip]
pub const LIMIT_SPECS: &[LimitSpec] = specs![
    (RowsPerLoad, "rows_per_load", Results, Rows, 200, 50, 5_000),
    (CellCharacters, "cell_characters", Results, Characters, 512, 64, 4_096),
    (CopyMb, "copy_mb", Results, Megabytes, 10, 1, 100),
    (MaxRows, "max_rows", Results, Rows, 200_000, 1_000, 5_000_000),
    (MaxResultMb, "max_result_mb", Results, Megabytes, 512, 16, 8_192),
    (RowsPerQuery, "rows_per_query", Results, Rows, 1_000, 50, 100_000),
    (LoadAllAskRows, "load_all_ask_rows", Results, Rows, 50_000, 1_000, 5_000_000),
    (PauseSeconds, "pause_seconds", Results, Seconds, 30, 0, 3_600),
    (HistoryDays, "history_days", History, Days, 90, 1, 3_650),
    (HistoryEntries, "history_entries", History, Entries, 10_000, 100, 1_000_000),
    (HistoryMb, "history_mb", History, Megabytes, 50, 1, 2_000),
    (HistoryEntryKb, "history_entry_kb", History, Kilobytes, 256, 1, 4_096),
    (ClosedTabs, "closed_tabs", EditorAndSearch, Tabs, 10, 0, 100),
    (SavedTabMb, "saved_tab_mb", EditorAndSearch, Megabytes, 5, 1, 50),
    (Cursors, "cursors", EditorAndSearch, Cursors, 500, 10, 10_000),
    (SearchResults, "search_results", EditorAndSearch, Results, 50, 10, 500),
    (Suggestions, "suggestions", EditorAndSearch, Suggestions, 100, 10, 1_000),
    (SuggestionRows, "suggestion_rows", EditorAndSearch, Rows, 8, 4, 20),
    (IndexedObjects, "indexed_objects", EditorAndSearch, Names, 100_000, 1_000, 1_000_000),
    (ConnectSeconds, "connect_seconds", Connections, Seconds, 15, 1, 300),
    (ViewerLoadMb, "viewer_load_mb", ValueViewer, Megabytes, 8, 1, 64),
    (ViewerLoadAllMb, "viewer_load_all_mb", ValueViewer, Megabytes, 64, 8, 256),
    (ViewerFormatMb, "viewer_format_mb", ValueViewer, Megabytes, 8, 1, 64),
    (ViewerLines, "viewer_lines", ValueViewer, Lines, 5_000, 500, 50_000),
    (ViewerImageMegapixels, "viewer_image_megapixels", ValueViewer, Megapixels, 50, 1, 100),
    (SshKeepaliveSeconds, "ssh_keepalive_seconds", Connections, Seconds, 15, 0, 600),
    (TransactionReminderMinutes, "transaction_reminder_minutes", Connections, Minutes, 10, 0, 1_440),
    (TransactionCancelWaitSeconds, "transaction_cancel_wait_seconds", Connections, Seconds, 60, 5, 3_600),
    (IdleMinutes, "idle_minutes", Connections, Minutes, 5, 0, 1_440),
    (ServerKeepaliveSeconds, "server_keepalive_seconds", Connections, Seconds, 60, 0, 3_600),
    (BackSteps, "back_steps", Results, Steps, 10, 1, 50),
    (TreeObjects, "tree_objects", EditorAndSearch, Names, 10_000, 100, 100_000),
    (BackgroundSeconds, "background_seconds", BackgroundAndUpdates, Seconds, 2, 0, 60),
    (FinishedTasks, "finished_tasks", BackgroundAndUpdates, Entries, 20, 0, 200),
    (UpdateCheckHours, "update_check_hours", BackgroundAndUpdates, Hours, 24, 6, 720),
    (UpdateMb, "update_mb", BackgroundAndUpdates, Megabytes, 200, 50, 1_000),
];

impl LimitKey {
    pub fn spec(self) -> &'static LimitSpec {
        &LIMIT_SPECS[self as usize]
    }
}

/// What the config file holds under one key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileValue {
    Missing,
    Integer(i64),
    /// Text, a decimal, a list: anything that is not a whole number.
    Other,
}

/// A key of the file that is not used as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Correction {
    pub key: LimitKey,
    pub in_force: u64,
}

/// The values in force. Every one is within its range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    values: [u64; LIMIT_SPECS.len()],
}

impl Default for Limits {
    fn default() -> Self {
        let mut values = [0; LIMIT_SPECS.len()];
        for (value, spec) in values.iter_mut().zip(LIMIT_SPECS) {
            *value = spec.default;
        }
        Self { values }
    }
}

impl Limits {
    /// Reads every key: a missing one is its default, one out of range is the nearest valid
    /// value, and one of another type is the default.
    pub fn read(mut lookup: impl FnMut(&str) -> FileValue) -> (Self, Vec<Correction>) {
        let mut limits = Self::default();
        let mut corrections = Vec::new();
        for spec in LIMIT_SPECS {
            let found = match lookup(spec.name) {
                FileValue::Missing => continue,
                FileValue::Integer(number) => Some(number),
                FileValue::Other => None,
            };
            if let Some(number) = found {
                // @NOTE: a negative number is below every range.
                limits.set(spec.key, u64::try_from(number).unwrap_or(0));
            }
            let in_force = limits.get(spec.key);
            if found.and_then(|number| u64::try_from(number).ok()) != Some(in_force) {
                corrections.push(Correction {
                    key: spec.key,
                    in_force,
                });
            }
        }
        (limits, corrections)
    }

    pub fn get(&self, key: LimitKey) -> u64 {
        self.values[key as usize]
    }

    /// The value as a length or a number of items.
    pub fn count(&self, key: LimitKey) -> usize {
        usize::try_from(self.get(key)).unwrap_or(usize::MAX)
    }

    /// Clamps to the range.
    pub fn set(&mut self, key: LimitKey, value: u64) {
        let spec = key.spec();
        self.values[key as usize] = value.clamp(spec.min, spec.max);
    }

    pub fn with(mut self, key: LimitKey, value: u64) -> Self {
        self.set(key, value);
        self
    }

    /// The keys whose value differs from `other`, with the value held here.
    pub fn changes_from(&self, other: &Self) -> Vec<(LimitKey, u64)> {
        LIMIT_SPECS
            .iter()
            .map(|spec| spec.key)
            .filter(|key| self.get(*key) != other.get(*key))
            .map(|key| (key, self.get(key)))
            .collect()
    }

    /// Whether going from `old` to these values deletes entries of the history.
    pub fn lowers_history(&self, old: &Self) -> bool {
        [
            LimitKey::HistoryDays,
            LimitKey::HistoryEntries,
            LimitKey::HistoryMb,
        ]
        .into_iter()
        .any(|key| self.get(key) < old.get(key))
    }

    pub fn copy_bytes(&self) -> u64 {
        self.get(LimitKey::CopyMb) * MEGABYTE
    }

    pub fn max_result_bytes(&self) -> usize {
        usize::try_from(self.get(LimitKey::MaxResultMb) * MEGABYTE).unwrap_or(usize::MAX)
    }

    /// How long a paused statement stays open (docs/PROJECT.md 26.1); zero never pauses one.
    pub fn pause_time(&self) -> Duration {
        Duration::from_secs(self.get(LimitKey::PauseSeconds))
    }

    pub fn saved_tab_bytes(&self) -> usize {
        self.count(LimitKey::SavedTabMb) * MEGABYTE as usize
    }

    pub fn history_age(&self) -> Duration {
        Duration::from_secs(self.get(LimitKey::HistoryDays) * DAY_SECONDS)
    }

    pub fn history_bytes(&self) -> u64 {
        self.get(LimitKey::HistoryMb) * MEGABYTE
    }

    pub fn history_entry_bytes(&self) -> usize {
        self.count(LimitKey::HistoryEntryKb) * KILOBYTE as usize
    }

    /// What the value viewer loads of a cell by itself.
    pub fn viewer_load_bytes(&self) -> u64 {
        self.get(LimitKey::ViewerLoadMb) * MEGABYTE
    }

    /// The most a cell is loaded to be shown; past it there is only Save.
    pub fn viewer_load_all_bytes(&self) -> u64 {
        self.get(LimitKey::ViewerLoadAllMb) * MEGABYTE
    }

    /// The most a value may grow to when it is formatted, unpacked or decoded.
    pub fn viewer_format_bytes(&self) -> usize {
        self.count(LimitKey::ViewerFormatMb) * MEGABYTE as usize
    }

    /// Where a grid's texts are cut: always more than the characters a cell draws.
    pub fn cell_bytes(&self) -> usize {
        self.count(LimitKey::CellCharacters) * 4 + 4
    }

    /// How long a cancelled statement is waited for while a transaction holds the user's work.
    pub fn cancel_wait(&self) -> Duration {
        Duration::from_secs(self.get(LimitKey::TransactionCancelWaitSeconds))
    }

    /// How long a connection nobody uses stays open (docs/PROJECT.md Part 31).
    pub fn idle_time(&self) -> Option<Duration> {
        let minutes = self.get(LimitKey::IdleMinutes);
        (minutes > 0).then(|| Duration::from_secs(minutes * 60))
    }

    /// How long a server waits before it asks whether a silent client is still there.
    pub fn server_keepalive(&self) -> Option<Duration> {
        let seconds = self.get(LimitKey::ServerKeepaliveSeconds);
        (seconds > 0).then(|| Duration::from_secs(seconds))
    }

    /// The most a new version may weigh.
    pub fn update_bytes(&self) -> u64 {
        self.get(LimitKey::UpdateMb) * MEGABYTE
    }

    pub fn connect_timeout(&self) -> Duration {
        Duration::from_secs(self.get(LimitKey::ConnectSeconds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_one(name: &str, value: FileValue) -> (Limits, Vec<Correction>) {
        Limits::read(|asked| {
            if asked == name {
                value
            } else {
                FileValue::Missing
            }
        })
    }

    #[test]
    fn the_table_is_indexed_by_its_keys_and_its_defaults_are_in_range() {
        for (position, spec) in LIMIT_SPECS.iter().enumerate() {
            assert_eq!(spec.key as usize, position, "{}", spec.name);
            assert!(
                (spec.min..=spec.max).contains(&spec.default),
                "{}",
                spec.name
            );
        }
    }

    #[test]
    fn a_missing_key_is_its_default() {
        let (limits, corrections) = Limits::read(|_| FileValue::Missing);

        assert_eq!(limits, Limits::default());
        assert!(corrections.is_empty());
        for spec in LIMIT_SPECS {
            assert_eq!(limits.get(spec.key), spec.default, "{}", spec.name);
        }
    }

    #[test]
    fn a_value_out_of_range_or_of_another_type_is_replaced_and_told() {
        for spec in LIMIT_SPECS {
            let low = i64::try_from(spec.min).unwrap() - 1;
            let high = i64::try_from(spec.max).unwrap() + 1;
            for (found, in_force) in [
                (FileValue::Integer(low), spec.min),
                (FileValue::Integer(high), spec.max),
                (FileValue::Integer(i64::MIN), spec.min),
                (FileValue::Other, spec.default),
            ] {
                let (limits, corrections) = read_one(spec.name, found);

                assert_eq!(limits.get(spec.key), in_force, "{} {found:?}", spec.name);
                let key = spec.key;
                assert_eq!(corrections, [Correction { key, in_force }], "{found:?}");
            }
        }
    }

    #[test]
    fn both_ends_of_a_range_are_used_as_written() {
        for spec in LIMIT_SPECS {
            for edge in [spec.min, spec.max] {
                let found = FileValue::Integer(i64::try_from(edge).unwrap());

                let (limits, corrections) = read_one(spec.name, found);

                assert_eq!(limits.get(spec.key), edge, "{}", spec.name);
                assert!(corrections.is_empty(), "{}", spec.name);
            }
        }
    }

    #[test]
    fn only_a_lower_history_limit_deletes_entries() {
        let old = Limits::default();

        assert!(old.with(LimitKey::HistoryDays, 30).lowers_history(&old));
        assert!(!old.with(LimitKey::HistoryMb, 100).lowers_history(&old));
        assert!(!old.with(LimitKey::HistoryEntryKb, 1).lowers_history(&old));
        assert!(!old.with(LimitKey::MaxRows, 1_000).lowers_history(&old));
    }
}
