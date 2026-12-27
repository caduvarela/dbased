//! The certificate file and the tunnel in the config file (docs/PROJECT.md 28.8).

use dbased_commands::{Endpoint, ServerEndpoint, SshLogin, SshTunnel, TlsMode};

use super::decode::decode;
use super::edit::{entry_of, write_connection};

const RECORD: &str = r#"
[[connections]]
id = 1
name = "a"
kind = "postgres"
host = "db"
port = 5432
user = "ana"
database = "shop"
tls = "require"
password_saved = true
"#;

fn server(text: &str) -> ServerEndpoint {
    let mut contents = decode(text).unwrap();
    let connection = contents.connections.remove(0).value;
    match connection.settings.endpoint {
        Endpoint::Server(server) => server,
        Endpoint::File(_) => panic!("expected a server"),
    }
}

fn rewritten(text: &str, change: impl FnOnce(&mut ServerEndpoint)) -> String {
    let mut contents = decode(text).unwrap();
    let mut connection = contents.connections.remove(0).value;
    if let Endpoint::Server(server) = &mut connection.settings.endpoint {
        change(server);
    }
    let mut document: toml_edit::DocumentMut = text.parse().unwrap();
    let table = entry_of(&mut document, "connections", 1).unwrap();
    write_connection(
        table,
        &connection.settings,
        connection.password_saved,
        connection.ssh_secret_saved,
    )
    .unwrap();
    document.to_string()
}

#[test]
fn a_record_of_version_0_2_loads_and_is_written_unchanged() {
    let loaded = server(RECORD);

    assert_eq!(loaded.tls, TlsMode::Require);
    assert_eq!(loaded.ca_file, None);
    assert_eq!(loaded.ssh, None);
    assert_eq!(rewritten(RECORD, |_| {}), RECORD);
}

#[test]
fn verified_and_its_certificate_file_survive_a_save() {
    let text = rewritten(RECORD, |server| {
        server.tls = TlsMode::VerifyFull;
        server.ca_file = Some("/certs/authority.pem".into());
    });

    assert!(text.contains(r#"tls = "verify-full""#), "{text}");
    let loaded = server(&text);
    assert_eq!(loaded.tls, TlsMode::VerifyFull);
    assert_eq!(loaded.ca_file, Some("/certs/authority.pem".into()));
    let removed = rewritten(&text, |server| server.ca_file = None);
    assert!(!removed.contains("ca_file"), "{removed}");
}

#[test]
fn each_login_survives_a_save() {
    let logins = [
        SshLogin::MyKeys,
        SshLogin::Password,
        SshLogin::KeyFile("/home/ana/.ssh/work".into()),
    ];
    for login in logins {
        let tunnel = SshTunnel {
            host: "bastion".to_owned(),
            port: Some(2222),
            user: Some("ana".to_owned()),
            login,
        };
        let text = rewritten(RECORD, |server| server.ssh = Some(tunnel.clone()));

        assert_eq!(server(&text).ssh, Some(tunnel), "{text}");
        let removed = rewritten(&text, |server| server.ssh = None);
        assert_eq!(server(&removed).ssh, None);
        assert!(!removed.contains("bastion"), "{removed}");
    }
}

#[test]
fn a_table_with_only_the_server_uses_my_keys() {
    let text = format!("{RECORD}\n[connections.ssh]\nhost = \"bastion\"\n");

    let tunnel = server(&text).ssh.unwrap();

    assert_eq!(tunnel.login, SshLogin::MyKeys);
    assert_eq!((tunnel.port, tunnel.user), (None, None));
}

#[test]
fn a_damaged_value_never_loads_as_something_weaker() {
    let tables = [
        "ssh = \"bastion\"",
        "ssh = {}",
        "ssh = { host = \"\" }",
        "ssh = { host = 5 }",
        "ssh = { host = \"b\", port = 0 }",
        "ssh = { host = \"b\", port = 70000 }",
        "ssh = { host = \"b\", login = \"telepathy\" }",
        "ssh = { host = \"b\", login = \"key-file\" }",
        "ca_file = 5",
    ];
    for line in tables {
        let text = format!("{RECORD}{line}\n");
        assert!(decode(&text).is_err(), "{line}");
    }
    for mode in ["verify-ca", "Verify-Full", "verified"] {
        let text = RECORD.replace("\"require\"", &format!("\"{mode}\""));
        assert!(decode(&text).is_err(), "{mode}");
    }
}
