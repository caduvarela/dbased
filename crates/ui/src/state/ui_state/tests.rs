use std::collections::VecDeque;

use dbased_commands::{
    Command, ConnectionId, CsvOptions, ExecuteTarget, ExportFormat, MetadataNode, ResultId,
    ResultStatus, SessionState, TabId, fake::FakeCore,
};

use super::*;
use crate::state::{
    NodeKey, TabStatus,
    export::{ExportPhase, ResultOrigin},
    tabs::{Activity, LastRun},
};

/// Plays commands through the fake and feeds every event back into the state, the way the
/// app does, until nothing is left to send.
/// The connection a secret is asked for, and what carries on once it is open.
fn asked_for(
    prompt: &crate::state::PasswordPrompt,
) -> (ConnectionId, Option<&crate::state::connection_flow::Resume>) {
    match &prompt.target {
        crate::state::AskTarget::Connect { connection, resume } => (*connection, resume.as_ref()),
        crate::state::AskTarget::Test(_) => panic!("asked for a connect"),
    }
}

pub(super) struct Harness {
    pub(super) state: UiState,
    core: FakeCore,
}

impl Harness {
    pub(super) fn new() -> Self {
        let core = FakeCore::new();
        let mut harness = Self {
            state: UiState::new(),
            core,
        };
        for event in harness.core.initial_events() {
            let commands = harness.state.apply(event);
            harness.run(commands);
        }
        harness
    }

    pub(super) fn run(&mut self, commands: Vec<Command>) {
        // @NOTE: first in, first out: the order the Core receives them in matters.
        let mut queue = VecDeque::from(commands);
        while let Some(command) = queue.pop_front() {
            for event in self.core.handle(command) {
                queue.extend(self.state.apply(event));
            }
        }
    }

    fn first_tab(&self) -> TabId {
        self.state
            .tabs
            .iter()
            .next()
            .map(|tab| tab.id)
            .expect("a tab is open")
    }

    fn execute(&mut self, script: &str) -> TabId {
        let tab = self.first_tab();
        let commands = self
            .state
            .execute(tab, script.to_string(), ExecuteTarget::All);
        self.run(commands);
        tab
    }
}

#[test]
fn the_first_connection_list_opens_a_tab() {
    let harness = Harness::new();
    assert_eq!(harness.state.connections.items().len(), 3);
    assert_eq!(harness.state.tabs.len(), 1);
    let tab = harness.state.tabs.active().expect("active tab");
    assert_eq!(tab.connection, ConnectionId(1));
}

#[test]
fn a_later_connection_list_does_not_open_more_tabs() {
    let mut harness = Harness::new();
    let commands = harness
        .state
        .apply(dbased_commands::Event::ConnectionsChanged {
            folders: Vec::new(),
            connections: harness.state.connections.items().to_vec(),
        });
    assert!(commands.is_empty());
    assert_eq!(harness.state.tabs.len(), 1);
}

#[test]
fn a_select_produces_a_finished_result_and_an_idle_tab() {
    let mut harness = Harness::new();
    let tab = harness.execute("select 3");
    let model = harness.state.tabs.get(tab).expect("tab");
    assert_eq!(model.activity, Activity::Idle);
    assert_eq!(model.last_run, Some(LastRun::Completed));
    assert_eq!(model.results.len(), 1);
    let result = harness.state.result(model.results[0]).expect("result");
    assert_eq!(result.row_count(), 3);
    assert!(result.has_grid());
    assert_eq!(result.status(), Some(ResultStatus::Completed));
    assert_eq!(harness.state.tab_status(tab), Some(TabStatus::Connected));
}

#[test]
fn several_statements_make_one_result_each() {
    let mut harness = Harness::new();
    let tab = harness.execute("select 2; select 5");
    let model = harness.state.tabs.get(tab).expect("tab");
    assert_eq!(model.results.len(), 2);
    assert_eq!(model.statements.len(), 2);
    let counts: Vec<u64> = model
        .results
        .iter()
        .filter_map(|id| harness.state.result(*id))
        .map(|result| result.row_count())
        .collect();
    assert_eq!(counts, vec![2, 5]);
}

#[test]
fn a_failing_statement_stops_the_run_and_keeps_the_error() {
    let mut harness = Harness::new();
    let tab = harness.execute("select 1; fail; select 2");
    let model = harness.state.tabs.get(tab).expect("tab");
    assert_eq!(
        model.last_run,
        Some(LastRun::StoppedOnError { statement: 1 })
    );
    assert_eq!(model.results.len(), 2);
    let failed = harness.state.result(model.results[1]).expect("result");
    assert_eq!(failed.status(), Some(ResultStatus::Failed));
    let notice = failed.notice().expect("the error");
    assert!(notice.starts_with("Failed: syntax error"));
}

#[test]
fn a_huge_select_is_truncated() {
    let mut harness = Harness::new();
    let tab = harness.execute("select 9000000");
    let model = harness.state.tabs.get(tab).expect("tab");
    let result = harness.state.result(model.results[0]).expect("result");
    assert_eq!(result.status(), Some(ResultStatus::Truncated));
    assert_eq!(result.row_count(), 5_000_000);
}

#[test]
fn a_sleeping_statement_runs_until_cancelled() {
    let mut harness = Harness::new();
    let tab = harness.execute("sleep");
    assert!(matches!(
        harness.state.tabs.get(tab).map(|model| model.activity),
        Some(Activity::Running(_))
    ));
    assert_eq!(harness.state.tab_status(tab), Some(TabStatus::Running));
    assert!(harness.state.can_cancel(tab));
    assert!(!harness.state.can_run(tab));

    let commands = harness.state.cancel(tab);
    assert!(matches!(commands.as_slice(), [Command::Cancel { .. }]));
    assert_eq!(harness.state.tab_status(tab), Some(TabStatus::Cancelling));
    assert!(!harness.state.can_cancel(tab));
    harness.run(commands);

    let model = harness.state.tabs.get(tab).expect("tab");
    assert_eq!(model.activity, Activity::Idle);
    assert_eq!(model.last_run, Some(LastRun::Cancelled { statement: 0 }));
    let result = harness.state.result(model.results[0]).expect("result");
    assert_eq!(result.status(), Some(ResultStatus::Cancelled));
}

#[test]
fn a_busy_tab_ignores_a_second_run() {
    let mut harness = Harness::new();
    let tab = harness.execute("sleep");
    let commands = harness
        .state
        .execute(tab, "select 1".to_string(), ExecuteTarget::All);
    assert!(commands.is_empty());
}

