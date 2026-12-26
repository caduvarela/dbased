//! Real-keychain round trip, behind the `integration` feature. On Linux it needs a running
//! Secret Service and skips (does not fail) when none is usable; the Windows Credential
//! Manager is always there, so on Windows any failure fails the test.
#![cfg(all(
    feature = "integration",
    any(target_os = "linux", target_os = "windows")
))]

use dbased_commands::ConnectionId;
use dbased_core::{KeychainSecretStore, SecretStore};
use secrecy::{ExposeSecret, SecretString};

#[test]
fn round_trips_through_the_platform_keychain() {
    let keychain = match KeychainSecretStore::new() {
        Ok(keychain) => keychain,
        Err(error) => {
            assert!(cfg!(target_os = "linux"), "no credential store: {error}");
            eprintln!("skipped: no Secret Service available ({error})");
            return;
        }
    };
    // @NOTE: a throwaway id far from real ones; real entries are never touched.
    let id = ConnectionId(u64::MAX - u64::from(std::process::id()));
    let password = SecretString::from("integration-test-password".to_owned());

    // @NOTE: a locked keyring would prompt; treat any store failure as "not usable here".
    if let Err(error) = keychain.set(id, &password) {
        assert!(cfg!(target_os = "linux"), "cannot save: {error}");
        eprintln!("skipped: the Secret Service is not usable ({error})");
        return;
    }
    let found = keychain.get(id).expect("get").expect("saved password");
    assert_eq!(found.expose_secret(), "integration-test-password");
    keychain.delete(id).expect("delete");
    assert!(keychain.get(id).expect("get after delete").is_none());
}
