//! `[limits]` in the config file and `SetLimits` in the running Core (docs/PROJECT.md Part 24).

use std::time::Duration;

use dbased_commands::{
    Command, ErrorKind, Event, LIMIT_SPECS, LimitKey, Limits, PasswordSource, RequestId,
};

use super::ConnectionStore;
use super::test_support::{Harness, failed_kind};

fn set(request: u64, changes: &[(LimitKey, u64)]) -> Command {
    Command::SetLimits {
        request: RequestId(request),
        changes: changes.to_vec(),
    }
}

fn store_holding(config: &str) -> (tempfile::TempDir, ConnectionStore) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    std::fs::write(&path, config).unwrap();
    (directory, ConnectionStore::new(path))
}

#[test]
fn every_key_is_read_from_the_file_and_kept_in_range() {
    for spec in LIMIT_SPECS {
        let name = spec.name;
        let above = spec.max + 1;
        for (line, in_force) in [
            (String::new(), spec.default),
            (format!("{name} = {}", spec.min), spec.min),
            (format!("{name} = -5"), spec.min),
            (format!("{name} = {above}"), spec.max),
            (format!("{name} = \"10\""), spec.default),
            (format!("{name} = 1.5"), spec.default),
        ] {
            let config = format!("[limits]\n{line}\n");
            let (_directory, store) = store_holding(&config);

            assert_eq!(store.limits().get(spec.key), in_force, "{line}");
        }
    }
}

#[test]
fn a_file_that_is_not_toml_gives_the_defaults() {
    let (_directory, store) = store_holding("[limits\ncopy_mb = ");

    assert_eq!(store.limits(), Limits::default());
}

#[tokio::test]
async fn a_change_is_written_around_comments_and_a_default_leaves_the_file() {
    let harness = Harness::new().await;
    std::fs::create_dir_all(harness.config_path.parent().unwrap()).unwrap();
    let before = "# mine\n[limits]\ncopy_mb = 20 # big copies\nmax_rows = 1\n";
    std::fs::write(&harness.config_path, before).unwrap();

    let changes = [(LimitKey::CopyMb, 30), (LimitKey::ClosedTabs, 500)];
    let events = harness.request(set(1, &changes), RequestId(1)).await;

    assert!(matches!(
        events.last(),
        Some(Event::RequestCompleted { .. })
    ));
    let written = std::fs::read_to_string(&harness.config_path).unwrap();
    assert_eq!(
        written,
        "# mine\n[limits]\ncopy_mb = 30 # big copies\nmax_rows = 1\nclosed_tabs = 100\n"
    );

    let default = Limits::default().get(LimitKey::CopyMb);
    let change = [(LimitKey::CopyMb, default)];
    harness.request(set(2, &change), RequestId(2)).await;

    let written = std::fs::read_to_string(&harness.config_path).unwrap();
    assert!(!written.contains("copy_mb"), "{written}");
    assert!(written.contains("# mine"), "{written}");
    harness.shut_down().await;
}

#[tokio::test]
async fn an_invalid_file_refuses_the_change_and_stays_as_it_is() {
    let harness = Harness::new().await;
    std::fs::create_dir_all(harness.config_path.parent().unwrap()).unwrap();
    std::fs::write(&harness.config_path, "[limits\n").unwrap();

    let changes = [(LimitKey::CopyMb, 30)];
    let events = harness.request(set(1, &changes), RequestId(1)).await;

    assert_eq!(failed_kind(events.last().unwrap()), ErrorKind::Storage);
    let written = std::fs::read_to_string(&harness.config_path).unwrap();
    assert_eq!(written, "[limits\n");
    harness.shut_down().await;
}

#[tokio::test]
async fn a_new_connection_time_applies_to_the_next_connect() {
    let harness = Harness::new().await;
    let id = harness.save(1, None, "shop").await;
    harness.connect(2, id, PasswordSource::None).await;
    let change = [(LimitKey::ConnectSeconds, 90)];
    harness.request(set(3, &change), RequestId(3)).await;
    let other = harness.save(4, None, "other").await;
    harness.connect(5, other, PasswordSource::None).await;

    let given = harness.connector.timeouts_given.lock().unwrap().clone();

    assert_eq!(given, [Duration::from_secs(15), Duration::from_secs(90)]);
    harness.shut_down().await;
}

#[tokio::test]
async fn the_names_asked_for_follow_the_limit() {
    let harness = Harness::new().await;
    let id = harness.save(1, None, "shop").await;
    harness.connect(2, id, PasswordSource::None).await;
    let change = [(LimitKey::IndexedObjects, 2_000)];
    harness.request(set(3, &change), RequestId(3)).await;

    let command = Command::LoadObjectNames {
        request: RequestId(4),
        connection: id,
    };
    harness.request(command, RequestId(4)).await;

    let asked = harness.connector.names.limits_asked.lock().unwrap().clone();
    assert_eq!(asked, [2_000]);
    harness.shut_down().await;
}