#[test]
fn running_again_releases_the_previous_results() {
    let mut harness = Harness::new();
    let tab = harness.execute("select 2");
    let old: ResultId = harness.state.tabs.get(tab).expect("tab").results[0];
    let commands = harness
        .state
        .execute(tab, "select 4".to_string(), ExecuteTarget::All);
    assert!(matches!(
        commands.first(),
        Some(Command::ReleaseResult { result }) if *result == old
    ));
    assert!(harness.state.result(old).is_none());
    harness.run(commands);
    let model = harness.state.tabs.get(tab).expect("tab");
    assert_eq!(model.results.len(), 1);
}

#[test]
fn a_rejected_request_frees_the_tab_and_says_why() {
    let mut harness = Harness::new();
    let tab = harness.execute("   ");
    let model = harness.state.tabs.get(tab).expect("tab");
    assert_eq!(model.activity, Activity::Idle);
    assert_eq!(model.last_run, Some(LastRun::NothingToRun));
}

#[test]
fn a_tab_stays_on_its_connection_while_switching_would_lose_work() {
    let mut harness = Harness::new();
    let tab = harness.execute("select 1");
    assert_eq!(harness.state.connection_switch_block(tab), None);

    let model = harness.state.tabs.get_mut(tab).expect("tab");
    model.session = SessionState::TransactionAborted;

    assert!(harness.state.connection_switch_block(tab).is_some());
    assert!(harness.state.rebind_tab(tab, ConnectionId(2)).is_none());
}

#[test]
fn the_explorer_loads_schemas_then_tables_lazily() {
    let mut harness = Harness::new();
    let connection = NodeKey::Connection(ConnectionId(1));
    let commands = harness.state.toggle_node(&connection);
    harness.run(commands);

    let nodes = harness.state.explorer.nodes(&harness.state.connections);
    let schemas: Vec<&str> = nodes[0]
        .children
        .iter()
        .map(|node| node.label.as_str())
        .collect();
    assert_eq!(schemas, vec!["public", "sales", "Roles"]);
    assert!(nodes[0].children[0].children[0].label == "Loading...");

    let schema = nodes[0].children[0].key.clone().expect("schema key");
    assert_eq!(
        schema.metadata_node(),
        MetadataNode::Schema {
            schema: "public".to_string()
        }
    );
    let commands = harness.state.toggle_node(&schema);
    harness.run(commands);
    let nodes = harness.state.explorer.nodes(&harness.state.connections);
    let tables: Vec<&str> = nodes[0].children[0]
        .children
        .iter()
        .map(|node| node.label.as_str())
        .collect();
    assert_eq!(
        tables,
        vec![
            "orders",
            "users",
            "active_users",
            "Functions",
            "Procedures",
            "Triggers",
            "Sequences"
        ]
    );

    let procedures = nodes[0].children[0].children[4]
        .key
        .clone()
        .expect("procedures key");
    let commands = harness.state.toggle_node(&procedures);
    harness.run(commands);
    let nodes = harness.state.explorer.nodes(&harness.state.connections);
    let loaded = &nodes[0].children[0].children[4].children;
    assert_eq!(loaded[0].label, "archive_orders(before date)");
}

#[test]
fn expanding_a_connection_connects_it() {
    let mut harness = Harness::new();
    let commands = harness
        .state
        .toggle_node(&NodeKey::Connection(ConnectionId(2)));
    harness.run(commands);
    let state = harness
        .state
        .connections
        .get(ConnectionId(2))
        .map(|connection| connection.state);
    assert_eq!(state, Some(dbased_commands::ConnectionState::Connected));
}

#[test]
fn rebinding_a_tab_swaps_its_id_and_connection() {
    let mut harness = Harness::new();
    let tab = harness.execute("select 2");
    let (fresh, commands) = harness
        .state
        .rebind_tab(tab, ConnectionId(2))
        .expect("rebind");
    assert_ne!(fresh, tab);
    assert!(matches!(
        commands.as_slice(),
        [Command::CloseTab { .. }, Command::OpenTab { .. }]
    ));
    harness.run(commands);
    let model = harness.state.tabs.get(fresh).expect("tab");
    assert_eq!(model.connection, ConnectionId(2));
    assert!(model.results.is_empty());
    assert!(harness.state.tabs.get(tab).is_none());
    assert_eq!(harness.state.tabs.active_id(), Some(fresh));
}

#[test]
fn a_running_tab_cannot_be_rebound() {
    let mut harness = Harness::new();
    let tab = harness.execute("sleep");
    assert!(harness.state.rebind_tab(tab, ConnectionId(2)).is_none());
}

#[test]
fn closing_a_tab_drops_its_results() {
    let mut harness = Harness::new();
    let tab = harness.execute("select 2");
    let result = harness.state.tabs.get(tab).expect("tab").results[0];
    let commands = harness.state.close_tab(tab);
    assert!(matches!(commands.as_slice(), [Command::CloseTab { .. }]));
    assert!(harness.state.result(result).is_none());
    assert!(harness.state.tabs.is_empty());
}

#[test]
fn releasing_a_result_tells_the_core_once() {
    let mut harness = Harness::new();
    let tab = harness.execute("select 2");
    let result = harness.state.tabs.get(tab).expect("tab").results[0];
    assert_eq!(harness.state.release_result(result).len(), 1);
    assert!(harness.state.release_result(result).is_empty());
    assert!(harness.state.tabs.get(tab).expect("tab").results.is_empty());
}

#[test]
fn a_failed_send_becomes_a_notice() {
    let mut state = UiState::new();
    state.send_failed(SendFailure::Full);
    assert_eq!(state.notice.as_deref(), Some("The Core is not responding."));
    state.dismiss_notice();
    assert!(state.notice.is_none());
    state.core_stopped();
    assert!(state.core_stopped);
    assert!(state.notice.is_some());
}

#[test]
fn an_unprompted_core_error_becomes_a_notice() {
    let mut state = UiState::new();
    state.apply(dbased_commands::Event::Error {
        error: dbased_commands::ErrorInfo {
            kind: dbased_commands::ErrorKind::Storage,
            message: "config unreadable".to_string(),
            database: None,
            identity: None,
        },
    });
    assert_eq!(state.notice.as_deref(), Some("Config unreadable"));
}

