use dbased_commands::{ObjectName, ObjectNames, SchemaObjects};

use super::*;

const PROD: ConnectionId = ConnectionId(1);
const LOCAL: ConnectionId = ConnectionId(2);

fn index(schemas: &[(&str, &[(ObjectKind, &str)])]) -> Arc<NameIndex> {
    let schemas = schemas
        .iter()
        .map(|(schema, objects)| SchemaObjects {
            schema: (*schema).to_string(),
            objects: objects
                .iter()
                .map(|(kind, name)| ObjectName {
                    kind: *kind,
                    name: (*name).to_string(),
                })
                .collect(),
        })
        .collect();
    Arc::new(NameIndex::build(ObjectNames {
        schemas,
        ..ObjectNames::default()
    }))
}

fn command(id: ActionId, title: &'static str, enabled: bool) -> CommandSource {
    CommandSource {
        id,
        title,
        english_title: title,
        enabled,
    }
}

fn index_source(connection: ConnectionId, name: &str, index: Arc<NameIndex>) -> IndexSource {
    IndexSource {
        connection,
        connection_name: name.to_string(),
        index,
    }
}

fn table(name: &str) -> TableName {
    TableName {
        schema: "public".to_string(),
        name: name.to_string(),
    }
}

fn recent(name: &str) -> RecentObject {
    RecentObject {
        connection: PROD,
        schema: "public".to_string(),
        name: name.to_string(),
        routine: false,
    }
}

fn sources() -> SearchSources {
    use ObjectKind::{Function, Table, View};
    let shop = index(&[
        (
            "public",
            &[
                (Table, "users"),
                (Table, "orders"),
                (Table, "order_item"),
                (View, "order_summary"),
                (Function, "order_total"),
            ],
        ),
        ("sales", &[(Table, "invoices")]),
    ]);
    let other = index(&[("public", &[(Table, "users")])]);
    SearchSources {
        commands: vec![
            command(ActionId::RunAll, "Run all", true),
            command(ActionId::Cancel, "Cancel", false),
            command(ActionId::NewConnection, "New connection", true),
        ],
        tabs: vec![TabSource {
            id: TabKind::Editor(TabId(1)),
            title: "Query 1".to_string(),
            connection: PROD,
            connection_name: "prod".to_string(),
        }],
        connections: vec![ConnectionSource {
            id: PROD,
            name: "prod".to_string(),
            environment: None,
            state: dbased_commands::ConnectionState::Disconnected,
            detail: "localhost:5432".to_string(),
        }],
        indexes: vec![
            index_source(LOCAL, "local", other),
            index_source(PROD, "prod", shop),
        ],
        active: Some(PROD),
        result_limit: RESULT_LIMIT,
        recents: Vec::new(),
    }
}

fn names(results: &SearchResults) -> Vec<&str> {
    results.rows().map(|row| row.name.as_str()).collect()
}

fn details(results: &SearchResults) -> Vec<&str> {
    results.rows().map(|row| row.detail.as_str()).collect()
}

const RESULT_LIMIT: usize = 50;

#[test]
fn the_best_tier_comes_first_and_tables_beat_routines() {
    let found = search(&sources(), "order");

    assert_eq!(
        names(&found),
        ["orders", "order_item", "order_summary", "order_total"]
    );
    assert_eq!(found.total, 4);
}

#[test]
fn the_active_connection_wins_a_tie() {
    let found = search(&sources(), "users");

    assert_eq!(details(&found), ["public · prod", "public · local"]);
}

#[test]
fn a_dot_splits_the_schema_from_the_name() {
    assert_eq!(names(&search(&sources(), "sales.inv")), ["invoices"]);
    assert_eq!(names(&search(&sources(), "public.inv")), Vec::<&str>::new());
    assert_eq!(names(&search(&sources(), "sales.")), ["invoices"]);
}

#[test]
fn the_same_text_always_gives_the_same_list() {
    let sources = sources();

    assert_eq!(search(&sources, "o"), search(&sources, "o"));
}

#[test]
fn a_recent_object_leads_its_tier() {
    let mut sources = sources();
    sources.recents = vec![recent("order_summary")];

    let found = search(&sources, "order");

    assert_eq!(names(&found).first(), Some(&"order_summary"));
}

#[test]
fn a_table_with_an_open_tab_is_listed_once() {
    let mut sources = sources();
    sources.tabs.push(TabSource {
        id: TabKind::Browse(BrowseId(1), table("orders")),
        title: "orders".to_string(),
        connection: PROD,
        connection_name: "prod".to_string(),
    });

    let found = search(&sources, "public.orders");

    let listed: Vec<&Target> = found
        .rows()
        .filter(|row| row.name == "orders")
        .map(|row| &row.target)
        .collect();
    assert_eq!(listed, [&Target::BrowseTab(BrowseId(1))]);
}

