#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! What DBased leaves on a server in each state, asked of the server (docs/PROJECT.md Part 31).

mod support;

use std::io::{BufRead as _, BufReader};
use std::process::{Command as Process, Stdio};
use std::time::Duration;

use dbased_commands::{
    BrowseId, Command, CsvOptions, ExportFormat, LimitKey, MetadataNode, Parameters,
    TransactionMode,
};
use support::footprint::Footprint;
use support::portions::{BIG, TAB, pause_ended};
use support::subject::{KINDS, Kind, Subject};
use support::transactions::{cancel_while_running, done, execute, roll_back, set_mode};

/// A server ends a session a moment after its client; the wait is only as long as it takes.
const SOON: Duration = Duration::from_secs(20);
const LONG_PAUSE: u64 = 600;

async fn holds_nothing(subject: &mut Subject) -> Footprint {
    subject.watcher.until(SOON, Footprint::holds_nothing).await
}

async fn has_connections(subject: &mut Subject, wanted: i64) {
    let is_idle = |found| found == Footprint::idle(wanted);
    subject.watcher.until(SOON, is_idle).await;
}

#[tokio::test]
async fn a_tab_that_ran_holds_one_idle_connection_and_nothing_else() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        has_connections(&mut subject, 0).await;

        subject.tab.run("SELECT 1").await;
        has_connections(&mut subject, 1).await;

        assert!(!done(
            &execute(&mut subject.tab, "SELECT * FROM nothing").await
        ));
        has_connections(&mut subject, 1).await;

        cancel_while_running(&mut subject.tab, &kind.sleep(60)).await;
        holds_nothing(&mut subject).await;

        subject.tab.disconnect().await;
        has_connections(&mut subject, 0).await;
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
async fn a_paused_result_blocks_a_table_change_until_its_limit_ends_it() {
    for kind in KINDS {
        let mut subject = kind.open(8).await;
        let events = subject.tab.run(BIG).await;
        assert!(!pause_ended(&events));
        let held = |found: Footprint| {
            (found.transactions, found.snapshots, found.table_locks) == (1, 1, 1)
        };
        subject.watcher.until(Duration::from_secs(4), held).await;
        let wait = match kind {
            Kind::Postgres => "SET lock_timeout = '500ms'",
            Kind::MySql => "SET lock_wait_timeout = 1",
        };
        subject.watcher.admin(wait).await.unwrap();
        let change = "ALTER TABLE big ADD COLUMN extra INT";
        assert!(subject.watcher.admin(change).await.is_err(), "{kind:?}");

        subject.tab.until_pause_ends().await;

        holds_nothing(&mut subject).await;
        subject.watcher.admin(change).await.unwrap();
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
async fn a_paused_result_holds_back_the_cleanup_of_postgres_only_while_it_lasts() {
    let mut subject = Kind::Postgres.open(LONG_PAUSE).await;
    let fill = "INSERT INTO target SELECT generate_series(1, 1000)";
    subject.watcher.admin(fill).await.unwrap();
    subject.tab.run(BIG).await;
    subject.watcher.admin("DELETE FROM target").await.unwrap();

    let pages = "SELECT pg_relation_size('target')";
    subject.watcher.admin("VACUUM target").await.unwrap();
    assert!(subject.watcher.count(pages).await > 0);

    subject.tab.run("SELECT 1").await;
    holds_nothing(&mut subject).await;
    subject.watcher.admin("VACUUM target").await.unwrap();
    assert_eq!(subject.watcher.count(pages).await, 0);
    subject.tab.rig.close().await;
}

#[tokio::test]
async fn a_zero_pause_never_keeps_a_statement_open() {
    for kind in KINDS {
        let mut subject = kind.open(0).await;
        let events = subject.tab.run(BIG).await;
        holds_nothing(&mut subject).await;

        let result = support::portions::first_result(&events);
        subject.tab.more(result, None).await;
        holds_nothing(&mut subject).await;
        assert_eq!(subject.tab.numbers(result, 50, 2).await, [51, 52]);
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
async fn a_transaction_is_held_until_the_user_ends_it() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        set_mode(&subject.tab, TransactionMode::Smart).await;
        subject.tab.run("INSERT INTO target VALUES (1)").await;
        let held = |found: Footprint| {
            (found.connections, found.transactions) == (1, 1) && found.table_locks > 0
        };
        subject.watcher.until(SOON, held).await;

        roll_back(&mut subject.tab).await;
        has_connections(&mut subject, 1).await;

        subject.tab.run("INSERT INTO target VALUES (1)").await;
        subject.tab.close_tab().await;
        has_connections(&mut subject, 0).await;
        assert_eq!(subject.targets().await, 0);
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
async fn browsing_metadata_counts_and_exports_leave_only_the_pool() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        let (connection, schema) = (subject.tab.connection, subject.schema.clone());
        let rig = &mut subject.tab.rig;
        rig.open_ok(1, connection, &schema, "big").await;
        rig.more_ok(1).await;
        rig.send(Command::CloseBrowse {
            browse: BrowseId(1),
        })
        .await;
        for node in [
            MetadataNode::Connection,
            MetadataNode::Schema {
                schema: schema.clone(),
            },
        ] {
            rig.ask(|request| Command::LoadChildren {
                request,
                connection,
                node,
            })
            .await;
        }
        rig.ask(|request| Command::LoadObjectNames {
            request,
            connection,
        })
        .await;
        let count = support::count::statement(connection, None, "SELECT * FROM big");
        assert_eq!(rig.count(count).await, 40_000);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("rows.csv");
        rig.ask(|request| Command::Export {
            request,
            connection,
            tab: None,
            sql: "SELECT n FROM big".into(),
            path,
            format: ExportFormat::Csv(CsvOptions::default()),
            confirmed: false,
            parameters: Parameters::AsWritten,
        })
        .await;

        let left = holds_nothing(&mut subject).await;
        assert!((1..=5).contains(&left.connections), "{left:?}");
        subject.tab.disconnect().await;
        has_connections(&mut subject, 0).await;
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
async fn quitting_leaves_nothing_whatever_was_open() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        set_mode(&subject.tab, TransactionMode::Smart).await;
        subject.tab.run("INSERT INTO target VALUES (1)").await;
        subject.tab.run(BIG).await;

        let Subject {
            tab, mut watcher, ..
        } = subject;
        tab.rig.close().await;

        let gone = |found: Footprint| found.connections == 0;
        watcher.until(SOON, gone).await;
        assert_eq!(watcher.count("SELECT COUNT(*) FROM target").await, 0);
    }
}

#[tokio::test]
#[ignore = "waits two minutes"]
async fn a_window_nobody_uses_gives_back_every_connection() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        subject.tab.disconnect().await;
        let changes = vec![(LimitKey::IdleMinutes, 1)];
        let rig = &mut subject.tab.rig;
        rig.ask(|request| Command::SetLimits { request, changes })
            .await;
        let id = subject.tab.connection;
        let password = support::PASSWORD.into();
        rig.ask(|request| Command::Connect {
            request,
            id,
            password: dbased_commands::PasswordSource::Typed(password),
            ssh_secret: dbased_commands::PasswordSource::Saved,
        })
        .await;
        rig.open_ok(1, id, &subject.schema, "big").await;
        subject.tab.run("SELECT 1").await;
        assert!(subject.watcher.look().await.connections >= 2);

        let gone = |found: Footprint| found.connections == 0;
        subject.watcher.until(Duration::from_secs(150), gone).await;

        subject.tab.run("SELECT 1").await;
        subject.tab.rig.close().await;
    }
}