#[test]
fn a_tab_without_its_connection_runs_nothing() {
    let mut harness = Harness::new();
    let tab = harness.state.tabs.iter().next().map(|tab| tab.id);
    let tab = tab.expect("a tab is open");
    let model = harness.state.tabs.get_mut(tab).expect("the tab");
    model.unbound = Some(crate::state::tabs::Unbound { saved: None });

    let commands = harness
        .state
        .execute(tab, "select 1".to_string(), ExecuteTarget::All);

    assert!(commands.is_empty());
}

mod connections {
    use dbased_commands::{ErrorInfo, ErrorKind, Event, PasswordUpdate, RequestId};
    use secrecy::SecretString;

    use super::*;
    use crate::state::{ConnectionForm, PendingExecute, SaveStatus, TestStatus};

    fn valid_form() -> ConnectionForm {
        let mut form = ConnectionForm::new();
        form.name = "Reports".to_string();
        form.user = "reader".to_string();
        form
    }

    fn password_required() -> ErrorInfo {
        ErrorInfo {
            kind: ErrorKind::PasswordRequired,
            message: "a password is required".to_string(),
            database: None,
            identity: None,
        }
    }

    #[test]
    fn a_run_replayed_after_a_password_stays_confirmed() {
        let mut harness = Harness::new();
        let tab = harness.first_tab();
        let commands = harness.state.start_run(PendingExecute {
            values: crate::state::RunValues::AS_WRITTEN,
            tab,
            script: "delete from users".to_string(),
            target: ExecuteTarget::All,
            confirmed: true,
            allowed_commit: None,
            keep_results: false,
        });
        let [Command::Execute { request, .. }] = commands.as_slice() else {
            panic!("{commands:?}");
        };
        harness.state.apply(Event::RequestFailed {
            request: *request,
            error: password_required(),
        });

        let connect = harness
            .state
            .submit_password(SecretString::from("typed"), false);
        let [Command::Connect { request, .. }] = connect.as_slice() else {
            panic!("{connect:?}");
        };
        let replay = harness
            .state
            .apply(Event::RequestCompleted { request: *request });

        assert!(
            matches!(
                replay.as_slice(),
                [Command::Execute {
                    confirmed: true,
                    ..
                }]
            ),
            "{replay:?}"
        );
    }

    #[test]
    fn an_invalid_form_sends_nothing() {
        let mut harness = Harness::new();
        let mut form = valid_form();
        form.host.clear();
        assert!(harness.state.test_connection(&form).is_err());
        assert!(harness.state.save_connection(&form).is_err());
        assert_eq!(harness.state.flow.test, TestStatus::Idle);
        assert_eq!(harness.state.flow.save, SaveStatus::Idle);
    }

    #[test]
    fn testing_a_connection_ends_in_success() {
        let mut harness = Harness::new();
        let commands = harness.state.test_connection(&valid_form()).unwrap();
        assert_eq!(harness.state.flow.test, TestStatus::Testing);
        harness.run(commands);
        assert_eq!(harness.state.flow.test, TestStatus::Success);
    }

    #[test]
    fn a_second_test_is_ignored_while_one_runs() {
        let mut harness = Harness::new();
        harness.state.test_connection(&valid_form()).unwrap();
        let again = harness.state.test_connection(&valid_form()).unwrap();
        assert!(again.is_empty());
    }

    #[test]
    fn a_failed_test_shows_the_cores_message() {
        let mut harness = Harness::new();
        let request = RequestId(900);
        harness.state.flow.track(
            request,
            crate::state::connection_flow::Pending::Test {
                name: "db".to_string(),
                server: None,
            },
        );
        harness.state.flow.test = TestStatus::Testing;
        harness.state.apply(Event::RequestFailed {
            request,
            error: ErrorInfo {
                kind: ErrorKind::Connection,
                message: "connection refused".to_string(),
                database: None,
                identity: None,
            },
        });
        assert_eq!(
            harness.state.flow.test,
            TestStatus::Failed("connection refused".to_string())
        );
    }

    #[test]
    fn saving_a_new_connection_adds_it_with_its_password() {
        let mut harness = Harness::new();
        let mut form = valid_form();
        form.password = SecretString::from("pw".to_string());
        let commands = harness.state.save_connection(&form).unwrap();
        assert!(matches!(
            &commands[0],
            Command::SaveConnection {
                id: None,
                password: PasswordUpdate::Save(_),
                ..
            }
        ));
        harness.run(commands);
        assert_eq!(harness.state.flow.save, SaveStatus::Saved(ConnectionId(4)));
        let saved = harness.state.connections.get(ConnectionId(4)).unwrap();
        assert_eq!(saved.settings.name, "Reports");
        assert!(saved.password_saved);
    }

    #[test]
    fn unchecking_save_password_forgets_it() {
        let mut harness = Harness::new();
        let mut form = valid_form();
        form.save_password = false;
        let commands = harness.state.save_connection(&form).unwrap();
        harness.run(commands);
        let saved = harness.state.connections.get(ConnectionId(4)).unwrap();
        assert!(!saved.password_saved);
    }

    #[test]
    fn editing_updates_the_same_connection() {
        let mut harness = Harness::new();
        let summary = harness
            .state
            .connections
            .get(ConnectionId(2))
            .unwrap()
            .clone();
        let mut form = ConnectionForm::from_summary(&summary);
        form.name = "Renamed".to_string();
        let commands = harness.state.save_connection(&form).unwrap();
        harness.run(commands);
        assert_eq!(harness.state.connections.name(ConnectionId(2)), "Renamed");
        assert_eq!(harness.state.connections.items().len(), 3);
    }

    #[test]
    fn a_click_is_served_after_a_drop_but_not_after_a_disconnect() {
        let mut harness = Harness::new();
        let id = ConnectionId(1);
        let commands = harness.state.connect(id);
        harness.run(commands);
        harness.state.apply(Event::ConnectionStateChanged {
            id,
            state: ConnectionState::Disconnected,
        });
        assert!(harness.state.connections.answers_clicks(Some(id)));

        let commands = harness.state.connect(id);
        harness.run(commands);
        let commands = harness.state.disconnect(id);
        harness.run(commands);
        assert!(!harness.state.connections.answers_clicks(Some(id)));
    }

    #[test]
    fn a_replaced_session_is_told_in_a_notice() {
        let mut harness = Harness::new();
        let tab = harness.first_tab();

        harness.state.apply(Event::SessionReplaced { tab });

        let notice = harness.state.notice.clone().expect("a notice");
        assert!(notice.contains("temporary tables are gone"), "{notice}");
    }