#[test]
fn unavailable_commands_are_listed_only_after_the_prefix() {
    assert_eq!(search(&sources(), "cancel").total, 0);

    let commands = search(&sources(), ">");
    assert_eq!(names(&commands), ["Run all", "Cancel", "New connection"]);
    assert!(commands.rows().any(|row| !row.enabled));
    assert_eq!(names(&search(&sources(), "> can")), ["Cancel"]);
}

#[test]
fn the_empty_box_groups_recents_tabs_connections_and_commands() {
    let mut sources = sources();
    sources.recents = vec![recent("users")];

    let found = search(&sources, "");

    let titles: Vec<_> = found.sections.iter().map(|section| section.title).collect();
    assert_eq!(
        titles,
        [
            Some(SectionTitle::Recent),
            Some(SectionTitle::OpenTabs),
            Some(SectionTitle::Connections),
            Some(SectionTitle::Commands),
        ]
    );
    assert_eq!(
        names(&found),
        ["users", "Query 1", "prod", "Run all", "New connection"]
    );
}

#[test]
fn without_connections_new_connection_leads() {
    let mut sources = sources();
    sources.tabs.clear();
    sources.connections.clear();
    sources.indexes.clear();

    let found = search(&sources, "");

    assert_eq!(names(&found), ["New connection", "Run all"]);
}

#[test]
fn a_query_shows_at_most_the_limit_and_counts_the_rest() {
    let tables: Vec<String> = (0..120)
        .map(|number| format!("table_{number:03}"))
        .collect();
    let objects: Vec<(ObjectKind, &str)> = tables
        .iter()
        .map(|name| (ObjectKind::Table, name.as_str()))
        .collect();
    let mut sources = sources();
    sources.indexes = vec![index_source(PROD, "prod", index(&[("public", &objects)]))];

    let found = search(&sources, "table");

    assert_eq!(found.shown(), RESULT_LIMIT);
    assert_eq!(found.total, 120);
    assert_eq!(names(&found).first(), Some(&"table_000"));
}

/// The budget of docs/PROJECT.md 14.4; run on a quiet machine with
/// `cargo test --release -p dbased-ui search_stays -- --ignored --nocapture`.
#[test]
#[ignore = "timing: needs a release build and a quiet machine"]
fn search_stays_within_budget_with_50_000_names() {
    const WORDS: [&str; 8] = [
        "order", "item", "customer", "invoice", "payment", "audit", "log", "stock",
    ];
    let tables: Vec<String> = (0..50_000)
        .map(|number| {
            let (first, second) = (WORDS[number % 8], WORDS[(number / 8) % 8]);
            format!("{first}_{second}_history_{number}")
        })
        .collect();
    let schema_names: Vec<String> = (0..20).map(|number| format!("schema_{number}")).collect();
    let objects: Vec<Vec<(ObjectKind, &str)>> = tables
        .chunks(2_500)
        .map(|chunk| {
            chunk
                .iter()
                .map(|name| (ObjectKind::Table, name.as_str()))
                .collect()
        })
        .collect();
    let catalog: Vec<(&str, &[(ObjectKind, &str)])> = schema_names
        .iter()
        .zip(&objects)
        .map(|(schema, objects)| (schema.as_str(), objects.as_slice()))
        .collect();
    let started = std::time::Instant::now();
    let built = index(&catalog);
    println!(
        "index build (with the test's copies): {:?}",
        started.elapsed()
    );
    let mut sources = sources();
    sources.indexes = vec![index_source(PROD, "prod", built)];
    let queries = [
        "o",
        "or",
        "ord",
        "order",
        "oi",
        "oih",
        "history_4999",
        "tsy",
        "schema_1.ord",
        "zzz",
        "log_log",
        "cp",
    ];
    // @NOTE: every query is timed before failing, so that one run shows them all.
    let mut over_budget = Vec::new();
    for query in queries {
        let mut times: Vec<_> = (0..200)
            .map(|_| {
                let started = std::time::Instant::now();
                std::hint::black_box(search(&sources, query));
                started.elapsed()
            })
            .collect();
        times.sort_unstable();
        let (median, worst) = (times[100], times[198]);
        println!("{query:>14}: p50 {median:?}, p99 {worst:?}");
        if median.as_millis() >= 5 || worst.as_millis() >= 16 {
            over_budget.push(query);
        }
    }
    assert!(over_budget.is_empty(), "over budget: {over_budget:?}");
}

#[test]
fn the_number_of_matches_listed_follows_the_limit() {
    let tables: Vec<String> = (0..120)
        .map(|number| format!("table_{number:03}"))
        .collect();
    let objects: Vec<(ObjectKind, &str)> = tables
        .iter()
        .map(|name| (ObjectKind::Table, name.as_str()))
        .collect();
    let mut sources = sources();
    sources.indexes = vec![index_source(PROD, "prod", index(&[("public", &objects)]))];

    for limit in [10, 500] {
        sources.result_limit = limit;

        let found = search(&sources, "table");

        assert_eq!(found.shown(), limit.min(120));
        assert_eq!(found.total, 120);
    }
}
