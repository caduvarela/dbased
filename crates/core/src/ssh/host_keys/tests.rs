#![allow(clippy::unwrap_used)]

use russh::keys::PrivateKey;
use russh::keys::ssh_key::private::Ed25519Keypair;

use super::*;

fn key(seed: u8) -> PublicKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
        .public_key()
        .clone()
}

fn line(names: &str, seed: u8) -> String {
    format!("{names} {}\n", key(seed).to_openssh().unwrap())
}

struct Files {
    directory: tempfile::TempDir,
}

impl Files {
    fn new(theirs: &str, ours: &str) -> Self {
        let files = Self {
            directory: tempfile::tempdir().unwrap(),
        };
        fs::write(files.theirs(), theirs).unwrap();
        fs::write(files.own(), ours).unwrap();
        files
    }

    fn theirs(&self) -> PathBuf {
        self.directory.path().join("known_hosts")
    }

    fn own(&self) -> PathBuf {
        self.directory.path().join("ours")
    }

    fn read(&self, host: &str, port: u16) -> KnownHosts {
        KnownHosts::read(host, port, &[self.theirs()], &self.own()).unwrap()
    }
}

#[test]
fn equal_unknown_and_changed_are_told_apart_in_each_file() {
    let files = Files::new(&line("db", 1), &line("other", 2));

    assert_eq!(files.read("db", 22).verdict(&key(1)), Verdict::Known);
    assert_eq!(files.read("DB", 22).verdict(&key(1)), Verdict::Known);
    assert_eq!(files.read("other", 22).verdict(&key(2)), Verdict::Known);
    assert_eq!(files.read("new", 22).verdict(&key(1)), Verdict::Unknown);
    let Verdict::Changed(theirs) = files.read("db", 22).verdict(&key(3)) else {
        panic!("not changed");
    };
    assert_eq!((theirs.line, theirs.in_own_file), (1, false));
    assert_eq!(theirs.file, files.theirs());
    assert_eq!(theirs.fingerprint, fingerprint(&key(1)));
    let Verdict::Changed(ours) = files.read("other", 22).verdict(&key(3)) else {
        panic!("not changed");
    };
    assert!(ours.in_own_file);
}

#[test]
fn a_line_of_theirs_is_named_before_ours() {
    let files = Files::new(&format!("# comment\n{}", line("db", 1)), &line("db", 2));

    let Verdict::Changed(known) = files.read("db", 22).verdict(&key(3)) else {
        panic!("not changed");
    };

    assert_eq!((known.line, known.in_own_file), (2, false));
}

#[test]
fn revoked_wins_over_a_trusted_line() {
    let files = Files::new(&format!("@revoked {}", line("*", 1)), &line("db", 1));

    assert!(matches!(
        files.read("db", 22).verdict(&key(1)),
        Verdict::Revoked(_)
    ));
    // @NOTE: a revoked line trusts nothing else either.
    assert_eq!(files.read("new", 22).verdict(&key(2)), Verdict::Unknown);
}

#[test]
fn hashed_names_patterns_and_other_ports_match_as_in_openssh() {
    // @NOTE: `ssh-keygen -H` of a line for `[db.example]:2222`, computed with ring here.
    let salt = [7u8; 20];
    let hash = hmac::sign(
        &hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &salt),
        b"[db.example]:2222",
    );
    let hashed = HostPatterns::HashedName {
        salt: salt.to_vec(),
        hash: hash.as_ref().try_into().unwrap(),
    }
    .to_string();
    let files = Files::new(
        &[
            line(&hashed, 1),
            line("*.internal,!old.internal", 2),
            line("web?", 3),
        ]
        .concat(),
        "",
    );

    assert_eq!(
        files.read("db.example", 2222).verdict(&key(1)),
        Verdict::Known
    );
    assert_eq!(
        files.read("db.example", 22).verdict(&key(1)),
        Verdict::Unknown
    );
    assert_eq!(
        files.read("a.internal", 22).verdict(&key(2)),
        Verdict::Known
    );
    assert_eq!(
        files.read("old.internal", 22).verdict(&key(2)),
        Verdict::Unknown
    );
    assert_eq!(files.read("web1", 22).verdict(&key(3)), Verdict::Known);
    assert_eq!(files.read("web12", 22).verdict(&key(3)), Verdict::Unknown);
    assert_eq!(
        files.read("a.internal", 23).verdict(&key(2)),
        Verdict::Unknown
    );
}

#[test]
fn a_damaged_line_and_an_authority_are_skipped() {
    let text = format!(
        "db ssh-ed25519 not-base64\n@gibberish db x\n@cert-authority {}{}",
        line("db", 2),
        line("db", 1)
    );
    let files = Files::new(&text, "");

    assert_eq!(files.read("db", 22).verdict(&key(1)), Verdict::Known);
    assert!(matches!(
        files.read("db", 22).verdict(&key(2)),
        Verdict::Changed(_)
    ));
}

#[test]
fn a_file_that_cannot_be_read_is_an_error() {
    let files = Files::new("", "");
    let directory = files.directory.path().to_path_buf();

    let result = KnownHosts::read("db", 22, &[directory], &files.own());

    assert!(matches!(result, Err(SshError::KnownHostsFile { .. })));
}

#[test]
fn trusting_writes_only_our_file_and_forgetting_removes_only_this_server() {
    let theirs = line("db", 9);
    let files = Files::new(&theirs, &line("kept", 2));
    let own = files.directory.path().join("sub/known_hosts");
    let shown = KnownHosts::read("db.example", 2222, &[], &own)
        .unwrap()
        .host_key(&key(1))
        .unwrap();

    trust_host_key(&own, &shown).unwrap();
    trust_host_key(&own, &shown).unwrap();

    let saved = fs::read_to_string(&own).unwrap();
    assert_eq!(saved.lines().count(), 1);
    assert!(saved.starts_with("[db.example]:2222 ssh-ed25519 "));
    let read = KnownHosts::read("db.example", 2222, &[], &own).unwrap();
    assert_eq!(read.verdict(&key(1)), Verdict::Known);
    assert_eq!(fs::read_to_string(files.theirs()).unwrap(), theirs);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&own).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let revoked = format!("@revoked {}", line("[db.example]:2222", 5));
    let others = line("kept", 2);
    fs::write(&own, format!("{saved}{revoked}{others}")).unwrap();
    forget_host_key(&own, &shown).unwrap();

    assert_eq!(
        fs::read_to_string(&own).unwrap(),
        format!("{revoked}{others}")
    );
}

#[test]
fn a_name_that_would_add_patterns_or_lines_is_never_written() {
    let files = Files::new("", "");
    let good = files.read("db", 22).host_key(&key(1)).unwrap();

    for name in ["*", "a,b", "a\nb", "a b", ""] {
        let mut hostile = good.clone();
        hostile.host = name.to_string();
        assert!(trust_host_key(&files.own(), &hostile).is_err(), "{name:?}");
    }
    assert_eq!(fs::read_to_string(files.own()).unwrap(), "");
}

#[test]
fn known_kinds_are_asked_for_first() {
    let files = Files::new(&line("db", 1), "");
    let preferred = [
        Algorithm::Rsa {
            hash: Some(HashAlg::Sha512),
        },
        Algorithm::Ed25519,
    ];

    let ordered = files.read("db", 22).known_kinds_first(&preferred);
    let unchanged = files.read("new", 22).known_kinds_first(&preferred);

    assert_eq!(ordered[0], Algorithm::Ed25519);
    assert_eq!(ordered.len(), 2);
    assert_eq!(unchanged, preferred);
}