const HELD_BY: &str = "DBASED_TEST_HOLD";

/// The app that `a_killed_app_leaves_nothing_behind` kills; alone it does nothing.
#[tokio::test]
#[ignore = "run by another test, in a process of its own"]
async fn hold_a_transaction_and_a_running_statement() {
    let Ok(held) = std::env::var(HELD_BY) else {
        return;
    };
    let mut parts = held.split(' ');
    let kind = match parts.next() {
        Some("Postgres") => Kind::Postgres,
        _ => Kind::MySql,
    };
    let host = parts.next().unwrap();
    let port = parts.next().unwrap().parse().unwrap();
    let mut tab = kind.join_at(host, port, parts.next().unwrap()).await;
    set_mode(&tab, TransactionMode::Smart).await;
    tab.run("INSERT INTO target VALUES (1)").await;
    println!("\nHOLDING");
    execute(&mut tab, &kind.sleep(3_000)).await;
}

/// The operating system closes the sockets of a killed program, so this is not a cut network.
#[tokio::test]
async fn a_killed_app_leaves_nothing_behind() {
    for kind in KINDS {
        let mut subject = kind.open(LONG_PAUSE).await;
        let name = "hold_a_transaction_and_a_running_statement";
        let held = format!(
            "{kind:?} 127.0.0.1 {} {}",
            subject.network.port, subject.name
        );
        let mut app = Process::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--ignored", "--nocapture"])
            .env(HELD_BY, held)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(app.stdout.take().unwrap()).lines();
        tokio::task::spawn_blocking(move || {
            assert!(lines.any(|line| line.unwrap().contains("HOLDING")));
        })
        .await
        .unwrap();
        let running = |found: Footprint| found.active == 1 && found.transactions == 1;
        subject.watcher.until(SOON, running).await;

        app.kill().unwrap();
        app.wait().unwrap();

        // Postgres looks every ten seconds, as `drivers/postgres/startup.rs` asks it to.
        let gone = |found: Footprint| found.connections == 0;
        subject.watcher.until(Duration::from_secs(40), gone).await;
        assert_eq!(subject.targets().await, 0);
        subject.tab.rig.close().await;
    }
}

#[tokio::test]
async fn postgres_is_asked_to_notice_a_client_that_vanished() {
    let mut subject = Kind::Postgres.open(LONG_PAUSE).await;
    let settings = "SELECT count(*) FROM pg_settings WHERE \
         (name, setting) IN (('tcp_keepalives_idle', '60'), ('tcp_keepalives_interval', '30'), \
         ('tcp_keepalives_count', '8'), ('client_connection_check_interval', '10000'))";
    assert_eq!(subject.tab.value(settings).await, 4);
    let digits = "SELECT current_setting('extra_float_digits')::int";
    assert_eq!(subject.tab.value(digits).await, 2);
    subject.tab.rig.close().await;
}

#[tokio::test]
async fn tabs_that_ran_have_a_connection_each_and_share_the_pool() {
    let mut subject = Kind::Postgres.open(LONG_PAUSE).await;
    let connection = subject.tab.connection;
    for number in 2..=8 {
        let tab = dbased_commands::TabId(number);
        assert_ne!(tab, TAB);
        subject.tab.rig.open_tab(tab, connection).await;
        subject.tab.rig.run(tab, "SELECT 1").await;
    }
    subject.tab.run("SELECT 1").await;
    has_connections(&mut subject, 8).await;
    subject.tab.rig.close().await;
}
