//! What makes a downloaded file ours: the signature of the sums, the version it names and the
//! sum of the file. There is no way around any of them.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use dbased_commands::UpdateProblem;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use sha2::{Digest as _, Sha256};

/// The keys a release may be signed with: the one in use and a spare kept offline, each as
/// the second line of its `minisign.pub`.
// @NOTE: removing a key strands every installed copy that only trusts that one.
pub(super) const PUBLIC_KEYS: &[&str] = &[
    "RWQZhIlLtqyKLj6NepHow7b5zEoxf2Cqwmwy+4KXIywSm0H5hdRlZhTf",
    "RWSKaTwbaO/x/z78HcZg/EPJ/mjZ3m8V5bNkQAq/UBZLYPm35WhdISDu",
];

pub(super) const SUMS_LIMIT: u64 = 64 * 1024;
/// An SLH-DSA signature of minisign 2 takes some 11 KB.
pub(super) const SIGNATURE_LIMIT: u64 = 32 * 1024;
/// What `scripts/release/sign.sh` writes before the version in the trusted comment.
const COMMENT_PREFIX: &str = "dbased ";
const HASH_DIGITS: usize = 64;

/// `SHA256SUMS` and its signature, as they were downloaded.
pub(super) struct SignedSums<'a> {
    pub(super) sums: &'a [u8],
    pub(super) signature: &'a [u8],
}

impl SignedSums<'_> {
    /// The sum of `name`, when the sums are signed by one of `keys`, for exactly `version`,
    /// which is above `running`.
    pub(super) fn hash_of(
        &self,
        keys: &[String],
        version: &Version,
        running: &Version,
        name: &str,
    ) -> Result<[u8; 32], UpdateProblem> {
        let signature = self.signature_by(keys)?;
        // @NOTE: an old release signed by us cannot pass as a new one: the signature covers
        // the comment, and the comment names the version.
        let expected = format!("{COMMENT_PREFIX}{version}");
        if signature.trusted_comment() != expected {
            return Err(UpdateProblem::NotVerified);
        }
        if !version.cmp_precedence(running).is_gt() {
            return Err(UpdateProblem::NotVerified);
        }
        only_line(self.sums, name).ok_or(UpdateProblem::NotVerified)
    }

    fn signature_by(&self, keys: &[String]) -> Result<Signature, UpdateProblem> {
        let text = std::str::from_utf8(self.signature).map_err(|_| UpdateProblem::NotVerified)?;
        let signature = Signature::decode(text).map_err(|_| UpdateProblem::NotVerified)?;
        let signed = keys
            .iter()
            .filter_map(|key| PublicKey::from_base64(key).ok())
            // @NOTE: `false` refuses the legacy format, which minisign stopped writing.
            .any(|key| key.verify(self.sums, &signature, false).is_ok());
        if !signed {
            return Err(UpdateProblem::NotVerified);
        }
        Ok(signature)
    }
}

/// The sum on the one line of `name`, as `sha256sum` writes it; `None` when there is no such
/// line or more than one.
fn only_line(sums: &[u8], name: &str) -> Option<[u8; 32]> {
    let text = std::str::from_utf8(sums).ok()?;
    let mut found = text.lines().filter_map(|line| {
        let digits = line.get(..HASH_DIGITS)?;
        let rest = line.get(HASH_DIGITS..)?;
        let listed = rest
            .strip_prefix("  ")
            .or_else(|| rest.strip_prefix(" *"))?;
        (listed == name).then_some(digits)
    });
    let digits = found.next()?;
    if found.next().is_some() {
        return None;
    }
    from_hex(digits)
}

fn from_hex(digits: &str) -> Option<[u8; 32]> {
    if digits.len() != HASH_DIGITS || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut hash = [0; 32];
    for (index, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(digits.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(hash)
}

/// Whether what `reader` gives has this size and sum.
pub(super) fn matches(reader: impl Read, size: u64, sha256: &[u8; 32]) -> io::Result<bool> {
    let mut hasher = Sha256::new();
    // @NOTE: one byte more than expected is enough to know that it is too long.
    let mut reader = reader.take(size.saturating_add(1));
    let mut chunk = vec![0; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = reader.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        total += read as u64;
        hasher.update(&chunk[..read]);
    }
    let hash: [u8; 32] = hasher.finalize().into();
    Ok(total == size && hash == *sha256)
}

pub(super) fn check_file(file: &Path, size: u64, sha256: &[u8; 32]) -> Result<(), UpdateProblem> {
    let matching = File::open(file)
        .and_then(|file| matches(file, size, sha256))
        .map_err(|_| UpdateProblem::Storage)?;
    if !matching {
        return Err(UpdateProblem::NotVerified);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // @NOTE: a key that does not parse is skipped when checking, so nothing else would show it.
    #[test]
    fn the_app_holds_two_different_keys_that_can_be_read() {
        assert_eq!(PUBLIC_KEYS.len(), 2);
        assert_ne!(PUBLIC_KEYS[0], PUBLIC_KEYS[1]);
        for key in PUBLIC_KEYS {
            assert!(PublicKey::from_base64(key).is_ok(), "{key}");
        }
    }
}
