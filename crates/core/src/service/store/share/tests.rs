use std::path::{Path, PathBuf};

use dbased_commands::{
    ConnectionId, ConnectionSettings, ConnectionsFileProblem, Endpoint, Environment,
    EnvironmentColor, FileEndpoint, FolderId, ImportAction, ImportFound, ImportInvalid, ImportPlan,
    ImportWarning, PathProblem, ServerEndpoint, ServerKind, SshLogin, SshTunnel, TlsMode,
    TransactionMode,
};

use super::{Import, ImportOrder, SecretsToForget, Written};
use crate::CoreError;
use crate::service::store::{ConnectionChange, ConnectionStore, Snapshot};

struct Place {
    directory: tempfile::TempDir,
    store: ConnectionStore,
}

impl Place {
    fn empty() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = ConnectionStore::new(directory.path().join("config.toml"));
        Self { directory, store }
    }

    fn holding(config: &str) -> Self {
        let place = Self::empty();
        std::fs::write(place.store.path(), config).unwrap();
        place
    }

    fn file(&self, contents: impl AsRef<[u8]>) -> PathBuf {
        let path = self.directory.path().join("shared.toml");
        std::fs::write(&path, contents).unwrap();
        path
    }

    fn config(&self) -> Option<String> {
        std::fs::read_to_string(self.store.path()).ok()
    }

    fn save(&self, settings: ConnectionSettings, folder: Option<FolderId>) -> ConnectionId {
        let change = ConnectionChange {
            id: None,
            settings,
            password_saved: false,
            ssh_secret_saved: false,
            folder,
            highest_known_id: 0,
        };
        self.store.save_connection(&change, |_| Ok(())).unwrap().0
    }

    fn folder(&self, name: &str) -> FolderId {
        let snapshot = self.store.save_folder(None, name).unwrap();
        snapshot
            .folders
            .iter()
            .map(|folder| folder.id)
            .max()
            .unwrap()
    }

    fn export_everything(&self) -> PathBuf {
        let snapshot = self.store.load().unwrap();
        let folders: Vec<_> = snapshot.folders.iter().map(|folder| folder.id).collect();
        let connections: Vec<_> = snapshot.connections.iter().map(|known| known.id).collect();
        let path = self.directory.path().join("exported.toml");
        self.store
            .export_connections(&path, &folders, &connections)
            .unwrap();
        path
    }

    fn plan(&self, path: &Path) -> ImportPlan {
        self.store.plan_import(path).unwrap()
    }

    /// Reads and accepts what the dialog offers first.
    fn import(&self, path: &Path) -> Written {
        let plan = self.plan(path);
        let actions = defaults(&plan);
        self.import_as(path, &plan, &actions)
    }

    fn import_as(&self, path: &Path, plan: &ImportPlan, actions: &[ImportAction]) -> Written {
        match self.try_import(path, plan, actions).unwrap() {
            Import::Written(written) => written,
            Import::Stale(_) => panic!("the plan is current"),
        }
    }

    fn try_import(
        &self,
        path: &Path,
        plan: &ImportPlan,
        actions: &[ImportAction],
    ) -> Result<Import, CoreError> {
        self.store
            .import_connections(&order(path, plan, actions), |_| Ok(()))
    }
}

fn order<'a>(path: &'a Path, plan: &ImportPlan, actions: &'a [ImportAction]) -> ImportOrder<'a> {
    ImportOrder {
        path,
        plan: plan.id,
        actions,
        highest_known_id: 0,
    }
}

fn defaults(plan: &ImportPlan) -> Vec<ImportAction> {
    let of = |found: &ImportFound| match found {
        ImportFound::New { .. } | ImportFound::NameTaken { .. } => ImportAction::Add,
        ImportFound::Same { .. } | ImportFound::Invalid(_) => ImportAction::Skip,
    };
    plan.connections.iter().map(|one| of(&one.found)).collect()
}

