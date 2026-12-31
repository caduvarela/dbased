use super::FakeCore;
use crate::{
    Command, ConnectionId, Event, ExecuteTarget, Parameters, RequestId, ResultId, SortDirection,
    SortKey, TabId, Value,
};

#[test]
fn a_sorted_result_answers_its_windows_in_that_order() {
    let mut core = FakeCore::new();
    core.handle(Command::OpenTab {
        tab: TabId(1),
        connection: ConnectionId(1),
    });
    core.handle(Command::Execute {
        parameters: Parameters::AsWritten,
        request: RequestId(1),
        tab: TabId(1),
        script: "select 5".to_string(),
        target: ExecuteTarget::All,
        confirmed: false,
    });
    let result = ResultId {
        request: RequestId(1),
        statement: 0,
    };
    let sort = Some(SortKey {
        column: 0,
        direction: SortDirection::Descending,
    });

    let sorted = core.handle(Command::SortResult {
        request: RequestId(9),
        result,
        sort,
    });
    let window = core.handle(Command::FetchRows {
        result,
        start: 0,
        count: 5,
        whole: false,
    });

    assert!(matches!(sorted.last(), Some(Event::ResultSorted { .. })));
    let [Event::RowsWindow { rows, .. }] = window.as_slice() else {
        panic!("{window:?}");
    };
    let ids: Vec<&Value> = rows.iter().map(|row| &row[0]).collect();
    assert_eq!(
        ids,
        [4, 3, 2, 1, 0].map(Value::Int).iter().collect::<Vec<_>>()
    );
}
