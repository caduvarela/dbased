#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use super::*;

fn environment(home: &Path) -> SshEnvironment {
    let mut environment = SshEnvironment::from_system(
        home.to_path_buf(),
        home.join("ours"),
        Duration::from_secs(30),
        None,
    );
    environment
        .variables
        .insert("USER".to_string(), "carlos".to_string());
    environment
}

fn request(name: &str) -> ServerRequest {
    ServerRequest {
        name: name.to_string(),
        port: None,
        user: None,
    }
}

const PLAIN: &str = "host h
user ana
hostname h.example
port 22
addressfamily any
canonicalizehostname false
stricthostkeychecking ask
identitiesonly no
identityfile ~/.ssh/id_rsa
identityfile ~/.ssh/id_ecdsa
identityfile ~/.ssh/id_ed25519
canonicaldomains none
globalknownhostsfile /etc/ssh/ssh_known_hosts /etc/ssh/ssh_known_hosts2
userknownhostsfile /home/c/.ssh/known_hosts
";

fn parsed(output: &str) -> Result<ResolvedServer, SshError> {
    let home = Path::new("/home/c");
    from_output(&environment(home), &request("h"), output)
}

#[test]
fn defaults_become_our_three_keys_in_order() {
    let server = parsed(PLAIN).unwrap();

    assert_eq!(server.host, "h.example");
    assert_eq!(server.user, "ana");
    assert_eq!(server.port, 22);
    let names: Vec<_> = server
        .identity_files
        .iter()
        .map(|file| file.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(names, ["id_ed25519", "id_ecdsa", "id_rsa"]);
    assert_eq!(server.known_hosts.len(), 3);
    assert_eq!(server.agent, AgentChoice::Default);
    assert!(!server.strict_host_keys);
}

#[test]
fn every_option_that_cannot_be_honoured_is_refused_by_name() {
    for (line, name) in [
        ("proxyjump bastion", "ProxyJump"),
        ("proxycommand nc %h %p", "ProxyCommand"),
        ("knownhostscommand /bin/x", "KnownHostsCommand"),
        ("revokedhostkeys /r", "RevokedHostKeys"),
        ("bindaddress 1.2.3.4", "BindAddress"),
        ("bindinterface eth0", "BindInterface"),
        ("certificatefile ~/c", "CertificateFile"),
        ("pkcs11provider /x.so", "PKCS11Provider"),
    ] {
        let result = parsed(&format!("{PLAIN}{line}\n"));

        assert_eq!(
            result.unwrap_err(),
            SshError::Unsupported(Unsupported::Option(name.to_string()))
        );
    }
    let canonical = PLAIN
        .replace("canonicalizehostname false", "canonicalizehostname true")
        .replace("canonicaldomains none", "canonicaldomains example.org");
    assert!(parsed(&canonical).is_err());
    assert!(parsed(&format!("{PLAIN}proxycommand none\nproxyjump none\n")).is_ok());
}

#[test]
fn agent_alias_and_strictness_are_taken() {
    let output = format!("{PLAIN}hostkeyalias real\nidentityagent none\n")
        .replace("checking ask", "checking true")
        .replace("addressfamily any", "addressfamily inet6");

    let server = parsed(&output).unwrap();

    assert_eq!(server.agent, AgentChoice::Disabled);
    assert_eq!(server.host_key_name(), ("real".to_string(), 22));
    assert!(server.strict_host_keys);
    assert_eq!(server.address_family, AddressFamily::Ipv6);
}

#[tokio::test]
async fn hostile_names_never_reach_ssh() {
    let directory = tempfile::tempdir().unwrap();
    let mut environment = environment(directory.path());
    // @NOTE: would fail with another error if it were run.
    environment.ssh_program = directory.path().to_path_buf();

    for name in ["-oProxyCommand=x", "a b", "a$(x)", "a;b", "a\nb", ""] {
        let result = resolve(&environment, &request(name)).await;
        assert!(
            matches!(
                result,
                Err(SshError::Unsupported(Unsupported::ServerName(_)))
            ),
            "{name:?}"
        );
    }
    let mut hostile_user = request("h");
    hostile_user.user = Some("-x".to_string());
    assert!(resolve(&environment, &hostile_user).await.is_err());
}

#[tokio::test]
async fn without_ssh_the_name_is_a_plain_host_and_an_unread_config_is_said() {
    let directory = tempfile::tempdir().unwrap();
    let mut environment = environment(directory.path());
    environment.ssh_program = directory.path().join("no-such-ssh");
    fs::create_dir(directory.path().join(".ssh")).unwrap();

    let without_config = resolve(&environment, &request("ana@db.example"))
        .await
        .unwrap();
    fs::write(directory.path().join(".ssh/config"), "Host x\n").unwrap();
    let with_config = resolve(&environment, &request("db.example")).await.unwrap();

    assert_eq!(without_config.host, "db.example");
    assert_eq!(without_config.user, "ana");
    assert_eq!(without_config.port, 22);
    assert!(without_config.ignored_config.is_none());
    assert!(with_config.ignored_config.is_some());
    assert_eq!(with_config.user, "carlos");
}

/// With the real `ssh`; skipped where there is none.
#[tokio::test]
async fn the_system_ssh_resolves_an_included_config_and_the_form_wins() {
    let directory = tempfile::tempdir().unwrap();
    let mut environment = environment(directory.path());
    let included = directory.path().join("included");
    let config = directory.path().join("config");
    fs::write(
        &included,
        "Host work\n HostName 10.1.2.3\n Port 2222\n User ana\n IdentityFile ~/.ssh/work\n",
    )
    .unwrap();
    // @NOTE: forward slashes, which ssh takes on Windows too.
    let include = included.to_string_lossy().replace('\\', "/");
    fs::write(&config, format!("Include \"{include}\"\n")).unwrap();
    environment.config_file = Some(config);

    let from_config = resolve(&environment, &request("work")).await.unwrap();
    if from_config.ignored_config.is_some() || from_config.host == "work" {
        eprintln!("skipped: no ssh on this machine");
        return;
    }
    let mut typed = request("work");
    typed.port = Some(2200);
    typed.user = Some("bob".to_string());
    let overridden = resolve(&environment, &typed).await.unwrap();

    assert_eq!(from_config.host, "10.1.2.3");
    assert_eq!(from_config.port, 2222);
    assert_eq!(from_config.user, "ana");
    assert_eq!(
        from_config.identity_files,
        [directory.path().join(".ssh/work")]
    );
    assert_eq!((overridden.port, overridden.user.as_str()), (2200, "bob"));
}