fn server(name: &str) -> ConnectionSettings {
    ConnectionSettings::new(
        name,
        Endpoint::Server(ServerEndpoint {
            kind: ServerKind::Postgres,
            host: "127.0.0.1".into(),
            port: 54320,
            user: "demo".into(),
            database: "shop".into(),
            tls: TlsMode::VerifyFull,
            ca_file: None,
            ssh: None,
        }),
    )
}

fn endpoint(settings: &mut ConnectionSettings) -> &mut ServerEndpoint {
    match &mut settings.endpoint {
        Endpoint::Server(server) => server,
        Endpoint::File(_) => panic!("a server connection"),
    }
}

/// Every field a file carries, in several combinations.
fn varied() -> Vec<ConnectionSettings> {
    let mut plain = server("plain");
    plain.environment = Some(Environment::Development);

    let mut tunnelled = server("tunnelled");
    let inner = endpoint(&mut tunnelled);
    inner.kind = ServerKind::MySql;
    inner.tls = TlsMode::Require;
    inner.ca_file = Some("//dbased-test/ca.pem".into());
    inner.database = String::new();
    inner.ssh = Some(SshTunnel {
        host: "bastion".into(),
        port: Some(2222),
        user: Some("jump".into()),
        login: SshLogin::KeyFile("//dbased-test/key".into()),
    });
    tunnelled.environment = Some(Environment::Production);
    tunnelled.confirm_writes = false;
    tunnelled.transaction_mode = TransactionMode::Manual;
    tunnelled.read_only = true;

    let mut defaulted = server("defaulted");
    endpoint(&mut defaulted).ssh = Some(SshTunnel {
        host: "bastion".into(),
        port: None,
        user: None,
        login: SshLogin::MyKeys,
    });
    defaulted.environment = Some(Environment::Custom {
        name: "Lab \"one\"".into(),
        color: EnvironmentColor::Teal,
    });
    defaulted.confirm_writes = true;
    defaulted.transaction_mode = TransactionMode::Smart;

    let mut file = ConnectionSettings::new(
        "file",
        Endpoint::File(FileEndpoint {
            path: "//dbased-test/data.sqlite".into(),
        }),
    );
    file.read_only = true;
    file.environment = Some(Environment::Staging);
    vec![plain, tunnelled, defaulted, file]
}

/// Folders in order, then each connection with its folder's name, without ids.
fn shape(snapshot: &Snapshot) -> (Vec<String>, Vec<(Option<String>, ConnectionSettings)>) {
    let folders = snapshot.folders.iter().map(|folder| folder.name.clone());
    let connections = snapshot.connections.iter().map(|connection| {
        let folder = connection.folder.and_then(|id| {
            let found = snapshot.folders.iter().find(|folder| folder.id == id);
            found.map(|folder| folder.name.clone())
        });
        (folder, connection.settings.clone())
    });
    (folders.collect(), connections.collect())
}

fn problem_of(error: CoreError) -> ConnectionsFileProblem {
    match error {
        CoreError::ConnectionsFile(problem) => problem,
        other => panic!("expected a problem of the file, got {other:?}"),
    }
}

const ONE: &str = r#"format = 1

[[connections]]
name = "Sample"
kind = "postgres"
host = "127.0.0.1"
port = 54320
user = "demo"
database = "shop"
"#;

#[test]
fn an_export_imported_on_an_empty_store_is_equal_in_order_too() {
    let source = Place::empty();
    let second = source.folder("Second");
    let first = source.folder("First");
    source.folder("Empty");
    source.store.move_folder(first, Some(second)).unwrap();
    for (index, settings) in varied().into_iter().enumerate() {
        let folder = [Some(second), None, Some(first), Some(second)][index];
        source.save(settings, folder);
    }
    // @NOTE: an order other than that of creation, and two of one name.
    source.save(server("twin"), Some(first));
    let twin = source.save(server("twin"), Some(first));
    let before = source.store.load().unwrap().connections[0].id;
    source
        .store
        .move_connection(twin, Some(first), Some(before))
        .unwrap();
    let path = source.export_everything();

    let target = Place::empty();
    let written = target.import(&path);

    assert_eq!(written.counts.added, 6);
    assert_eq!(
        shape(&target.store.load().unwrap()),
        shape(&source.store.load().unwrap())
    );
    assert_eq!(target.plan(&path).unknown_keys, 0);
}

