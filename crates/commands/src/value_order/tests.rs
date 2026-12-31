use super::*;

fn ordered(values: Vec<Value>, direction: SortDirection) -> Vec<Value> {
    let rows: Vec<Vec<Value>> = values.iter().map(|value| vec![value.clone()]).collect();
    let arrived: Vec<u32> = (0..rows.len() as u32).collect();
    sorted_order(&rows, Some((0, direction)), &arrived)
        .into_iter()
        .map(|position| values[position as usize].clone())
        .collect()
}

fn texts(values: &[&str]) -> Vec<Value> {
    values
        .iter()
        .map(|text| Value::Text((*text).into()))
        .collect()
}

fn decimals(values: &[&str]) -> Vec<Value> {
    values
        .iter()
        .map(|text| Value::Decimal((*text).into()))
        .collect()
}

fn stamps(values: &[&str]) -> Vec<Value> {
    values
        .iter()
        .map(|text| Value::Timestamp((*text).into()))
        .collect()
}

#[test]
fn numbers_are_compared_as_numbers_and_exactly() {
    let values = decimals(&[
        "10",
        "9",
        "-2",
        "-10.5",
        "NaN",
        "90000000000000000000.000001",
        "90000000000000000000",
        "-Infinity",
        "0.5",
    ]);

    let ascending = ordered(values, SortDirection::Ascending);

    assert_eq!(
        ascending,
        decimals(&[
            "-Infinity",
            "-10.5",
            "-2",
            "0.5",
            "9",
            "10",
            "90000000000000000000",
            "90000000000000000000.000001",
            "NaN",
        ])
    );
}

#[test]
fn integers_floats_and_decimals_share_one_scale() {
    let values = vec![
        Value::Int(3),
        Value::Float(2.5),
        Value::Decimal("2.75".into()),
        Value::Unknown("Infinity".into()),
        Value::Int(-1),
    ];

    let ascending = ordered(values, SortDirection::Ascending);

    assert_eq!(
        ascending,
        vec![
            Value::Int(-1),
            Value::Float(2.5),
            Value::Decimal("2.75".into()),
            Value::Int(3),
            Value::Unknown("Infinity".into()),
        ]
    );
}

#[test]
fn null_is_last_in_both_directions() {
    let values = vec![Value::Null, Value::Int(1), Value::Null, Value::Int(2)];

    let ascending = ordered(values.clone(), SortDirection::Ascending);
    let descending = ordered(values, SortDirection::Descending);

    assert_eq!(ascending[..2], [Value::Int(1), Value::Int(2)]);
    assert_eq!(descending[..2], [Value::Int(2), Value::Int(1)]);
    assert_eq!(ascending[2..], [Value::Null, Value::Null]);
    assert_eq!(descending[2..], [Value::Null, Value::Null]);
}

#[test]
fn text_ignores_case_and_then_is_exact() {
    let ascending = ordered(
        texts(&["b", "B", "a", "C", "a10", "a9"]),
        SortDirection::Ascending,
    );

    assert_eq!(ascending, texts(&["a", "a10", "a9", "B", "b", "C"]));
}

#[test]
fn moments_are_compared_in_time_whatever_their_offset_and_fraction() {
    let values = stamps(&[
        "2026-03-29 03:00:00+02",
        "2026-03-29 01:30:00+01",
        "infinity",
        "2026-03-29 01:30:00.000001+01",
        "0044-03-15 12:00:00 BC",
        "-infinity",
        "0001-01-01 00:00:00",
    ]);

    let ascending = ordered(values, SortDirection::Ascending);

    assert_eq!(
        ascending,
        stamps(&[
            "-infinity",
            "0044-03-15 12:00:00 BC",
            "0001-01-01 00:00:00",
            "2026-03-29 01:30:00+01",
            "2026-03-29 01:30:00.000001+01",
            "2026-03-29 03:00:00+02",
            "infinity",
        ])
    );
}

#[test]
fn a_time_may_be_negative_or_pass_a_day() {
    let time = |text: &str| Value::Time(text.into());
    let values = vec![time("100:00:00"), time("-01:00:00"), time("23:59:59.5")];

    let ascending = ordered(values, SortDirection::Ascending);

    assert_eq!(
        ascending,
        vec![time("-01:00:00"), time("23:59:59.5"), time("100:00:00")]
    );
}

#[test]
fn equal_rows_keep_the_order_they_arrived_in_and_no_direction_restores_it() {
    let rows = vec![
        vec![Value::Int(1), Value::Text("c".into())],
        vec![Value::Int(0), Value::Text("a".into())],
        vec![Value::Int(1), Value::Text("b".into())],
    ];
    // The rows stand reversed from how they arrived.
    let arrived = [2, 1, 0];

    let by_first = sorted_order(&rows, Some((0, SortDirection::Descending)), &arrived);
    let restored = sorted_order(&rows, None, &arrived);

    assert_eq!(by_first, [2, 0, 1]);
    assert_eq!(restored, [2, 1, 0]);
}

#[test]
fn a_hundred_thousand_rows_sort_in_a_moment() {
    let rows: Vec<Vec<Value>> = (0..100_000_i64)
        .map(|index| vec![Value::Text(format!("name {}", (index * 7919) % 100_000))])
        .collect();
    let arrived: Vec<u32> = (0..100_000).collect();

    let order = sorted_order(&rows, Some((0, SortDirection::Ascending)), &arrived);

    assert_eq!(order.len(), 100_000);
}
