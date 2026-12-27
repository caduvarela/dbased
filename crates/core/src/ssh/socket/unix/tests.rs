#![allow(clippy::unwrap_used)]

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::*;

fn runtime_directory() -> (tempfile::TempDir, HashMap<String, String>) {
    let base = tempfile::Builder::new()
        .prefix("dbt")
        .tempdir_in("/tmp")
        .unwrap();
    let variables = HashMap::from([(
        "XDG_RUNTIME_DIR".to_string(),
        base.path().to_string_lossy().into_owned(),
    )]);
    (base, variables)
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn the_socket_is_private_takes_our_own_process_and_goes_with_the_tunnel() {
    let (base, variables) = runtime_directory();
    let (listener, directory, endpoint) = LocalListener::bind(5432, &variables).await.unwrap();
    let Endpoint::Unix {
        directory: path,
        socket,
    } = endpoint
    else {
        panic!("not a Unix socket");
    };

    assert!(path.starts_with(base.path()));
    assert_eq!(socket.file_name().unwrap(), ".s.PGSQL.5432");
    assert_eq!(mode(&path), 0o700);
    assert_eq!(mode(&socket), 0o600);
    let mut client = UnixStream::connect(&socket).await.unwrap();
    let mut server = listener.accept().await.unwrap();
    client.write_all(b"hi").await.unwrap();
    let mut received = [0; 2];
    server.read_exact(&mut received).await.unwrap();
    assert_eq!(&received, b"hi");

    drop(listener);
    drop(directory);
    assert!(!path.exists());
}

#[tokio::test]
async fn what_a_crash_left_is_removed_and_a_live_tunnel_is_kept() {
    let (base, variables) = runtime_directory();
    let (_listener, live, _) = LocalListener::bind(5432, &variables).await.unwrap();
    // @NOTE: as after a crash: the files stay and nothing holds the lock.
    let crashed = base.path().join("dbased-ssh-crashed");
    fs::create_dir(&crashed).unwrap();
    fs::write(crashed.join(LOCK), "").unwrap();
    fs::write(crashed.join(".s.PGSQL.3306"), "").unwrap();
    let just_made = base.path().join("dbased-ssh-new");
    fs::create_dir(&just_made).unwrap();
    let unrelated = base.path().join("dbased-ssh-full");
    fs::create_dir(&unrelated).unwrap();
    fs::write(unrelated.join(LOCK), "").unwrap();
    fs::write(unrelated.join("notes"), "keep").unwrap();

    remove_stale_sockets(&variables).await;

    assert!(!crashed.exists());
    assert!(live.path.exists());
    assert!(just_made.exists());
    assert!(unrelated.join("notes").exists());
}

#[tokio::test]
async fn a_link_with_our_prefix_is_not_followed() {
    let (base, variables) = runtime_directory();
    let target = base.path().join("target");
    fs::create_dir(&target).unwrap();
    fs::write(target.join(LOCK), "").unwrap();
    std::os::unix::fs::symlink(&target, base.path().join("dbased-ssh-link")).unwrap();

    remove_stale_sockets(&variables).await;

    assert!(target.join(LOCK).exists());
}