#[test]
fn importing_twice_adds_nothing() {
    let source = Place::empty();
    let folder = source.folder("Work");
    for settings in varied() {
        source.save(settings, Some(folder));
    }
    source.save(server("twin"), None);
    source.save(server("twin"), None);
    let path = source.export_everything();
    let target = Place::empty();
    target.import(&path);
    let config = target.config();

    for place in [&target, &source] {
        let plan = place.plan(&path);
        let all_same = plan
            .connections
            .iter()
            .all(|one| matches!(one.found, ImportFound::Same { .. }));
        assert!(all_same, "{plan:?}");
        assert!(plan.folders.iter().all(|folder| folder.exists));
        assert_eq!(place.import(&path).counts.added, 0);
    }
    assert_eq!(target.config(), config);
}

#[test]
fn importing_twice_beside_a_taken_name_adds_one_copy_only() {
    let place = Place::empty();
    let mut other = server("Sample");
    endpoint(&mut other).host = "db.test".into();
    place.save(other, None);
    let path = place.file(ONE);

    let first = place.plan(&path);
    let ImportFound::NameTaken { renamed, .. } = &first.connections[0].found else {
        panic!("{first:?}");
    };
    assert_eq!(renamed, "Sample (2)");
    assert_eq!(place.import(&path).counts.added, 1);
    let second = place.plan(&path);

    assert!(matches!(
        second.connections[0].found,
        ImportFound::Same { .. }
    ));
    assert_eq!(place.import(&path).counts.added, 0);
    let added = place.import_as(&path, &second, &[ImportAction::Add]);
    let snapshot = added.snapshot;
    let names: Vec<_> = snapshot
        .connections
        .iter()
        .map(|known| known.settings.name.as_str())
        .collect();
    assert_eq!(names, ["Sample", "Sample (2)", "Sample (3)"]);
}