    #[test]
    fn connect_and_disconnect_follow_the_core() {
        let mut harness = Harness::new();
        let commands = harness.state.connect(ConnectionId(1));
        harness.run(commands);
        let state_of = |harness: &Harness| {
            harness
                .state
                .connections
                .get(ConnectionId(1))
                .unwrap()
                .state
        };
        assert_eq!(
            state_of(&harness),
            dbased_commands::ConnectionState::Connected
        );
        let commands = harness.state.disconnect(ConnectionId(1));
        harness.run(commands);
        assert_eq!(
            state_of(&harness),
            dbased_commands::ConnectionState::Disconnected
        );
    }

    fn forget_password(harness: &mut Harness, id: ConnectionId) {
        let summary = harness.state.connections.get(id).unwrap().clone();
        let mut form = ConnectionForm::from_summary(&summary);
        form.save_password = false;
        let commands = harness.state.save_connection(&form).unwrap();
        harness.run(commands);
    }

    #[test]
    fn connecting_without_a_saved_password_opens_the_prompt() {
        let mut harness = Harness::new();
        forget_password(&mut harness, ConnectionId(2));
        let commands = harness.state.connect(ConnectionId(2));
        harness.run(commands);
        let prompt = harness
            .state
            .flow
            .questions
            .password_prompt
            .clone()
            .unwrap();
        assert_eq!(asked_for(&prompt).0, ConnectionId(2));
        assert!(asked_for(&prompt).1.is_none());

        let commands = harness
            .state
            .submit_password(SecretString::from("typed".to_string()), false);
        assert!(matches!(
            &commands[0],
            Command::Connect {
                password: dbased_commands::PasswordSource::Typed(_),
                ..
            }
        ));
        assert_eq!(commands.len(), 1);
        harness.run(commands);
        assert!(harness.state.flow.questions.password_prompt.is_none());
        let connected = harness
            .state
            .connections
            .get(ConnectionId(2))
            .unwrap()
            .state;
        assert_eq!(connected, dbased_commands::ConnectionState::Connected);
    }

    #[test]
    fn the_prompt_can_also_save_the_password() {
        let mut harness = Harness::new();
        forget_password(&mut harness, ConnectionId(2));
        let commands = harness.state.connect(ConnectionId(2));
        harness.run(commands);
        let commands = harness
            .state
            .submit_password(SecretString::from("typed".to_string()), true);
        assert!(matches!(
            &commands[1],
            Command::SaveConnection {
                id: Some(ConnectionId(2)),
                password: PasswordUpdate::Save(_),
                ..
            }
        ));
        harness.run(commands);
        assert!(
            harness
                .state
                .connections
                .get(ConnectionId(2))
                .unwrap()
                .password_saved
        );
    }

    #[test]
    fn cancelling_the_prompt_drops_it() {
        let mut harness = Harness::new();
        forget_password(&mut harness, ConnectionId(2));
        let commands = harness.state.connect(ConnectionId(2));
        harness.run(commands);
        harness.state.cancel_password();
        assert!(harness.state.flow.questions.password_prompt.is_none());
    }

    #[test]
    fn an_execute_needing_a_password_prompts_then_replays() {
        let mut harness = Harness::new();
        let tab = harness.first_tab();
        let commands = harness
            .state
            .execute(tab, "select 3".to_string(), ExecuteTarget::All);
        let Command::Execute { request, .. } = commands.last().unwrap().clone() else {
            panic!("an execute");
        };
        // @NOTE: The fake never refuses an execute, so play the refusal by hand.
        let replies = harness.state.apply(Event::RequestFailed {
            request,
            error: password_required(),
        });
        assert!(replies.is_empty());
        assert_eq!(harness.state.tab_status(tab), Some(TabStatus::NotConnected));
        assert!(harness.state.can_run(tab));
        let prompt = harness
            .state
            .flow
            .questions
            .password_prompt
            .clone()
            .unwrap();
        assert_eq!(asked_for(&prompt).0, ConnectionId(1));

        let commands = harness
            .state
            .submit_password(SecretString::from("pw".to_string()), false);
        harness.run(commands);
        let tab_model = harness.state.tabs.get(tab).unwrap();
        assert_eq!(
            tab_model.results.len(),
            1,
            "the script ran after connecting"
        );
    }

    #[test]
    fn the_delete_confirmation_counts_open_tabs() {
        let mut harness = Harness::new();
        let (_, commands) = harness.state.open_tab(ConnectionId(1)).unwrap();
        harness.run(commands);
        let confirmation = harness.state.delete_confirmation(ConnectionId(1)).unwrap();
        assert_eq!(confirmation.open_tabs, 2);
        assert!(confirmation.message().contains("2 open tabs"));
        let other = harness.state.delete_confirmation(ConnectionId(2)).unwrap();
        assert_eq!(other.open_tabs, 0);
        assert!(!other.message().contains("tab"));
    }

    #[test]
    fn deleting_a_connection_closes_its_tabs_first() {
        let mut harness = Harness::new();
        let (_, commands) = harness.state.open_tab(ConnectionId(2)).unwrap();
        harness.run(commands);
        let commands = harness.state.delete_connection(ConnectionId(1));
        assert!(matches!(commands[0], Command::CloseTab { .. }));
        assert!(matches!(
            commands.last().unwrap(),
            Command::DeleteConnection { .. }
        ));
        harness.run(commands);
        assert!(harness.state.connections.get(ConnectionId(1)).is_none());
        assert!(
            harness
                .state
                .tabs
                .iter()
                .all(|tab| tab.connection == ConnectionId(2))
        );
        assert_eq!(harness.state.tabs.len(), 1);
    }
}

#[test]
fn a_result_remembers_the_statement_that_produced_it() {
    let mut harness = Harness::new();
    let tab = harness.execute("select 2;\n  select 3");
    let results = harness.state.tabs.get(tab).expect("tab").results.clone();
    let origins: Vec<&str> = results
        .iter()
        .map(|result| {
            let origin = harness.state.export_origin(*result).expect("exportable");
            assert_eq!(origin.connection, ConnectionId(1));
            origin.sql.as_str()
        })
        .collect();
    assert_eq!(origins, ["select 2", "select 3"]);
}

