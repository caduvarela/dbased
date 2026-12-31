use std::time::{Duration, Instant};

use dbased_commands::{
    LimitKey, Limits, RequestId, SavedEditor, SavedPane, SavedSide, SavedTab, SavedTabId,
    SessionLayout, SplitDirection,
};

use super::SaveFailure;
use super::*;

const FIRST: SavedTabId = SavedTabId(1);
const SECOND: SavedTabId = SavedTabId(2);

fn editor(id: SavedTabId, cursor: usize) -> SavedEditor {
    SavedEditor {
        parameters: Vec::new(),
        asks_parameters: true,
        id,
        connection: None,
        number: id.0,
        name: None,
        file: None,
        file_stamp: None,
        anchor: cursor,
        cursor,
        scroll: (0.0, 0.0),
    }
}

fn layout(ids: &[SavedTabId]) -> SessionLayout {
    let tabs = ids
        .iter()
        .map(|id| SavedTab::Editor(editor(*id, 0)))
        .collect();
    SessionLayout {
        tabs,
        ..SessionLayout::default()
    }
}

fn milliseconds(count: u64) -> Duration {
    Duration::from_millis(count)
}

#[test]
fn typing_is_due_after_a_pause_and_never_later_than_two_seconds() {
    let mut schedule = SaveSchedule::default();
    let start = Instant::now();
    let text = Change::Text { large: false };

    schedule.mark(text, start);
    assert_eq!(schedule.due(), Some(start + milliseconds(500)));

    for tick in 1..=9 {
        schedule.mark(text, start + milliseconds(tick * 300));
    }

    assert_eq!(schedule.due(), Some(start + milliseconds(2000)));
}

#[test]
fn a_large_text_may_wait_ten_seconds_and_a_view_change_five() {
    let mut schedule = SaveSchedule::default();
    let start = Instant::now();
    let large = Change::Text { large: true };
    for tick in 0..30 {
        schedule.mark(large, start + milliseconds(tick * 400));
    }
    assert_eq!(schedule.due(), Some(start + milliseconds(10_000)));

    schedule.clear();
    schedule.mark(Change::View, start);
    assert_eq!(schedule.due(), Some(start + milliseconds(5000)));
    schedule.flush(start + milliseconds(100));
    assert_eq!(schedule.due(), Some(start + milliseconds(100)));
}

#[test]
fn only_one_save_is_in_flight_and_what_changed_meanwhile_goes_next() {
    let mut tracker = SessionTracker::new(true);
    let now = Instant::now();
    tracker.text_changed(FIRST, 10, now);
    let plan = tracker.plan(layout(&[FIRST])).expect("a first save");
    assert_eq!(plan.texts, [FIRST]);
    tracker.started(RequestId(1), plan);

    tracker.text_changed(FIRST, 11, now);
    assert_eq!(tracker.due(), None);

    assert!(tracker.completed(RequestId(1)));
    assert!(tracker.due().is_some());
    let next = tracker.plan(layout(&[FIRST])).expect("the newer text");
    assert_eq!(next.texts, [FIRST]);
}

#[test]
fn every_named_editor_the_core_does_not_hold_sends_a_text_once() {
    let mut tracker = SessionTracker::new(true);
    tracker.restored(layout(&[FIRST]), [FIRST]);

    let plan = tracker
        .plan(layout(&[FIRST, SECOND]))
        .expect("a new tab is saved");
    assert_eq!(plan.texts, [SECOND]);
    tracker.started(RequestId(1), plan);
    tracker.completed(RequestId(1));

    assert_eq!(tracker.plan(layout(&[FIRST, SECOND])), None);
}

#[test]
fn a_failed_save_sends_its_texts_again_and_retries_after_thirty_seconds() {
    let mut tracker = SessionTracker::new(true);
    let now = Instant::now();
    tracker.text_changed(FIRST, 1, now);
    let plan = tracker.plan(layout(&[FIRST])).expect("a save");
    tracker.started(RequestId(1), plan);

    assert!(tracker.failed(RequestId(1), SaveFailure::Internal, now));

    assert_eq!(tracker.failure(), Some(SaveFailure::Internal));
    assert_eq!(tracker.due(), Some(now + Duration::from_secs(30)));
    let again = tracker.plan(layout(&[FIRST])).expect("the same save");
    assert_eq!(again.texts, [FIRST]);
}

#[test]
fn an_oversized_text_is_sent_empty_once_and_then_not_at_all() {
    let mut tracker = SessionTracker::new(true);
    let length = Limits::default().saved_tab_bytes() + 1;
    assert_eq!(tracker.text_to_send(FIRST, length), TextToSend::Empty);

    let plan = tracker.plan(layout(&[FIRST])).expect("a save");
    tracker.started(RequestId(1), plan);
    tracker.completed(RequestId(1));

    assert_eq!(tracker.text_to_send(FIRST, length), TextToSend::Nothing);
    assert_eq!(
        tracker.text_to_send(FIRST, Limits::default().saved_tab_bytes()),
        TextToSend::Whole
    );
}

