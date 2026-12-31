//! The password never reaches a server that failed the certificate check. An impostor in this
//! process speaks enough of each protocol to be given the password, and keeps every byte it
//! was sent. No container, so it runs on Windows too.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/impostor.rs"]
mod impostor;

use std::time::{Duration, SystemTime};

use dbased_commands::{ErrorKind, IdentityProblem, TlsMode};
use impostor::{
    EXPIRED, Impostor, NOT_YET_VALID, PASSWORD, Protocol, Tls, attempt, authority_file,
};

const NO_FILE: Option<&std::path::Path> = None;
const PROTOCOLS: [Protocol; 2] = [Protocol::Postgres, Protocol::MySql];

// @NOTE: the control: without it, "nothing arrived" could mean the impostor hears nothing.
#[tokio::test(flavor = "multi_thread")]
async fn an_unchecked_impostor_is_given_the_password() {
    for protocol in PROTOCOLS {
        let impostor = Impostor::start(protocol, Tls::Offered);

        attempt(
            protocol,
            impostor.port,
            "127.0.0.1",
            TlsMode::Require,
            NO_FILE,
        )
        .await;

        let heard = impostor.heard();
        assert!(heard.holds(PASSWORD), "{protocol:?}: {heard:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_verified_server_with_the_right_name_is_given_it() {
    let file = authority_file();
    for protocol in PROTOCOLS {
        let impostor = Impostor::start(protocol, Tls::Offered);

        let path = Some(file.path());
        attempt(
            protocol,
            impostor.port,
            "localhost",
            TlsMode::VerifyFull,
            path,
        )
        .await;

        assert!(impostor.heard().holds(PASSWORD), "{protocol:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_authority_is_told_and_given_nothing() {
    for protocol in PROTOCOLS {
        let impostor = Impostor::start(protocol, Tls::Offered);

        let error = attempt(
            protocol,
            impostor.port,
            "localhost",
            TlsMode::VerifyFull,
            NO_FILE,
        )
        .await
        .expect("the check fails");

        assert_eq!(error.kind, ErrorKind::TlsUnknownAuthority, "{protocol:?}");
        assert!(impostor.heard().is_nothing(), "{protocol:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_name_is_told_with_the_names_and_given_nothing() {
    let file = authority_file();
    for protocol in PROTOCOLS {
        let impostor = Impostor::start(protocol, Tls::Offered);

        let path = Some(file.path());
        let error = attempt(
            protocol,
            impostor.port,
            "127.0.0.1",
            TlsMode::VerifyFull,
            path,
        )
        .await
        .expect("the check fails");

        assert_eq!(error.kind, ErrorKind::TlsWrongName, "{protocol:?}");
        let Some(IdentityProblem::Certificate { names, .. }) = error.identity.as_deref() else {
            panic!("{protocol:?}: no certificate problem: {error:?}");
        };
        assert_eq!(names, &["localhost".to_owned()], "{protocol:?}");
        assert!(impostor.heard().is_nothing(), "{protocol:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_tls_is_given_nothing_by_a_verified_connection() {
    for protocol in PROTOCOLS {
        let impostor = Impostor::start(protocol, Tls::Refused);

        let error = attempt(
            protocol,
            impostor.port,
            "localhost",
            TlsMode::VerifyFull,
            NO_FILE,
        )
        .await
        .expect("the connect fails");

        assert_eq!(error.kind, ErrorKind::TlsUnsupported, "{protocol:?}");
        assert!(impostor.heard().is_nothing(), "{protocol:?}");
    }
}

// @NOTE: what "Connect without encryption" saves is `Prefer` (docs/PROJECT.md 5.3). These two
// are why: it never sends the password in clear to a server that offers TLS.
#[tokio::test(flavor = "multi_thread")]
async fn if_possible_encrypts_the_password_when_the_server_offers_it() {
    for protocol in PROTOCOLS {
        let impostor = Impostor::start(protocol, Tls::Offered);

        attempt(
            protocol,
            impostor.port,
            "127.0.0.1",
            TlsMode::Prefer,
            NO_FILE,
        )
        .await;

        let heard = impostor.heard();
        assert!(heard.holds(PASSWORD), "{protocol:?}: {heard:?}");
        assert!(!heard.holds_in_clear(PASSWORD), "{protocol:?}: {heard:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn if_possible_does_not_go_on_in_clear_when_the_handshake_fails() {
    for protocol in PROTOCOLS {
        let impostor = Impostor::start(protocol, Tls::Broken);

        let error = attempt(
            protocol,
            impostor.port,
            "127.0.0.1",
            TlsMode::Prefer,
            NO_FILE,
        )
        .await;

        assert!(error.is_some(), "{protocol:?}");
        assert!(!impostor.was_approached_again(), "{protocol:?}");
        assert!(impostor.heard().is_nothing(), "{protocol:?}");
    }
}

// @NOTE: here for both databases: MySQL refuses to load a certificate outside its dates, though
// one that expires while the server runs is still shown.
#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_outside_its_dates_is_told_with_the_date_and_given_nothing() {
    let file = authority_file();
    let at = |seconds| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds));
    let cases = [
        (EXPIRED, None, at(1_609_459_200)),
        (NOT_YET_VALID, at(4_102_444_800), None),
    ];
    for protocol in PROTOCOLS {
        for (certificate, from, until) in cases {
            let impostor = Impostor::showing(protocol, certificate);

            let path = Some(file.path());
            let error = attempt(
                protocol,
                impostor.port,
                "localhost",
                TlsMode::VerifyFull,
                path,
            )
            .await
            .expect("the check fails");

            assert_eq!(error.kind, ErrorKind::TlsExpired, "{protocol:?}");
            let Some(IdentityProblem::Certificate {
                valid_from,
                valid_until,
                ..
            }) = error.identity.as_deref()
            else {
                panic!("{protocol:?}: no certificate problem: {error:?}");
            };
            assert_eq!((*valid_from, *valid_until), (from, until), "{protocol:?}");
            assert!(impostor.heard().is_nothing(), "{protocol:?}");
        }
    }
}