#[test]
fn export_risks_name_writes_and_replaced_files() {
    let harness = Harness::new();
    let risks = |connection: u64, sql: &str, replaces_file: bool| {
        let origin = ResultOrigin {
            connection: ConnectionId(connection),
            tab: None,
            sql: sql.to_string(),
            values: crate::state::RunValues::AS_WRITTEN,
        };
        harness.state.export_risks(&origin, replaces_file).len()
    };
    assert_eq!(risks(1, "select 1", false), 0);
    assert_eq!(risks(1, "select 1", true), 1);
    assert_eq!(risks(1, "delete from a returning *", true), 2);
    assert_eq!(risks(1, "select 'delete' -- update", false), 0);
    // @NOTE: `#` starts a comment only in MySQL.
    assert_eq!(risks(2, "select 1 # delete", false), 0);
    assert_eq!(risks(1, "select 1 # delete", false), 1);
    assert_eq!(risks(99, "select 1", false), 1, "unknown connection");
}

#[test]
fn an_export_runs_the_origin_again_and_finishes() {
    let mut harness = Harness::new();
    let tab = harness.execute("select 3");
    let result = harness.state.tabs.get(tab).expect("tab").results[0];
    let origin = harness.state.export_origin(result).expect("origin").clone();
    let (_, command) = harness.state.start_export(
        origin,
        "/tmp/a.csv".into(),
        ExportFormat::Csv(CsvOptions::default()),
        false,
    );
    assert!(matches!(&command, Command::Export { sql, .. } if sql == "select 3"));
    harness.run(vec![command]);
    let job = &harness.state.exports.jobs()[0];
    assert_eq!(job.phase, ExportPhase::Completed);
    assert_eq!(job.rows_written, 3);
}

#[test]
fn a_running_export_can_be_cancelled() {
    let mut harness = Harness::new();
    harness.execute("select 1");
    let origin = ResultOrigin {
        connection: ConnectionId(1),
        tab: None,
        sql: "sleep".to_string(),
        values: crate::state::RunValues::AS_WRITTEN,
    };
    let (request, command) = harness.state.start_export(
        origin,
        "/tmp/a.csv".into(),
        ExportFormat::Csv(CsvOptions::default()),
        false,
    );
    harness.run(vec![command]);
    assert_eq!(harness.state.exports.jobs()[0].phase, ExportPhase::Running);
    let commands = harness.state.cancel_export(request);
    assert!(harness.state.cancel_export(request).is_empty());
    harness.run(commands);
    assert_eq!(
        harness.state.exports.jobs()[0].phase,
        ExportPhase::Cancelled
    );
}

#[test]
fn a_refused_export_fails_without_a_status_bar_notice() {
    let mut harness = Harness::new();
    // @NOTE: nothing ran, so the connection is still closed.
    let origin = ResultOrigin {
        connection: ConnectionId(1),
        tab: None,
        sql: "select 1".to_string(),
        values: crate::state::RunValues::AS_WRITTEN,
    };
    let (_, command) = harness.state.start_export(
        origin,
        "/tmp/a.csv".into(),
        ExportFormat::Csv(CsvOptions::default()),
        false,
    );
    harness.run(vec![command]);
    assert_eq!(
        harness.state.exports.jobs()[0].phase,
        ExportPhase::Failed("the connection is not open".to_string())
    );
    assert_eq!(harness.state.notice, None);
}

mod metadata {
    use dbased_commands::{
        ConnectionState, ErrorInfo, ErrorKind, Event, PasswordUpdate, RequestId,
    };

    use super::*;
    use crate::state::NodeActivity;

    const POSTGRES: ConnectionId = ConnectionId(1);

    fn schema(name: &str) -> NodeKey {
        NodeKey::Schema {
            connection: POSTGRES,
            schema: name.to_string(),
        }
    }

    fn visible(harness: &Harness) -> Vec<String> {
        fn walk(node: &crate::state::ExplorerNode, out: &mut Vec<String>) {
            out.push(node.label.clone());
            if node.expanded {
                node.children.iter().for_each(|child| walk(child, out));
            }
        }
        let mut out = Vec::new();
        for node in harness.state.explorer.nodes(&harness.state.connections) {
            walk(&node, &mut out);
        }
        out
    }

    fn expand(harness: &mut Harness, key: &NodeKey) {
        let commands = harness.state.toggle_node(key);
        harness.run(commands);
    }

    /// Postgres and its `public` schema open in the explorer.
    fn opened() -> Harness {
        let mut harness = Harness::new();
        expand(&mut harness, &NodeKey::Connection(POSTGRES));
        expand(&mut harness, &schema("public"));
        harness
    }

    fn has(harness: &Harness, label: &str) -> bool {
        visible(harness).iter().any(|shown| shown == label)
    }

    #[test]
    fn a_created_table_appears_in_the_open_schema_by_itself() {
        let mut harness = opened();
        assert!(!has(&harness, "fresh"));

        harness.execute("create table fresh (a int)");

        assert!(has(&harness, "fresh"));
        assert!(harness.state.explorer.is_expanded(&schema("public")));
    }

    #[test]
    fn a_read_or_a_data_change_reloads_nothing() {
        let mut harness = opened();
        let tab = harness.first_tab();
        let sent = harness.state.execute(
            tab,
            "select 3; insert into t values (1)".into(),
            ExecuteTarget::All,
        );
        let mut reloads = 0;
        let mut queue = VecDeque::from(sent);
        while let Some(command) = queue.pop_front() {
            reloads += usize::from(matches!(command, Command::LoadChildren { .. }));
            for event in harness.core.handle(command) {
                queue.extend(harness.state.apply(event));
            }
        }
        assert_eq!(reloads, 0);
    }

    #[test]
    fn a_dropped_table_leaves_the_tree_and_its_expansion() {
        let mut harness = opened();
        let users = NodeKey::Table {
            connection: POSTGRES,
            schema: "public".to_string(),
            name: "users".to_string(),
        };
        expand(&mut harness, &users);
        assert!(has(&harness, "email"));

        harness.execute("drop table users");

        assert!(!has(&harness, "users"));
        assert!(!has(&harness, "email"));
        assert!(!harness.state.explorer.is_expanded(&users));
        assert!(harness.state.notice.is_none());
    }

    #[test]
    fn collapsed_schemas_reload_when_expanded_again() {
        let mut harness = opened();
        expand(&mut harness, &schema("public"));
        harness.execute("create table fresh (a int)");

        expand(&mut harness, &schema("public"));

        assert!(has(&harness, "fresh"));
    }

