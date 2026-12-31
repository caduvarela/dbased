//! Dates, durations and the facts of a run, written by the UI's language rules.

use std::time::Duration;

use dbased_commands::{ErrorInfo, HistoryEntry, HistoryOutcome, HistoryRows, LocalTime};

use crate::state::format_count;

/// Today shows only the time, other days the date as well.
pub fn time(at: LocalTime, now: Option<LocalTime>) -> String {
    let clock = format!("{:02}:{:02}", at.hour, at.minute);
    let today =
        now.is_some_and(|now| (now.year, now.month, now.day) == (at.year, at.month, at.day));
    if today {
        return clock;
    }
    let date = tr!(
        "history.date",
        year = at.year,
        month = format!("{:02}", at.month),
        day = format!("{:02}", at.day),
    );
    format!("{date} {clock}")
}

fn duration(elapsed: Duration) -> String {
    let milliseconds = elapsed.as_millis();
    if milliseconds < 1_000 {
        return tr!("history.milliseconds", count = milliseconds);
    }
    let tenths = (milliseconds + 50) / 100;
    tr!(
        "history.seconds",
        whole = format_count((tenths / 10) as u64),
        tenth = tenths % 10,
    )
}

/// The one line of facts of a run that did not fail.
pub fn facts(entry: &HistoryEntry) -> String {
    let mut facts = Vec::new();
    facts.extend(entry.database.clone());
    match entry.outcome {
        HistoryOutcome::Cancelled { statement } if entry.statements > 1 => facts.push(tr!(
            "history.cancelled_at",
            statement = statement,
            count = entry.statements,
        )),
        HistoryOutcome::Cancelled { .. } => facts.push(tr!("history.cancelled")),
        _ if entry.statements > 1 => {
            facts.push(tr_count!("history.statements", entry.statements));
        }
        _ => {}
    }
    facts.extend(entry.rows.map(|rows| match rows {
        HistoryRows::Returned(count) => tr_count!("result.rows", count),
        HistoryRows::Affected(count) => tr_count!("history.affected", count),
    }));
    facts.push(duration(entry.elapsed));
    if entry.run_count > 1 {
        facts.push(tr_count!("history.run_times", entry.run_count));
    }
    facts.join(" · ")
}

/// What a failed run says instead: where it stopped, in a script, and the message.
pub fn failure(entry: &HistoryEntry) -> Option<String> {
    let HistoryOutcome::Failed { statement, message } = &entry.outcome else {
        return None;
    };
    if entry.statements == 1 {
        return Some(message.clone());
    }
    Some(tr!(
        "history.stopped_at",
        statement = statement,
        count = entry.statements,
        message = message,
    ))
}

/// Why the entries are still there although the history was turned off (20.6).
pub fn leftover(error: &ErrorInfo) -> String {
    let reason = crate::i18n::error_message(error);
    tr!("history.leftover", reason = reason)
}