#[test]
fn the_last_save_repeats_the_texts_still_in_flight() {
    let mut tracker = SessionTracker::new(true);
    tracker.text_changed(FIRST, 1, Instant::now());
    let plan = tracker.plan(layout(&[FIRST])).expect("a save");
    tracker.started(RequestId(1), plan);

    let last = tracker.last_plan(layout(&[FIRST])).expect("a last save");

    assert_eq!(last.texts, [FIRST]);
}

#[test]
fn moving_the_cursor_is_a_view_change_and_opening_a_tab_is_not() {
    let mut tracker = SessionTracker::new(true);
    tracker.restored(layout(&[FIRST]), [FIRST]);
    let now = Instant::now();

    let mut moved = layout(&[FIRST]);
    moved.tabs = vec![SavedTab::Editor(editor(FIRST, 4))];
    tracker.observe(moved, now);
    assert_eq!(tracker.due(), Some(now + Duration::from_secs(5)));

    tracker.observe(layout(&[FIRST, SECOND]), now);
    assert_eq!(tracker.due(), Some(now + milliseconds(500)));
}

#[test]
fn the_last_ten_closed_tabs_with_text_come_back_newest_first() {
    let mut tracker = SessionTracker::new(true);
    for number in 1..=12 {
        tracker.close(ClosedTab {
            editor: editor(SavedTabId(number), 0),
            text: "select 1".into(),
        });
    }
    tracker.close(ClosedTab {
        editor: editor(SavedTabId(13), 0),
        text: "".into(),
    });

    assert_eq!(tracker.closed().len(), 10);
    let newest = tracker.reopen().map(|closed| closed.editor.id);
    assert_eq!(newest, Some(SavedTabId(12)));
}

#[test]
fn turned_off_nothing_is_planned_and_turned_on_everything_is_sent_again() {
    let mut tracker = SessionTracker::new(true);
    tracker.restored(layout(&[FIRST]), [FIRST]);
    let now = Instant::now();

    tracker.set_saving(false, now);
    tracker.text_changed(FIRST, 1, now);
    assert_eq!(tracker.due(), None);
    assert_eq!(tracker.plan(layout(&[FIRST])), None);

    tracker.set_saving(true, now);
    assert_eq!(tracker.due(), Some(now));
    let plan = tracker.plan(layout(&[FIRST])).expect("a save");
    assert_eq!(plan.texts, [FIRST]);
}

#[test]
fn fewer_closed_tabs_forget_the_oldest_and_none_keeps_none() {
    let mut tracker = SessionTracker::new(true);
    for id in 1..=3 {
        tracker.close(ClosedTab {
            editor: editor(SavedTabId(id), 0),
            text: "select 1".into(),
        });
    }

    tracker.set_limits(Limits::default().with(LimitKey::ClosedTabs, 2));
    let kept: Vec<_> = tracker.closed().iter().map(|tab| tab.editor.id).collect();
    assert_eq!(kept, [SavedTabId(3), SavedTabId(2)]);

    tracker.set_limits(Limits::default().with(LimitKey::ClosedTabs, 0));
    assert!(tracker.closed().is_empty());
}

#[test]
fn the_longest_saved_text_follows_the_limit() {
    let mut tracker = SessionTracker::new(true);
    let two_megabytes = 2 * 1024 * 1024;

    tracker.set_limits(Limits::default().with(LimitKey::SavedTabMb, 1));
    assert_eq!(
        tracker.text_to_send(FIRST, two_megabytes),
        TextToSend::Empty
    );

    tracker.set_limits(Limits::default().with(LimitKey::SavedTabMb, 2));
    assert_eq!(
        tracker.text_to_send(FIRST, two_megabytes),
        TextToSend::Whole
    );
}

#[test]
fn dragging_a_divider_is_saved_as_late_as_a_scroll_and_moving_a_tab_sooner() {
    let split = |share: f32, first: Vec<usize>, second: Vec<usize>| {
        let side = |share, tabs| SavedSide {
            share,
            pane: SavedPane::Group { tabs, active: 0 },
        };
        SessionLayout {
            panes: Some(SavedPane::Split {
                direction: SplitDirection::Row,
                sides: vec![side(share, first), side(1.0 - share, second)],
            }),
            ..layout(&[FIRST, SECOND])
        }
    };
    let now = Instant::now();
    let mut tracker = SessionTracker::new(true);
    tracker.restored(split(0.5, vec![0], vec![1]), [FIRST, SECOND]);

    tracker.observe(split(0.7, vec![0], vec![1]), now);
    assert_eq!(tracker.due(), Some(now + milliseconds(5000)));

    tracker.observe(split(0.7, vec![1], vec![0]), now);
    assert_eq!(tracker.due(), Some(now + milliseconds(500)));
}
