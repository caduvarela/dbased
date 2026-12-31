use super::*;

const RULES: Rules = Rules {
    delay: Duration::from_secs(2),
    limit: 20,
};

fn seconds(count: u64) -> Duration {
    Duration::from_secs(count)
}

fn observed(key: TaskKey, kind: TaskKind) -> Observed {
    Observed {
        key,
        kind,
        place: Place::Tab(TabId(1)),
        at: "Sample · Query 1".to_string(),
        cancelling: false,
        quiet: false,
        over: false,
    }
}

fn run(request: u64) -> Observed {
    observed(TaskKey::Run(RequestId(request)), TaskKind::Query)
}

fn export(request: u64, over: bool) -> Observed {
    let mut one = observed(TaskKey::Export(RequestId(request)), TaskKind::Export);
    one.over = over;
    one
}

fn look(model: &mut BackgroundModel, observed: Vec<Observed>, at: Instant) -> Vec<RequestId> {
    model.observe(observed, at, RULES, |_| Some(TaskPhase::Completed))
}

#[test]
fn work_is_listed_only_once_it_is_old_enough() {
    let mut model = BackgroundModel::default();
    let start = Instant::now();
    look(&mut model, vec![run(1)], start);

    assert_eq!(model.summary(start + seconds(1), RULES.delay), None);
    assert_eq!(model.next_due(start, RULES.delay), Some(start + seconds(2)));
    assert_eq!(
        model.summary(start + seconds(2), RULES.delay),
        Some(Summary::Running(1))
    );
    assert_eq!(model.next_due(start + seconds(2), RULES.delay), None);
}

#[test]
fn a_short_run_leaves_nothing_behind() {
    let mut model = BackgroundModel::default();
    let start = Instant::now();
    look(&mut model, vec![run(1)], start);
    look(&mut model, Vec::new(), start + seconds(1));

    assert!(model.listed(start + seconds(9), RULES.delay).is_empty());
    assert_eq!(model.summary(start + seconds(9), RULES.delay), None);
}

#[test]
fn the_run_on_screen_does_not_count_and_counts_again_when_left() {
    let mut model = BackgroundModel::default();
    let start = Instant::now();
    let mut shown = run(1);
    shown.quiet = true;
    look(&mut model, vec![shown.clone()], start);
    assert_eq!(model.summary(start + seconds(5), RULES.delay), None);

    look(&mut model, vec![run(1)], start + seconds(5));
    assert_eq!(
        model.summary(start + seconds(5), RULES.delay),
        Some(Summary::Running(1))
    );
    let elapsed = model.listed(start + seconds(5), RULES.delay)[0].elapsed(start + seconds(5));
    assert_eq!(elapsed, seconds(5));

    look(&mut model, vec![shown], start + seconds(6));
    assert_eq!(model.summary(start + seconds(6), RULES.delay), None);
}

#[test]
fn an_export_is_kept_however_quick_it_was() {
    let mut model = BackgroundModel::default();
    let start = Instant::now();
    look(&mut model, vec![export(1, true)], start);
    look(&mut model, vec![export(1, true)], start + seconds(1));

    assert_eq!(model.listed(start, RULES.delay).len(), 1);
    assert_eq!(
        model.summary(start, RULES.delay),
        Some(Summary::ExportFinished)
    );
    model.open();
    assert_eq!(model.summary(start, RULES.delay), None);
}

#[test]
fn a_failure_is_said_until_the_list_is_opened() {
    let mut model = BackgroundModel::default();
    let start = Instant::now();
    look(&mut model, vec![export(1, false), export(2, false)], start);
    model.observe(Vec::new(), start, RULES, |task| {
        Some(match task.key {
            TaskKey::Export(RequestId(2)) => TaskPhase::failed("disk full\nsecond line"),
            _ => TaskPhase::Completed,
        })
    });

    assert_eq!(model.summary(start, RULES.delay), Some(Summary::Failed(1)));
    let failed = model
        .listed(start, RULES.delay)
        .iter()
        .any(|task| task.phase == TaskPhase::Failed("disk full".to_string()));
    assert!(failed);
    model.open();
    model.close(RULES.limit);
    assert_eq!(model.summary(start, RULES.delay), None);
}

#[test]
fn a_cancelled_task_is_not_news() {
    let mut model = BackgroundModel::default();
    let start = Instant::now();
    look(&mut model, vec![run(1)], start);
    model.observe(Vec::new(), start + seconds(3), RULES, |_| {
        Some(TaskPhase::Cancelled)
    });

    assert_eq!(model.listed(start, RULES.delay).len(), 1);
    assert_eq!(model.summary(start, RULES.delay), None);
}

#[test]
fn only_the_newest_finished_tasks_are_kept() {
    let mut model = BackgroundModel::default();
    let start = Instant::now();
    let rules = Rules { limit: 2, ..RULES };
    for request in 1..=4 {
        let at = start + seconds(request * 10);
        model.observe(vec![run(request)], at, rules, |_| None);
        model.observe(Vec::new(), at + seconds(3), rules, |_| {
            Some(TaskPhase::Completed)
        });
    }

    let kept: Vec<TaskKey> = model
        .listed(start, rules.delay)
        .iter()
        .map(|task| task.key)
        .collect();
    assert_eq!(
        kept,
        [TaskKey::Run(RequestId(4)), TaskKey::Run(RequestId(3))]
    );
}

#[test]
fn an_unseen_export_is_not_dropped_before_it_was_read() {
    let mut model = BackgroundModel::default();
    let start = Instant::now();
    let rules = Rules { limit: 0, ..RULES };
    let dropped = model.observe(vec![export(1, true)], start, rules, |_| {
        Some(TaskPhase::Completed)
    });
    assert!(dropped.is_empty());

    model.open();
    assert_eq!(model.listed(start, rules.delay).len(), 1);
    assert_eq!(model.close(rules.limit), [RequestId(1)]);
    assert!(model.listed(start, rules.delay).is_empty());
}

#[test]
fn clear_forgets_what_ended_and_keeps_what_runs() {
    let mut model = BackgroundModel::default();
    let start = Instant::now();
    look(&mut model, vec![export(1, true), run(2)], start);

    assert_eq!(model.clear(), [RequestId(1)]);
    assert_eq!(model.listed(start + seconds(2), RULES.delay).len(), 1);
}

#[test]
fn a_refusal_that_arrives_late_still_makes_the_connection_a_failure() {
    let mut model = BackgroundModel::default();
    let start = Instant::now();
    let connecting = observed(TaskKey::Connect(ConnectionId(1)), TaskKind::Connect);
    look(&mut model, vec![connecting], start);
    model.observe(Vec::new(), start + seconds(3), RULES, |_| {
        Some(TaskPhase::Cancelled)
    });
    model.connect_failed(ConnectionId(1), "refused");

    assert_eq!(model.summary(start, RULES.delay), Some(Summary::Failed(1)));
}

#[test]
fn durations_read_as_a_clock() {
    assert_eq!(duration_text(seconds(0)), "0:00");
    assert_eq!(duration_text(seconds(42)), "0:42");
    assert_eq!(duration_text(seconds(725)), "12:05");
    assert_eq!(duration_text(seconds(3727)), "1:02:07");
}
