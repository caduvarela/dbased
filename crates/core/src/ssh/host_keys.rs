//! The server's key (docs/PROJECT.md 28.4). The user's `known_hosts` files and the system's are
//! only read. Ours, in the same format, is the only one written.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ring::hmac;
use russh::keys::ssh_key::known_hosts::{Entry, HostPatterns, Marker};
use russh::keys::{Algorithm, HashAlg, PublicKey};

use super::error::SshError;
use crate::files::{Access, create_private_directory, replace_atomically};

const DEFAULT_PORT: u16 = 22;

/// A server's key as it is shown to the user and, once trusted, saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKey {
    /// The name the key is saved under: the host, or `HostKeyAlias` with port 22.
    pub host: String,
    pub port: u16,
    /// `ssh-ed25519 AAAA...`
    pub openssh: String,
    /// `SHA256:...`
    pub fingerprint: String,
}

/// The saved key that does not agree with the presented one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownKey {
    pub fingerprint: String,
    pub file: PathBuf,
    /// Counted from 1.
    pub line: usize,
    /// Only a key of ours can be forgotten.
    pub in_own_file: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict {
    Known,
    Unknown,
    Changed(KnownKey),
    Revoked(KnownKey),
}

/// The lines of every file that speak about one server.
#[derive(Debug)]
pub(crate) struct KnownHosts {
    host: String,
    port: u16,
    entries: Vec<Saved>,
}

#[derive(Debug)]
struct Saved {
    revoked: bool,
    key: PublicKey,
    file: PathBuf,
    line: usize,
    in_own_file: bool,
}

impl KnownHosts {
    /// Reads `theirs` (the user's and the system's) and `own`. A missing file is empty; one that
    /// exists and cannot be read is an error, since it may hold a revocation.
    pub(crate) fn read(
        host: &str,
        port: u16,
        theirs: &[PathBuf],
        own: &Path,
    ) -> Result<Self, SshError> {
        let name = saved_name(host, port);
        let mut entries = Vec::new();
        let files = theirs
            .iter()
            .map(|file| (file.as_path(), false))
            .chain([(own, true)]);
        for (file, in_own_file) in files {
            let text = read_lossy(file)?;
            for (index, line) in text.lines().enumerate() {
                let Some(entry) = parse_line(line) else {
                    continue;
                };
                // @NOTE: a certificate authority is not a key of the server.
                let is_authority = entry.marker() == Some(&Marker::CertAuthority);
                if is_authority || !names_match(entry.host_patterns(), &name) {
                    continue;
                }
                entries.push(Saved {
                    revoked: entry.marker() == Some(&Marker::Revoked),
                    key: entry.public_key().clone(),
                    file: file.to_path_buf(),
                    line: index + 1,
                    in_own_file,
                });
            }
        }
        Ok(Self {
            host: host.to_string(),
            port,
            entries,
        })
    }

    pub(crate) fn verdict(&self, presented: &PublicKey) -> Verdict {
        let same = |saved: &&Saved| saved.key.key_data() == presented.key_data();
        if let Some(revoked) = self.entries.iter().filter(|saved| saved.revoked).find(same) {
            return Verdict::Revoked(known_key(revoked));
        }
        let trusted = || self.entries.iter().filter(|saved| !saved.revoked);
        if trusted().any(|saved| same(&saved)) {
            return Verdict::Known;
        }
        // @NOTE: a line of theirs comes first, since forgetting ours would not get past it; then
        // one of the same kind, which is what the user would compare.
        let conflicting = trusted().min_by_key(|saved| {
            let other_kind = saved.key.algorithm() != presented.algorithm();
            (saved.in_own_file, other_kind)
        });
        match conflicting {
            Some(saved) => Verdict::Changed(known_key(saved)),
            None => Verdict::Unknown,
        }
    }

    /// The presented key in the form the user is shown.
    pub(crate) fn host_key(&self, presented: &PublicKey) -> Result<HostKey, SshError> {
        let mut bare = presented.clone();
        bare.set_comment("");
        let openssh = bare
            .to_openssh()
            .map_err(|error| SshError::Protocol(error.to_string()))?;
        Ok(HostKey {
            host: self.host.clone(),
            port: self.port,
            openssh,
            fingerprint: fingerprint(presented),
        })
    }

    /// `preferred` with the kinds already known for this server first. Without this a server with
    /// two kinds of key would look unknown.
    pub(crate) fn known_kinds_first(&self, preferred: &[Algorithm]) -> Vec<Algorithm> {
        let is_known = |algorithm: &Algorithm| {
            self.entries
                .iter()
                .filter(|saved| !saved.revoked)
                .any(|saved| same_kind(&saved.key.algorithm(), algorithm))
        };
        let (mut known, others): (Vec<_>, Vec<_>) = preferred.iter().cloned().partition(is_known);
        known.extend(others);
        known
    }
}

