//! Key files, in the forms `ssh` takes: OpenSSH, PEM, PKCS#8 and PuTTY.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use russh::keys::{Algorithm, PrivateKey, PublicKey, decode_secret_key};
use secrecy::{ExposeSecret as _, SecretString};

use super::error::SshError;

/// One key of the user, as far as it can be read without a passphrase.
pub(crate) struct KeyFile {
    pub path: PathBuf,
    /// Known also for an encrypted key in OpenSSH's form, or with a `.pub` beside it.
    pub public: Option<PublicKey>,
    /// Set when the file needs no passphrase.
    pub ready: Option<Arc<PrivateKey>>,
    /// The content of an encrypted key. The key inside stays encrypted.
    encrypted: Option<String>,
}

impl KeyFile {
    pub(crate) fn is_encrypted(&self) -> bool {
        self.encrypted.is_some()
    }
}

/// `None` when there is neither the file nor its `.pub`.
pub(crate) fn read(path: &Path) -> Result<Option<KeyFile>, SshError> {
    let unusable = |detail: String| SshError::KeyFile {
        path: path.to_path_buf(),
        detail,
    };
    let mut beside = path.as_os_str().to_owned();
    beside.push(".pub");
    let public_beside = read_public(Path::new(&beside));
    let mut file = KeyFile {
        path: path.to_path_buf(),
        public: public_beside,
        ready: None,
        encrypted: None,
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        // @NOTE: the key may live only in the agent or on a token.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(file.public.is_some().then_some(file));
        }
        Err(error) => return Err(unusable(error.to_string())),
    };
    // @NOTE: `IdentityFile` may name the public half of a key that the agent holds.
    if let Ok(public) = PublicKey::from_openssh(text.trim()) {
        file.public = Some(public);
        return Ok(Some(file));
    }
    let openssh = PrivateKey::from_openssh(&text).ok();
    if let Some(key) = &openssh {
        file.public = Some(key.public_key().clone());
    }
    let is_encrypted = match &openssh {
        Some(key) => key.is_encrypted(),
        None => text.contains("ENCRYPTED"),
    };
    if is_encrypted {
        file.encrypted = Some(text);
        return Ok(Some(file));
    }
    let key = decode_secret_key(&text, None).map_err(|error| unusable(error.to_string()))?;
    file.public = Some(key.public_key().clone());
    // @NOTE: a security key needs its token to sign, which only the agent can use.
    if !matches!(
        key.algorithm(),
        Algorithm::SkEcdsaSha2NistP256 | Algorithm::SkEd25519
    ) {
        file.ready = Some(Arc::new(key));
    }
    Ok(Some(file))
}

/// `None` when the passphrase does not open it.
pub(crate) async fn decrypt(file: &KeyFile, passphrase: &SecretString) -> Option<Arc<PrivateKey>> {
    let text = file.encrypted.clone()?;
    let passphrase = passphrase.clone();
    // @NOTE: the passphrase's derivation is slow on purpose.
    let decrypted = tokio::task::spawn_blocking(move || {
        decode_secret_key(&text, Some(passphrase.expose_secret())).ok()
    });
    decrypted.await.ok().flatten().map(Arc::new)
}

fn read_public(path: &Path) -> Option<PublicKey> {
    let text = fs::read_to_string(path).ok()?;
    PublicKey::from_openssh(text.trim()).ok()
}