#[test]
fn repeated_names_in_a_file_are_kept_or_renamed_against_the_saved_one() {
    let file = format!("{ONE}{}{}", &ONE[11..], ONE[11..].replace("54320", "1"));
    let empty = Place::empty();
    let path = empty.file(&file);
    empty.import(&path);
    let names: Vec<_> = empty
        .store
        .load()
        .unwrap()
        .connections
        .iter()
        .map(|known| known.settings.name.clone())
        .collect();
    assert_eq!(names, ["Sample", "Sample", "Sample"]);

    let taken = Place::empty();
    let mut other = server("Sample");
    other.read_only = true;
    taken.save(other, None);
    let path = taken.file(&file);
    let plan = taken.plan(&path);

    let found: Vec<_> = plan
        .connections
        .iter()
        .map(|one| match &one.found {
            ImportFound::NameTaken { renamed, .. } => format!("taken, {renamed}"),
            ImportFound::New { settings, .. } => format!("new, {}", settings.name),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        found,
        ["taken, Sample (2)", "new, Sample (3)", "new, Sample (4)"]
    );
    taken.import(&path);
    assert_eq!(taken.import(&path).counts.added, 0);
}

#[test]
fn nothing_secret_or_of_this_machine_is_in_the_file() {
    let config = r#"
[ids]
last_connection = 7131

[[folders]]
id = 9177
name = "Work"
position = 4411

[[connections]]
id = 7129
name = "Marked"
folder = 9177
position = 5521
kind = "postgres"
host = "127.0.0.1"
port = 54320
user = "demo"
database = "shop"
tls = "verify-full"
password = "MARK-typed-password"
password_saved = true

[connections.ssh]
host = "bastion"
login = "password"
secret_saved = true
passphrase = "MARK-typed-passphrase"
"#;
    let place = Place::holding(config);
    std::fs::write(place.store.known_hosts_path(), "MARK-trusted-host").unwrap();

    let written = std::fs::read(place.export_everything()).unwrap();

    let written = String::from_utf8(written).unwrap();
    for absent in [
        "MARK",
        "saved",
        "password_",
        "passphrase",
        "secret",
        "id =",
        "7129",
        "9177",
        "5521",
        "4411",
        "7131",
        "position",
    ] {
        assert!(!written.contains(absent), "`{absent}` in:\n{written}");
    }
    assert!(written.contains("login = \"password\""), "{written}");
}

#[cfg(unix)]
#[test]
fn the_file_is_readable_by_the_user_only() {
    use std::os::unix::fs::PermissionsExt as _;

    let place = Place::empty();
    place.save(server("a"), None);
    let old = place.directory.path().join("exported.toml");
    std::fs::write(&old, "old").unwrap();

    let path = place.export_everything();

    let mode = std::fs::metadata(path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn only_what_was_chosen_is_exported_with_the_folders_it_is_in() {
    let place = Place::empty();
    let used = place.folder("Used");
    let listed = place.folder("Listed");
    place.folder("Left out");
    let wanted = place.save(server("wanted"), Some(used));
    place.save(server("other"), None);
    let path = place.directory.path().join("some.toml");

    place
        .store
        .export_connections(&path, &[listed], &[wanted])
        .unwrap();

    let plan = Place::empty().plan(&path);
    let folders: Vec<_> = plan.folders.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(folders, ["Used", "Listed"]);
    assert_eq!(plan.connections.len(), 1);
    let unknown = place
        .store
        .export_connections(&path, &[], &[ConnectionId(99)]);
    assert!(matches!(unknown, Err(CoreError::UnknownConnection)));
    let over_itself = place
        .store
        .export_connections(place.store.path(), &[], &[wanted]);
    assert!(matches!(over_itself, Err(CoreError::Configuration(_))));
    assert_eq!(place.store.load().unwrap().connections.len(), 2);
}

#[test]
fn a_large_a_cut_a_newer_or_a_foreign_file_is_refused_with_the_store_untouched() {
    let place = Place::empty();
    place.save(server("kept"), None);
    let config = place.config();
    let large = format!("{ONE}# {}\n", "x".repeat(6 * 1024 * 1024));
    // @NOTE: a newer format is refused whatever else it holds.
    let newer = "format = 2\nconnections = 5\n";
    let cases: [(&[u8], ConnectionsFileProblem); 8] = [
        (large.as_bytes(), ConnectionsFileProblem::TooLarge),
        (
            &ONE.as_bytes()[..ONE.find("127").unwrap() + 2],
            ConnectionsFileProblem::Unreadable,
        ),
        (
            newer.as_bytes(),
            ConnectionsFileProblem::Newer { format: 2 },
        ),
        (b"", ConnectionsFileProblem::Unreadable),
        (b"format = 0\n", ConnectionsFileProblem::Unreadable),
        (b"format = \"1\"\n", ConnectionsFileProblem::Unreadable),
        (b"\xff\xfe\x00", ConnectionsFileProblem::Unreadable),
        (
            b"format = 1\nconnections = 3\n",
            ConnectionsFileProblem::Unreadable,
        ),
    ];

    for (contents, expected) in cases {
        let path = place.file(contents);
        let refused = place.store.plan_import(&path).unwrap_err();
        assert_eq!(problem_of(refused), expected);
    }
    let folder = place.store.plan_import(place.directory.path()).unwrap_err();
    assert_eq!(problem_of(folder), ConnectionsFileProblem::Unreadable);
    assert_eq!(place.config(), config);
}

#[test]
fn too_many_entries_are_refused() {
    let place = Place::empty();
    for key in ["connections", "folders"] {
        let entries = "{},".repeat(5_001);
        let path = place.file(format!("format = 1\n{key} = [{entries}]\n"));

        let refused = place.store.plan_import(&path).unwrap_err();

        assert_eq!(problem_of(refused), ConnectionsFileProblem::TooMany);
    }
}

#[test]
fn as_many_connections_as_allowed_are_imported() {
    let entry = "{name=\"a\",kind=\"sqlite\",path=\"//dbased-test/a\"},";
    let file = format!("format = 1\nconnections = [{}]\n", entry.repeat(5_000));
    let place = Place::empty();
    let path = place.file(file);

    assert_eq!(place.import(&path).counts.added, 5_000);
    assert_eq!(place.import(&path).counts.added, 0);
}

#[test]
fn hostile_text_neither_breaks_the_reader_nor_reaches_a_saved_name() {
    let place = Place::empty();
    let deep_arrays = format!(
        "format = 1\nx = {}{}\n",
        "[".repeat(100_000),
        "]".repeat(100_000)
    );
    let deep_keys = format!("format = 1\n{}b = 1\n", "a.".repeat(100_000));
    for deep in [deep_arrays, deep_keys] {
        let path = place.file(deep);
        let refused = place.store.plan_import(&path).unwrap_err();
        assert_eq!(problem_of(refused), ConnectionsFileProblem::Unreadable);
    }

    let huge = "n".repeat(1024 * 1024);
    let entries = [
        ONE[11..].replace("\"Sample\"", "\"a\\u001b[31m\\nb\""),
        ONE[11..].replace("\"demo\"", "\"de\\u0000mo\""),
        ONE[11..].replace("\"Sample\"", &format!("\"{huge}\"")),
        format!("[[connections]]\nname = \"{huge}\"\n"),
    ];
    let path = place.file(format!("format = 1\n{}", entries.concat()));
    let plan = place.plan(&path);

    let invalid = |field: &str| {
        ImportFound::Invalid(ImportInvalid::BadValue {
            field: field.into(),
        })
    };
    assert_eq!(plan.connections[0].found, invalid("name"));
    assert_eq!(plan.connections[0].name, "a[31mb");
    assert_eq!(plan.connections[1].found, invalid("user"));
    assert!(matches!(plan.connections[2].found, ImportFound::New { .. }));
    assert!(plan.connections[3].name.len() <= 100);
    place.import(&path);
    assert_eq!(place.import(&path).counts.added, 0);
}

#[test]
fn a_bad_connection_is_told_apart_and_the_others_are_imported() {
    let sample = &ONE[11..];
    let long = "f".repeat(61);
    let missing = sample.replace("host = \"127.0.0.1\"\n", "");
    let port = sample.replace("54320", "70000");
    let tls = format!("{sample}tls = \"maybe\"\n");
    let blank = sample.replace("\"Sample\"", "\"  \"");
    let unknown = format!("{sample}folder = \"Nowhere\"\n");
    let long_folder = format!("{sample}folder = \"{}\"\n", "f".repeat(61));
    let relative = "[[connections]]\nname = \"r\"\nkind = \"sqlite\"\npath = \"data.sqlite\"\n";
    let kind = sample.replace("postgres", "oracle");
    let ssh = format!("{sample}[connections.ssh]\nport = 22\n");
    let environment = format!("{sample}environment = \"qa\"\n");
    let flag = format!("{sample}read_only = \"yes\"\n");
    let good = format!("{sample}folder = \" local \"\n");
    let file = format!(
        r#"format = 1
[[folders]]
name = "Local"
[[folders]]
name = "{long}"
{missing}{port}{tls}{blank}{unknown}{long_folder}{relative}{kind}{ssh}{environment}{flag}{good}"#,
    );
    let place = Place::empty();
    let path = place.file(file);

    let plan = place.plan(&path);

    let missing = |field: &str| ImportInvalid::Missing {
        field: field.into(),
    };
    let bad = |field: &str| ImportInvalid::BadValue {
        field: field.into(),
    };
    let problems: Vec<_> = plan
        .connections
        .iter()
        .filter_map(|one| match &one.found {
            ImportFound::Invalid(problem) => Some(problem.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        problems,
        [
            missing("host"),
            bad("port"),
            bad("tls"),
            bad("name"),
            ImportInvalid::UnknownFolder {
                name: "Nowhere".into()
            },
            bad("folder"),
            ImportInvalid::Path(PathProblem::Relative),
            bad("kind"),
            missing("ssh.host"),
            bad("environment"),
            bad("read_only"),
        ]
    );
    let written = place.import(&path);
    assert_eq!((written.counts.added, written.counts.skipped), (1, 11));
    assert_eq!(written.snapshot.folders.len(), 1);
    assert!(written.snapshot.connections[0].folder.is_some());
}

#[test]
fn unknown_keys_are_counted_at_every_level_and_never_saved() {
    let file = format!(
        r#"format = 1
app = "9.9.9"
later = 1
[[folders]]
name = "Local"
color = "red"
{}password = "typed"
password_saved = true
id = 3
environment = {{ name = "Lab", icon = "x" }}
[connections.ssh]
host = "bastion"
secret_saved = true
[[connections]]
name = "broken"
extra = 1
"#,
        &ONE[11..]
    );
    let place = Place::empty();
    let path = place.file(file);

    assert_eq!(place.plan(&path).unknown_keys, 8);
    let written = place.import(&path);

    let saved = &written.snapshot.connections[0];
    assert!(!saved.password_saved && !saved.ssh_secret_saved);
    assert_eq!(saved.id, ConnectionId(1));
    assert!(!place.config().unwrap().contains("typed"));
}

#[test]
fn a_folder_of_the_same_name_in_another_case_is_used() {
    let place = Place::empty();
    place.folder("Local");
    let file = format!("{ONE}folder = \"LOCAL\"\n[[folders]]\nname = \"LOCAL\"\n");
    let path = place.file(file);

    let plan = place.plan(&path);
    let written = place.import(&path);

    assert!(plan.folders[0].exists);
    assert_eq!(written.snapshot.folders.len(), 1);
    let folder = written.snapshot.folders[0].id;
    assert_eq!(written.snapshot.connections[0].folder, Some(folder));
}

#[test]
fn a_folder_whose_connections_are_all_skipped_is_not_created() {
    let place = Place::empty();
    let file = format!(
        "{ONE}folder = \"Used\"\n[[folders]]\nname = \"Used\"\n[[folders]]\nname = \"Empty\"\n"
    );
    let path = place.file(file);
    let plan = place.plan(&path);

    let written = place.import_as(&path, &plan, &[ImportAction::Skip]);

    let names: Vec<_> = written
        .snapshot
        .folders
        .iter()
        .map(|folder| folder.name.as_str())
        .collect();
    assert_eq!(names, ["Empty"]);
}

#[test]
fn additions_come_last_where_the_order_was_arranged() {
    let place = Place::empty();
    let folder = place.folder("B");
    let other = place.folder("A");
    place.store.move_folder(other, Some(folder)).unwrap();
    let first = place.save(server("first"), Some(folder));
    let second = place.save(server("second"), Some(folder));
    place
        .store
        .move_connection(second, Some(folder), Some(first))
        .unwrap();
    let file =
        format!("{ONE}folder = \"b\"\n[[folders]]\nname = \"b\"\n[[folders]]\nname = \"New\"\n");
    let path = place.file(file);

    let (folders, connections) = shape(&place.import(&path).snapshot);

    assert_eq!(folders, ["A", "B", "New"]);
    let names: Vec<_> = connections.iter().map(|one| one.1.name.as_str()).collect();
    assert_eq!(names, ["second", "first", "Sample"]);
}

#[test]
fn warnings_tell_what_is_looser_than_suggested() {
    let place = Place::empty();
    let file =
        format!("{ONE}tls = \"require\"\nenvironment = \"production\"\nconfirm_writes = false\n");
    let path = place.file(file);

    let plan = place.plan(&path);

    let ImportFound::New { warnings, .. } = &plan.connections[0].found else {
        panic!("{plan:?}");
    };
    assert_eq!(
        warnings,
        &[ImportWarning::WeakTls, ImportWarning::WritesNotConfirmed]
    );
}

#[test]
fn what_the_file_leaves_out_is_read_towards_safety() {
    let place = Place::empty();
    let path = place.file(format!("{ONE}environment = \"production\"\n"));

    let written = place.import(&path);

    let mut settings = written.snapshot.connections[0].settings.clone();
    assert!(settings.confirm_writes);
    assert_eq!(endpoint(&mut settings).tls, TlsMode::VerifyFull);
}

#[test]
fn a_changed_file_or_store_answers_with_a_new_plan_and_writes_nothing() {
    let place = Place::empty();
    let path = place.file(ONE);
    let plan = place.plan(&path);
    place.save(server("meanwhile"), None);
    let config = place.config();

    let answer = place
        .try_import(&path, &plan, &[ImportAction::Add])
        .unwrap();
    let Import::Stale(again) = answer else {
        panic!("the store changed");
    };
    assert_ne!(again.id, plan.id);
    assert_eq!(place.config(), config);

    place.file(format!("{ONE}read_only = true\n"));
    let answer = place.try_import(&path, &again, &[ImportAction::Add]);
    assert!(matches!(answer, Ok(Import::Stale(_))));
    assert_eq!(place.config(), config);
}

#[test]
fn a_stale_plan_on_a_missing_config_creates_none() {
    let place = Place::empty();
    let path = place.file(ONE);
    let plan = place.plan(&path);
    place.file(format!("{ONE}read_only = true\n"));

    let answer = place.try_import(&path, &plan, &[ImportAction::Add]);

    assert!(matches!(answer, Ok(Import::Stale(_))));
    assert_eq!(place.config(), None);
}

#[test]
fn answers_that_do_not_fit_the_plan_are_refused() {
    let place = Place::empty();
    let path = place.file(format!("{ONE}[[connections]]\nname = \"broken\"\n"));
    let plan = place.plan(&path);
    let cases: [&[ImportAction]; 4] = [
        &[ImportAction::Add],
        &[ImportAction::Add, ImportAction::Skip, ImportAction::Skip],
        &[ImportAction::Replace, ImportAction::Skip],
        &[ImportAction::Skip, ImportAction::Add],
    ];

    for actions in cases {
        let refused = place.try_import(&path, &plan, actions);
        let Err(error) = refused else {
            panic!("{actions:?} was taken");
        };
        assert_eq!(problem_of(error), ConnectionsFileProblem::AnswersMismatch);
    }
    assert_eq!(place.config(), None);
}

/// A saved connection with both secrets, and a file that names it with `change` made to it.
fn replaced(change: impl FnOnce(&mut ConnectionSettings)) -> (Place, PathBuf) {
    let mut settings = server("Sample");
    endpoint(&mut settings).ssh = Some(SshTunnel {
        host: "bastion".into(),
        port: None,
        user: None,
        login: SshLogin::Password,
    });
    let source = Place::empty();
    let mut wanted = settings.clone();
    change(&mut wanted);
    source.save(wanted, None);
    let exported = source.export_everything();

    let place = Place::empty();
    let saved = ConnectionChange {
        id: None,
        settings,
        password_saved: true,
        ssh_secret_saved: true,
        folder: None,
        highest_known_id: 0,
    };
    place.store.save_connection(&saved, |_| Ok(())).unwrap();
    let path = place.file(std::fs::read(exported).unwrap());
    (place, path)
}

#[test]
fn replacing_forgets_the_secrets_before_the_write_when_it_leads_elsewhere() {
    let changes: [fn(&mut ConnectionSettings); 8] = [
        |settings| endpoint(settings).kind = ServerKind::MySql,
        |settings| endpoint(settings).host = "db.test".into(),
        |settings| endpoint(settings).port = 1,
        |settings| endpoint(settings).user = "root".into(),
        |settings| endpoint(settings).database = "other".into(),
        |settings| endpoint(settings).tls = TlsMode::Disable,
        |settings| endpoint(settings).ca_file = Some("//dbased-test/ca".into()),
        |settings| endpoint(settings).ssh = None,
    ];
    for change in changes {
        let (place, path) = replaced(change);
        let config = place.config();
        let plan = place.plan(&path);
        let ImportFound::NameTaken {
            forgets_secrets, ..
        } = plan.connections[0].found
        else {
            panic!("{plan:?}");
        };
        assert!(forgets_secrets);
        let actions = [ImportAction::Replace];
        let id = ConnectionId(1);

        // @NOTE: a keychain that refuses leaves the old destination in the file.
        let locked = place
            .store
            .import_connections(&order(&path, &plan, &actions), |_| {
                Err(CoreError::SecretStore("locked".into()))
            });
        assert!(matches!(locked, Err(CoreError::SecretStore(_))));
        assert_eq!(place.config(), config);

        let mut forgotten = Vec::new();
        let answer = place
            .store
            .import_connections(&order(&path, &plan, &actions), |secrets| {
                assert_eq!(place.config(), config, "nothing is written yet");
                forgotten.extend_from_slice(secrets);
                Ok(())
            })
            .unwrap();
        let Import::Written(written) = answer else {
            panic!("the plan is current");
        };

        let both = SecretsToForget {
            id,
            password: true,
            ssh: true,
        };
        assert_eq!(forgotten, [both]);
        let saved = &written.snapshot.connections[0];
        assert!(!saved.password_saved && !saved.ssh_secret_saved);
        assert_eq!((saved.id, written.counts.replaced), (id, 1));
    }
}

#[test]
fn replacing_keeps_the_secrets_when_the_destination_is_the_same() {
    let (place, path) = replaced(|settings| {
        settings.environment = Some(Environment::Production);
        settings.read_only = true;
        settings.transaction_mode = TransactionMode::Manual;
    });
    let plan = place.plan(&path);
    let ImportFound::NameTaken {
        forgets_secrets, ..
    } = plan.connections[0].found
    else {
        panic!("{plan:?}");
    };

    let written = place.import_as(&path, &plan, &[ImportAction::Replace]);

    assert!(!forgets_secrets);
    assert!(written.forgotten.is_empty());
    let saved = &written.snapshot.connections[0];
    assert!(saved.password_saved && saved.ssh_secret_saved);
    assert!(saved.settings.read_only);
}

#[test]
fn a_file_cut_at_any_line_imports_nothing() {
    let source = Place::empty();
    let folder = source.folder("Work");
    for settings in varied() {
        source.save(settings, Some(folder));
    }
    source.save(server("last"), None);
    let whole = std::fs::read_to_string(source.export_everything()).unwrap();
    let place = Place::empty();

    let ends: Vec<_> = whole.match_indices('\n').map(|(at, _)| at + 1).collect();
    for end in &ends[..ends.len() - 1] {
        let path = place.file(&whole[..*end]);
        // @NOTE: a cut above the numbers leaves a file with nothing in it.
        match place.store.plan_import(&path) {
            Ok(plan) => assert!(
                plan.connections.is_empty() && plan.folders.is_empty(),
                "{}",
                &whole[..*end]
            ),
            Err(error) => assert_eq!(problem_of(error), ConnectionsFileProblem::Unreadable),
        }
    }
    let path = place.file(&whole);
    assert_eq!(place.plan(&path).connections.len(), 5);
    assert_eq!(place.plan(&path).unknown_keys, 0);
}

#[test]
fn numbers_that_are_there_must_match_and_a_file_may_have_none() {
    let place = Place::empty();
    let top = &ONE[..11];
    let entry = &ONE[11..];
    for (numbers, end, accepted) in [
        ("", "", true),
        ("", "[end]\n", true),
        ("connection_count = 1\n", "[end]\n", true),
        ("folder_count = 0\nconnection_count = 1\n", "[end]\n", true),
        ("connection_count = 2\n", "[end]\n", false),
        ("folder_count = 1\n", "[end]\n", false),
        ("connection_count = \"1\"\n", "[end]\n", false),
        ("connection_count = 1\n", "", false),
    ] {
        let path = place.file(format!("{top}{numbers}{entry}{end}"));

        let read = place.store.plan_import(&path);

        assert_eq!(read.is_ok(), accepted, "{numbers}{end}");
    }
}