    #[test]
    fn a_failed_refresh_keeps_the_tree_and_tells_the_user() {
        let mut harness = opened();
        let commands = harness.state.apply(Event::MetadataInvalidated {
            connection: POSTGRES,
        });
        let Some(Command::LoadChildren { request, .. }) = commands.first() else {
            panic!("expected reloads: {commands:?}");
        };
        let before = visible(&harness);

        harness.state.apply(Event::RequestFailed {
            request: *request,
            error: ErrorInfo {
                kind: ErrorKind::Connection,
                message: "gone".to_string(),
                database: None,
                identity: None,
            },
        });

        assert_eq!(visible(&harness), before);
        let notice = harness.state.notice.clone().unwrap_or_default();
        assert!(notice.contains("gone"), "{notice}");
        let nodes = harness.state.explorer.nodes(&harness.state.connections);
        assert_eq!(nodes[0].activity, NodeActivity::RefreshFailed);
    }

    #[test]
    fn an_invalidation_of_a_disconnected_connection_does_nothing() {
        let mut harness = Harness::new();
        let commands = harness.state.apply(Event::MetadataInvalidated {
            connection: ConnectionId(2),
        });
        assert!(commands.is_empty());
    }

    #[test]
    fn reconnecting_starts_from_fresh_metadata() {
        let mut harness = opened();
        harness.execute("create table fresh (a int)");
        let commands = harness.state.disconnect(POSTGRES);
        harness.run(commands);
        assert!(
            !harness
                .state
                .explorer
                .is_expanded(&NodeKey::Connection(POSTGRES))
        );

        harness.core.handle(Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request: RequestId(9_000),
            tab: harness.first_tab(),
            script: "drop table orders".into(),
            target: ExecuteTarget::All,
            confirmed: false,
        });
        expand(&mut harness, &NodeKey::Connection(POSTGRES));
        expand(&mut harness, &schema("public"));

        assert!(has(&harness, "fresh"));
        assert!(!has(&harness, "orders"));
    }

    fn forget_password(harness: &mut Harness, connection: ConnectionId) {
        let settings = harness
            .state
            .connections
            .get(connection)
            .map(|summary| summary.settings.clone())
            .expect("a known connection");
        harness.run(vec![Command::SaveConnection {
            request: RequestId(9_100),
            id: Some(connection),
            settings,
            password: PasswordUpdate::Forget,
            ssh_secret: PasswordUpdate::Keep,
            folder: None,
        }]);
    }

    #[test]
    fn expanding_without_a_saved_password_prompts_and_then_loads() {
        let mut harness = Harness::new();
        let mysql = ConnectionId(2);
        forget_password(&mut harness, mysql);

        expand(&mut harness, &NodeKey::Connection(mysql));
        let prompt = harness
            .state
            .flow
            .questions
            .password_prompt
            .clone()
            .expect("a prompt");
        assert_eq!(asked_for(&prompt).0, mysql);
        assert!(harness.state.notice.is_none(), "the prompt, not a notice");
        assert!(
            !harness
                .state
                .explorer
                .is_expanded(&NodeKey::Connection(mysql))
        );

        let commands = harness
            .state
            .submit_password(secrecy::SecretString::from("typed"), false);
        harness.run(commands);

        let state = harness.state.connections.get(mysql).map(|c| c.state);
        assert_eq!(state, Some(ConnectionState::Connected));
        assert!(
            harness
                .state
                .explorer
                .is_expanded(&NodeKey::Connection(mysql))
        );
        assert!(has(&harness, "public"));
    }

    #[test]
    fn cancelling_the_prompt_leaves_the_connection_closed() {
        let mut harness = Harness::new();
        let mysql = ConnectionId(2);
        forget_password(&mut harness, mysql);
        expand(&mut harness, &NodeKey::Connection(mysql));
        harness.state.cancel_password();

        assert!(
            !harness
                .state
                .explorer
                .is_expanded(&NodeKey::Connection(mysql))
        );
        assert!(harness.state.flow.questions.password_prompt.is_none());
    }
}

mod unencrypted_fallback {
    use dbased_commands::{
        ConnectionSettings, ConnectionState, Endpoint, PasswordUpdate, RequestId, ServerEndpoint,
        ServerKind, TlsMode, fake::NO_TLS_HOST,
    };
    use secrecy::SecretString;

    use super::*;
    use crate::state::{ConnectionForm, Retry, TestStatus};

    /// `None` for a database file, which has no TLS.
    fn tls_of(harness: &Harness, connection: ConnectionId) -> Option<TlsMode> {
        let summary = harness.state.connections.get(connection).expect("known");
        match &summary.settings.endpoint {
            Endpoint::Server(server) => Some(server.tls),
            Endpoint::File(_) => None,
        }
    }

    fn endpoint_of(harness: &Harness, connection: ConnectionId) -> ServerEndpoint {
        harness
            .state
            .server_of(connection)
            .expect("a server")
            .clone()
    }

    fn accept(harness: &mut Harness, connection: ConnectionId) -> Vec<Command> {
        let asked = endpoint_of(harness, connection);
        harness
            .state
            .connect_with(connection, Retry::Unencrypted, &asked)
    }

    /// Saves the connection again, changed.
    fn edit(harness: &mut Harness, connection: ConnectionId, change: impl Fn(&mut ServerEndpoint)) {
        let summary = harness.state.connections.get(connection).expect("known");
        let mut settings = summary.settings.clone();
        if let Endpoint::Server(server) = &mut settings.endpoint {
            change(server);
        }
        harness.run(vec![Command::SaveConnection {
            request: RequestId(9001),
            id: Some(connection),
            settings,
            password: PasswordUpdate::Keep,
            ssh_secret: PasswordUpdate::Keep,
            folder: None,
        }]);
    }

    /// Saves a Require connection to the host that has no TLS; its id is 4.
    fn with_no_tls_server() -> (Harness, ConnectionId) {
        let mut harness = Harness::new();
        let settings = ConnectionSettings {
            name: "Legacy".into(),
            endpoint: Endpoint::Server(ServerEndpoint {
                kind: ServerKind::Postgres,
                host: NO_TLS_HOST.into(),
                port: 5432,
                user: "u".into(),
                database: "d".into(),
                tls: TlsMode::Require,
                ca_file: None,
                ssh: None,
            }),
            environment: None,
            confirm_writes: false,
            transaction_mode: Default::default(),
            read_only: false,
        };
        harness.run(vec![Command::SaveConnection {
            request: RequestId(9000),
            id: None,
            settings,
            password: PasswordUpdate::Save(SecretString::from("pw")),
            ssh_secret: PasswordUpdate::Keep,
            folder: None,
        }]);
        (harness, ConnectionId(4))
    }

