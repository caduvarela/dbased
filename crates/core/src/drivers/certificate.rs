//! The certificate side of `VerifyFull` (docs/PROJECT.md 28.1): the authority file, and what
//! was wrong with a certificate that failed the check.

use dbased_commands::CoreSentence;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dbased_commands::TlsMode;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject as _;
use rustls::{CertificateError, RootCertStore};

use crate::CoreError;
use crate::error::{CertificateFailure, CertificateProblem};

/// The bytes of the authority file, checked, or `None` when none applies. Read at each
/// connect, so a renewed file is picked up.
pub(super) async fn authorities(
    tls: TlsMode,
    path: Option<&Path>,
) -> Result<Option<Vec<u8>>, CoreError> {
    let Some(path) = path.filter(|_| tls == TlsMode::VerifyFull) else {
        return Ok(None);
    };
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || read_authorities(path))
        .await
        .map_err(|error| CoreError::Internal(format!("blocking task failed: {error}")))?
        .map(Some)
}

fn read_authorities(path: PathBuf) -> Result<Vec<u8>, CoreError> {
    let refused = |reason: CoreSentence| {
        let message = format!("{}`{}`", reason.english(), path.display());
        CoreError::Configuration(message)
    };
    let metadata =
        std::fs::metadata(&path).map_err(|_| refused(CoreSentence::CertificateUnreadable))?;
    // @NOTE: a device or a pipe has no end.
    if !metadata.is_file() {
        return Err(refused(CoreSentence::CertificateNotFile));
    }
    let bytes = std::fs::read(&path).map_err(|_| refused(CoreSentence::CertificateUnreadable))?;
    let mut checked = RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(&bytes) {
        let certificate = certificate.map_err(|_| refused(CoreSentence::CertificateDamaged))?;
        checked
            .add(certificate)
            .map_err(|_| refused(CoreSentence::CertificateUnusable))?;
    }
    if checked.is_empty() {
        return Err(refused(CoreSentence::CertificateNone));
    }
    Ok(bytes)
}

/// What the TLS library found wrong, which sqlx hands over inside an I/O error.
// @NOTE: the downcast works only while `core` and sqlx build against one `rustls`; the
// impostor tests fail if they ever differ.
pub(super) fn certificate_failure(error: &std::io::Error) -> Option<CoreError> {
    let tls = error.get_ref()?.downcast_ref::<rustls::Error>()?;
    let rustls::Error::InvalidCertificate(reason) = tls else {
        return None;
    };
    problem_of(reason).map(|problem| CoreError::Certificate(Box::new(problem)))
}

fn problem_of(reason: &CertificateError) -> Option<CertificateProblem> {
    let mut problem = CertificateProblem::new(CertificateFailure::UnknownAuthority);
    match reason {
        CertificateError::UnknownIssuer => {}
        CertificateError::NotValidForName => problem.failure = CertificateFailure::WrongName,
        CertificateError::NotValidForNameContext { presented, .. } => {
            problem.failure = CertificateFailure::WrongName;
            problem.names = presented
                .iter()
                .filter_map(|name| plain_name(name))
                .collect();
        }
        CertificateError::Expired | CertificateError::NotValidYet => {
            problem.failure = CertificateFailure::OutsideDates;
        }
        CertificateError::ExpiredContext { not_after, .. } => {
            problem.failure = CertificateFailure::OutsideDates;
            problem.valid_until = Some(system_time(not_after.as_secs()));
        }
        CertificateError::NotValidYetContext { not_before, .. } => {
            problem.failure = CertificateFailure::OutsideDates;
            problem.valid_from = Some(system_time(not_before.as_secs()));
        }
        // @NOTE: `rustls` has no variant for it, and naming the one of `webpki` would take
        // another dependency; the self-signed tests fail if the name changes.
        CertificateError::Other(other) if format!("{other:?}").contains("CaUsedAsEndEntity") => {
            problem.failure = CertificateFailure::SelfSigned;
        }
        _ => return None,
    }
    Some(problem)
}

fn system_time(seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
}

/// `DnsName("db.internal")` and `IpAddress(10.0.0.1)` as the host or address alone. The other
/// kinds of name are never compared with a host.
fn plain_name(presented: &str) -> Option<String> {
    let dns = presented
        .strip_prefix("DnsName(\"")
        .and_then(|rest| rest.strip_suffix("\")"));
    let address = presented
        .strip_prefix("IpAddress(")
        .and_then(|rest| rest.strip_suffix(')'));
    dns.or(address).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    // @NOTE: made with `openssl`; a certificate is public and this one signs nothing real.
    const AUTHORITY: &str = include_str!("../../tests/fixtures/tls/authority.pem");
    const KEY: &str = include_str!("../../tests/fixtures/tls/server.key");

    fn written(content: &str) -> Result<Vec<u8>, CoreError> {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("authority.pem");
        std::fs::write(&path, content).unwrap();
        read_authorities(path)
    }

    #[test]
    fn a_file_with_a_certificate_gives_its_bytes() {
        assert_eq!(written(AUTHORITY).unwrap(), AUTHORITY.as_bytes());
    }

    #[test]
    fn a_file_without_a_usable_certificate_is_refused() {
        let damaged = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
        for content in ["", "not a certificate", KEY, damaged] {
            let outcome = written(content);

            assert!(
                matches!(outcome, Err(CoreError::Configuration(_))),
                "{content:?}: {outcome:?}"
            );
        }
    }

    #[test]
    fn a_missing_file_and_a_directory_are_refused() {
        let directory = tempfile::tempdir().unwrap();
        for path in [directory.path().join("none.pem"), directory.path().into()] {
            assert!(matches!(
                read_authorities(path),
                Err(CoreError::Configuration(_))
            ));
        }
    }

    #[test]
    fn presented_names_lose_their_wrapping() {
        assert_eq!(plain_name("DnsName(\"*.a.test\")").unwrap(), "*.a.test");
        assert_eq!(plain_name("IpAddress(10.0.0.1)").unwrap(), "10.0.0.1");
        assert_eq!(plain_name("DirectoryName"), None);
    }
}