/// Saves `key` in our file. The user's answer carries the key that was shown, so only that key
/// is accepted afterwards.
pub fn trust_host_key(own: &Path, key: &HostKey) -> Result<(), SshError> {
    let name = checked_name(&key.host, key.port)?;
    let public = PublicKey::from_openssh(&key.openssh)
        .map_err(|error| known_hosts_error(own, error.to_string()))?;
    let mut bare = public;
    bare.set_comment("");
    let openssh = bare
        .to_openssh()
        .map_err(|error| known_hosts_error(own, error.to_string()))?;
    let mut text = read_lossy(own)?;
    let line = format!("{name} {openssh}");
    if text.lines().any(|saved| saved == line) {
        return Ok(());
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&line);
    text.push('\n');
    write_own(own, &text)
}

/// Removes from our file what is saved for this server. Revocations stay.
pub fn forget_host_key(own: &Path, key: &HostKey) -> Result<(), SshError> {
    let name = saved_name(&key.host, key.port);
    let text = read_lossy(own)?;
    let kept: String = text
        .lines()
        .filter(|line| {
            let forget = parse_line(line).is_some_and(|entry| {
                entry.marker().is_none() && names_match(entry.host_patterns(), &name)
            });
            !forget
        })
        .map(|line| format!("{line}\n"))
        .collect();
    write_own(own, &kept)
}

pub(crate) fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

/// How OpenSSH writes a server: the name alone on port 22, `[name]:port` elsewhere.
fn saved_name(host: &str, port: u16) -> String {
    let host = host.to_lowercase();
    if port == DEFAULT_PORT {
        host
    } else {
        format!("[{host}]:{port}")
    }
}

/// A name that could add lines or patterns of its own is never written.
fn checked_name(host: &str, port: u16) -> Result<String, SshError> {
    let forbidden = |character: char| {
        character.is_whitespace() || character.is_control() || ",*?!#|@".contains(character)
    };
    if host.is_empty() || host.chars().any(forbidden) {
        return Err(SshError::Unsupported(
            super::error::Unsupported::ServerName(host.to_string()),
        ));
    }
    Ok(saved_name(host, port))
}

fn parse_line(line: &str) -> Option<Entry> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    line.parse().ok()
}

fn names_match(patterns: &HostPatterns, name: &str) -> bool {
    match patterns {
        HostPatterns::Patterns(patterns) => {
            let mut matched = false;
            for pattern in patterns {
                if let Some(negated) = pattern.strip_prefix('!') {
                    if wildcard_match(&negated.to_lowercase(), name) {
                        return false;
                    }
                } else if wildcard_match(&pattern.to_lowercase(), name) {
                    matched = true;
                }
            }
            matched
        }
        HostPatterns::HashedName { salt, hash } => {
            let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, salt);
            hmac::verify(&key, name.as_bytes(), hash).is_ok()
        }
    }
}

/// `*` stands for any text and `?` for one character, as in OpenSSH.
fn wildcard_match(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut at_pattern, mut at_name) = (0, 0);
    let mut last_star: Option<(usize, usize)> = None;
    while at_name < name.len() {
        match pattern.get(at_pattern) {
            Some('*') => {
                last_star = Some((at_pattern, at_name));
                at_pattern += 1;
            }
            Some(&expected) if expected == '?' || expected == name[at_name] => {
                at_pattern += 1;
                at_name += 1;
            }
            _ => {
                let Some((star, taken)) = last_star else {
                    return false;
                };
                at_pattern = star + 1;
                at_name = taken + 1;
                last_star = Some((star, at_name));
            }
        }
    }
    pattern.iter().skip(at_pattern).all(|&rest| rest == '*')
}

fn same_kind(saved: &Algorithm, offered: &Algorithm) -> bool {
    match (saved, offered) {
        // @NOTE: one RSA key signs under several names.
        (Algorithm::Rsa { .. }, Algorithm::Rsa { .. }) => true,
        _ => saved == offered,
    }
}

fn known_key(saved: &Saved) -> KnownKey {
    KnownKey {
        fingerprint: fingerprint(&saved.key),
        file: saved.file.clone(),
        line: saved.line,
        in_own_file: saved.in_own_file,
    }
}

// @NOTE: lossy so that one bad byte in a comment does not hide the rest of the file.
fn read_lossy(path: &Path) -> Result<String, SshError> {
    match fs::read(path) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(error) if is_absent(&error) => Ok(String::new()),
        Err(error) => Err(known_hosts_error(path, error.to_string())),
    }
}

// @NOTE: `/dev/null/x` is how some configs say "no file".
fn is_absent(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

fn write_own(path: &Path, text: &str) -> Result<(), SshError> {
    let written = match path.parent() {
        Some(parent) => create_private_directory(parent),
        None => Ok(()),
    }
    .and_then(|()| replace_atomically(path, text.as_bytes(), Access::OwnerOnly));
    written.map_err(|error| known_hosts_error(path, error.to_string()))
}

fn known_hosts_error(path: &Path, detail: String) -> SshError {
    SshError::KnownHostsFile {
        path: path.to_path_buf(),
        detail,
    }
}

#[cfg(test)]
mod tests;