    #[test]
    fn a_test_against_a_server_without_tls_gets_its_own_status() {
        let mut harness = Harness::new();
        let mut form = ConnectionForm::new();
        form.tls = TlsMode::Require;
        form.name = "Legacy".into();
        form.host = NO_TLS_HOST.into();
        form.user = "u".into();
        form.password = SecretString::from("pw");
        let commands = harness.state.test_connection(&form).expect("valid form");
        harness.run(commands);

        assert!(matches!(
            harness.state.flow.test,
            TestStatus::Refused {
                retry: Some(Retry::Unencrypted),
                choose_file: false,
                ..
            }
        ));
        assert_eq!(form.tls, TlsMode::Require, "the form itself is untouched");
    }

    #[test]
    fn a_failed_connect_reports_it_and_offers_the_unencrypted_retry() {
        let (mut harness, legacy) = with_no_tls_server();
        let commands = harness.state.connect(legacy);
        harness.run(commands);

        assert_eq!(
            harness.state.notice_offer,
            Some((legacy, Retry::Unencrypted))
        );
        assert!(harness.state.notice.as_deref().unwrap().contains("TLS"));
        assert_eq!(
            tls_of(&harness, legacy),
            Some(TlsMode::Require),
            "nothing changed"
        );
        let state = harness.state.connections.get(legacy).map(|c| c.state);
        assert_eq!(state, Some(ConnectionState::Disconnected));
    }

    #[test]
    fn dismissing_or_replacing_the_notice_drops_the_offer() {
        let (mut harness, legacy) = with_no_tls_server();
        let commands = harness.state.connect(legacy);
        harness.run(commands);
        harness.state.dismiss_notice();
        assert_eq!(harness.state.notice_offer, None);

        let commands = harness.state.connect(legacy);
        harness.run(commands);
        harness.state.core_stopped();
        assert_eq!(harness.state.notice_offer, None);
    }

    #[test]
    fn confirming_saves_if_possible_for_that_connection_only_and_connects() {
        let (mut harness, legacy) = with_no_tls_server();
        let others: Vec<_> = (1..=3)
            .map(|id| tls_of(&harness, ConnectionId(id)))
            .collect();
        let commands = harness.state.connect(legacy);
        harness.run(commands);

        let commands = accept(&mut harness, legacy);
        harness.run(commands);

        assert_eq!(tls_of(&harness, legacy), Some(TlsMode::Prefer));
        let state = harness.state.connections.get(legacy).map(|c| c.state);
        assert_eq!(state, Some(ConnectionState::Connected));
        assert_eq!(harness.state.notice, None);
        assert_eq!(harness.state.notice_offer, None);
        let after: Vec<_> = (1..=3)
            .map(|id| tls_of(&harness, ConnectionId(id)))
            .collect();
        assert_eq!(after, others, "other connections keep their modes");
        assert_eq!(
            ConnectionForm::new().tls,
            TlsMode::VerifyFull,
            "the default"
        );
    }

    #[test]
    fn the_unencrypted_save_keeps_the_saved_password() {
        let (mut harness, legacy) = with_no_tls_server();
        let commands = accept(&mut harness, legacy);

        let [Command::SaveConnection { password, .. }] = commands.as_slice() else {
            panic!("exactly one save");
        };
        assert!(matches!(password, PasswordUpdate::Keep));
        harness.run(commands);
        assert!(
            harness
                .state
                .connections
                .get(legacy)
                .unwrap()
                .password_saved
        );
    }

    /// The same server, saved as a new connection now is: Verified.
    fn with_verified_no_tls_server() -> (Harness, ConnectionId) {
        let (mut harness, connection) = with_no_tls_server();
        edit(&mut harness, connection, |server| {
            server.tls = TlsMode::VerifyFull;
        });
        (harness, connection)
    }

    #[test]
    fn a_verified_connection_is_offered_it_too_and_nothing_is_sent_before_the_answer() {
        let (mut harness, connection) = with_verified_no_tls_server();

        let commands = harness.state.connect(connection);
        harness.run(commands);

        let offer = Some((connection, Retry::Unencrypted));
        assert_eq!(harness.state.notice_retry(), offer);
        let notice = harness.state.notice.clone().expect("a notice");
        assert!(notice.contains("does not accept encryption"), "{notice}");
        assert!(notice.contains("PgBouncer"), "{notice}");
        assert!(notice.contains("impostor"), "{notice}");
        assert_eq!(tls_of(&harness, connection), Some(TlsMode::VerifyFull));

        let commands = accept(&mut harness, connection);
        assert!(
            matches!(commands.as_slice(), [Command::SaveConnection { .. }]),
            "only the save goes first"
        );
        harness.run(commands);
        assert_eq!(tls_of(&harness, connection), Some(TlsMode::Prefer));
        let state = harness.state.connections.get(connection).map(|c| c.state);
        assert_eq!(state, Some(ConnectionState::Connected));
    }

    #[test]
    fn a_run_on_a_verified_connection_is_offered_it_too() {
        let (mut harness, connection) = with_verified_no_tls_server();
        let (tab, commands) = harness.state.open_tab(connection).expect("a tab");
        harness.run(commands);

        let commands = harness
            .state
            .execute(tab, "select 1".to_string(), ExecuteTarget::All);
        // @NOTE: the fake connects a run without checking, so the refusal is given by hand.
        let request = commands
            .iter()
            .find_map(|command| match command {
                Command::Execute { request, .. } => Some(*request),
                _ => None,
            })
            .expect("a run");
        harness.state.apply(Event::RequestFailed {
            request,
            error: ErrorInfo {
                kind: ErrorKind::TlsUnsupported,
                message: "no TLS".to_string(),
                database: None,
                identity: None,
            },
        });

        let offer = Some((connection, Retry::Unencrypted));
        assert_eq!(harness.state.notice_retry(), offer);
    }

    #[test]
    fn a_failed_save_connects_nothing_and_says_so() {
        let (mut harness, connection) = with_verified_no_tls_server();
        let commands = accept(&mut harness, connection);
        let [Command::SaveConnection { request, .. }] = commands.as_slice() else {
            panic!("exactly one save");
        };

        let next = harness.state.apply(Event::RequestFailed {
            request: *request,
            error: ErrorInfo {
                kind: ErrorKind::Configuration,
                message: "the disk is full".to_string(),
                database: None,
                identity: None,
            },
        });

        assert!(next.is_empty(), "nothing is connected");
        let notice = harness.state.notice.clone().expect("a notice");
        assert!(notice.contains("Nothing was connected"), "{notice}");
        assert!(notice.contains("disk is full"), "{notice}");
        assert_eq!(tls_of(&harness, connection), Some(TlsMode::VerifyFull));
    }

    #[test]
    fn an_edited_connection_is_not_offered_or_lowered_by_an_old_answer() {
        let changes: [fn(&mut ServerEndpoint); 3] = [
            |server| server.host = "db.example.com".to_string(),
            |server| server.tls = TlsMode::VerifyFull,
            |server| server.port = 6432,
        ];
        for change in changes {
            let (mut harness, legacy) = with_no_tls_server();
            let commands = harness.state.connect(legacy);
            harness.run(commands);
            assert!(harness.state.notice_retry().is_some());
            let asked = endpoint_of(&harness, legacy);
            edit(&mut harness, legacy, change);
            let mode = tls_of(&harness, legacy);

            assert_eq!(harness.state.notice_retry(), None);
            let commands = harness
                .state
                .connect_with(legacy, Retry::Unencrypted, &asked);
            assert!(commands.is_empty());
            assert_eq!(tls_of(&harness, legacy), mode);
        }
    }

    #[test]
    fn a_file_connection_cannot_be_switched() {
        let (mut harness, legacy) = with_no_tls_server();
        let asked = endpoint_of(&harness, legacy);
        let sqlite = ConnectionId(3);
        assert_eq!(tls_of(&harness, sqlite), None, "connection 3 is a file");
        assert!(
            harness
                .state
                .connect_with(sqlite, Retry::Unencrypted, &asked)
                .is_empty()
        );
    }
}

#[test]
fn an_open_transaction_is_counted_and_blocks_the_selector() {
    let mut harness = Harness::new();
    let tab = harness.execute("begin");

    assert_eq!(
        harness.state.tab_status(tab),
        Some(TabStatus::InTransaction)
    );
    assert_eq!(harness.state.work_at_risk(None).open_transactions, 1);
    assert_eq!(harness.state.transaction_count_of(ConnectionId(1)), 1);
    assert_eq!(harness.state.transaction_count_of(ConnectionId(2)), 0);
    assert!(harness.state.rebind_tab(tab, ConnectionId(2)).is_none());
    let confirmation = harness.state.delete_confirmation(ConnectionId(1));
    assert_eq!(
        confirmation.map(|confirmation| confirmation.at_risk.open_transactions),
        Some(1)
    );

    let commands = harness.state.disconnect(ConnectionId(1));
    harness.run(commands);
    assert_eq!(harness.state.work_at_risk(None).open_transactions, 0);
    assert_eq!(harness.state.connection_switch_block(tab), None);
}

#[test]
fn an_open_transaction_blocks_pointing_the_connection_elsewhere() {
    let mut harness = Harness::new();
    harness.execute("begin");
    let Some(summary) = harness.state.connections.get(ConnectionId(1)).cloned() else {
        panic!("the connection exists");
    };
    let mut form = crate::state::connection_form::ConnectionForm::from_summary(&summary);
    form.database = "elsewhere".to_string();

    let commands = harness.state.save_connection(&form);

    assert!(commands.is_ok_and(|commands| commands.is_empty()));
    assert!(harness.state.save_to_confirm.is_some(), "the user is asked");
}

#[test]
fn a_loss_the_user_caused_with_nothing_waiting_is_not_announced() {
    let mut harness = Harness::new();
    let tab = harness.execute("select 1");
    let lost = |statements| Event::ChangesLost { tab, statements };

    let _ = harness.state.disconnect(ConnectionId(1));
    harness.state.apply(lost(0));
    assert!(harness.state.transaction_notices.is_empty());

    // Only that release was the user's, and waiting statements are always told.
    harness.state.apply(lost(0));
    let _ = harness.state.disconnect(ConnectionId(1));
    harness.state.apply(lost(2));
    assert_eq!(harness.state.transaction_notices.len(), 2);
}

#[test]
fn exporting_from_an_open_transaction_is_announced_as_a_risk() {
    let mut harness = Harness::new();
    let tab = harness.execute("begin");
    let origin = ResultOrigin {
        connection: ConnectionId(1),
        tab: Some(tab),
        sql: "select 1".to_string(),
        values: crate::state::RunValues::AS_WRITTEN,
    };

    let risks = harness.state.export_risks(&origin, false);

    assert_eq!(risks, [crate::i18n::text("export.open_transaction")]);
}

#[test]
fn an_open_transaction_blocks_changing_the_connections_tls_mode() {
    let mut harness = Harness::new();
    harness.execute("begin");
    let Some(summary) = harness.state.connections.get(ConnectionId(1)).cloned() else {
        panic!("the connection exists");
    };
    let mut form = crate::state::connection_form::ConnectionForm::from_summary(&summary);
    assert_ne!(form.tls, dbased_commands::TlsMode::Disable);
    form.tls = dbased_commands::TlsMode::Disable;

    let commands = harness.state.save_connection(&form);

    assert!(commands.is_ok_and(|commands| commands.is_empty()));
    assert!(harness.state.save_to_confirm.is_some(), "the user is asked");
}

mod write_questions {
    use dbased_commands::Event;

    use super::*;

    /// The first tab of a connection that confirms writes.
    fn confirming() -> (Harness, TabId) {
        let mut harness = Harness::new();
        let mut connections = harness.state.connections.items().to_vec();
        connections[0].settings.confirm_writes = true;
        harness.state.apply(Event::ConnectionsChanged {
            folders: Vec::new(),
            connections,
        });
        let tab = harness.first_tab();
        (harness, tab)
    }

    #[test]
    fn only_the_statements_that_may_write_are_listed_with_their_lines() {
        let (harness, tab) = confirming();
        let script = "begin;\nselect 1;\ndelete from users;\ncommit";

        let question = harness
            .state
            .write_question(tab, script, ExecuteTarget::All)
            .expect("a question");

        assert_eq!(question.total, 4);
        let written = WriteStatement {
            line: 3,
            text: "delete from users".to_string(),
        };
        assert_eq!(question.writes, [written]);
    }

    #[test]
    fn a_selection_and_the_statement_at_the_cursor_are_judged_on_their_own() {
        let (harness, tab) = confirming();
        let script = "select 1;\ndelete from users;";

        let current = |cursor| {
            harness
                .state
                .write_question(tab, script, ExecuteTarget::Current { cursor })
        };
        let selection = |start, end| {
            let target = ExecuteTarget::Selection { start, end };
            harness.state.write_question(tab, script, target)
        };

        assert!(current(0).is_none());
        assert!(current(12).is_some());
        assert!(selection(0, 9).is_none());
        assert_eq!(selection(10, 27).map(|question| question.total), Some(1));
    }
}
