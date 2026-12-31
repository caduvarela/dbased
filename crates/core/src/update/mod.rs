//! Updating from the app (docs/PROJECT.md 33.5): ask, download, verify, install. Nothing here
//! starts by itself, and nothing is installed that a key of ours did not sign. Every function
//! blocks, so the dispatcher runs it on a blocking thread.

mod check;
mod download;
mod install;
mod outcome;
mod verify;

#[cfg(test)]
pub(crate) mod test_server;
#[cfg(test)]
mod tests;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock, PoisonError, TryLockError};
use std::time::{Duration, Instant, SystemTime};

use dbased_commands::{AvailableUpdate, DownloadedUpdate, InstallKind, UpdateProblem};
use etcetera::BaseStrategy as _;
use semver::Version;
use tokio_util::sync::CancellationToken;
use ureq::http::{Response, Uri};
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use ureq::{Agent, Body};

use self::check::{Release, ReleaseList};
use self::install::Machine;
pub use self::outcome::FailedUpdate;

const RELEASES_URL: &str = "https://api.github.com/repos/caduvarela/dbased/releases?per_page=100";
const FILES_URL: &str = "https://github.com/caduvarela/dbased/releases/download";
const PAGE_URL: &str = "https://github.com/caduvarela/dbased/releases/tag";
/// Where GitHub serves the list and the files of a release from.
const GITHUB_AUTHORITIES: [&str; 4] = [
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
/// All that is said about who asks.
const USER_AGENT: &str = "dbased";
const MAX_REDIRECTS: usize = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
// @NOTE: also how long a cancel can wait for a server that stopped sending.
const SILENCE_TIMEOUT: Duration = Duration::from_secs(15);
const CHECK_TIMEOUT: Duration = Duration::from_secs(60);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// The only places an answer may send us on to.
#[derive(Debug, Clone)]
struct Origins {
    scheme: &'static str,
    authorities: Vec<String>,
}

impl Origins {
    fn github() -> Self {
        Self {
            scheme: "https",
            authorities: GITHUB_AUTHORITIES.map(str::to_owned).to_vec(),
        }
    }

    // @NOTE: the whole authority is compared, so a port or a user name before the host is
    // refused too. A relative address has no scheme and is refused.
    fn allows(&self, url: &str) -> bool {
        let Ok(uri) = url.parse::<Uri>() else {
            return false;
        };
        let scheme_matches = uri.scheme_str() == Some(self.scheme);
        let authority_matches = uri.authority().is_some_and(|authority| {
            self.authorities
                .iter()
                .any(|allowed| authority.as_str().eq_ignore_ascii_case(allowed))
        });
        scheme_matches && authority_matches
    }
}

/// Where the releases are. Only tests make one that is not GitHub.
#[derive(Debug, Clone)]
struct Source {
    releases: String,
    files: String,
    redirects: Origins,
    https_only: bool,
    system_proxy: bool,
}

impl Source {
    fn github() -> Self {
        Self {
            releases: RELEASES_URL.to_owned(),
            files: FILES_URL.to_owned(),
            redirects: Origins::github(),
            https_only: true,
            system_proxy: true,
        }
    }

    /// The system's certificates and, on the real source, its proxy.
    fn agent(&self, time_limit: Duration) -> Agent {
        let certificates: Vec<Certificate<'static>> = rustls_native_certs::load_native_certs()
            .certs
            .iter()
            .map(|certificate| Certificate::from_der(certificate).to_owned())
            .collect();
        // @NOTE: deprecated for lacking post-quantum key exchange, but `ring` is what the rest
        // of the app is built with; the signature does not rest on TLS.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::from(certificates))
            .unversioned_rustls_crypto_provider(provider)
            .build();
        let mut config = Agent::config_builder()
            .tls_config(tls)
            .https_only(self.https_only)
            .http_status_as_error(false)
            // @NOTE: redirects are followed by `get`, which checks each address.
            .max_redirects(0)
            .user_agent(USER_AGENT)
            .timeout_resolve(Some(CONNECT_TIMEOUT))
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(ANSWER_TIMEOUT))
            .timeout_per_read(Some(SILENCE_TIMEOUT))
            .timeout_global(Some(time_limit));
        if !self.system_proxy {
            config = config.proxy(None);
        }
        config.build().new_agent()
    }

    /// The answer of `url`, or of where it leads among the allowed places.
    fn get(
        &self,
        agent: &Agent,
        url: &str,
        entity_tag: Option<&str>,
    ) -> Result<Response<Body>, UpdateProblem> {
        let mut url = url.to_owned();
        for _ in 0..=MAX_REDIRECTS {
            let mut request = agent.get(&url);
            if let Some(entity_tag) = entity_tag {
                request = request.header("if-none-match", entity_tag);
            }
            let response = request.call().map_err(|_| UpdateProblem::Unreachable)?;
            let status = response.status().as_u16();
            if !matches!(status, 301 | 302 | 303 | 307 | 308) {
                return Ok(response);
            }
            let location = header(&response, "location").ok_or(UpdateProblem::BadAnswer)?;
            if !self.redirects.allows(location) {
                return Err(UpdateProblem::BadAnswer);
            }
            url = location.to_owned();
        }
        Err(UpdateProblem::BadAnswer)
    }
}

fn header<'a>(response: &'a Response<Body>, name: &str) -> Option<&'a str> {
    response.headers().get(name)?.to_str().ok()
}

/// Starts a program that goes on after DBased has quit.
type Launch = Box<dyn Fn(&Path, &[&str]) -> io::Result<()> + Send + Sync>;

/// A file that passed every check, and what it must still be when it is used.
#[derive(Debug, Clone)]
struct Ready {
    version: Version,
    kind: InstallKind,
    directory: PathBuf,
    file: PathBuf,
    size: u64,
    sha256: [u8; 32],
}

#[derive(Default)]
struct State {
    list: Option<ReleaseList>,
    /// Until when the server asked not to be asked again.
    wait_until: Option<Instant>,
    found: Option<Release>,
    ready: Option<Ready>,
}

fn downloads_directory() -> Option<PathBuf> {
    let strategy = etcetera::choose_base_strategy().ok()?;
    Some(strategy.cache_dir().join("dbased").join("updates"))
}

// @NOTE: a version that cannot be read is taken as newer than any, so nothing is offered.
fn running_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or_else(|_| Version::new(u64::MAX, 0, 0))
}

/// The installer of the last run that did not install its version, told once. For the start
/// of the app.
pub fn take_failed_update() -> Option<FailedUpdate> {
    outcome::take(&downloads_directory()?, &running_version())
}

pub(crate) struct Updater {
    source: Source,
    keys: Vec<String>,
    running: Version,
    machine: Machine,
    kind: OnceLock<InstallKind>,
    downloads: Option<PathBuf>,
    launch: Launch,
    state: Mutex<State>,
    /// Held while a download runs: one at a time.
    downloading: Mutex<()>,
    leftovers: Once,
}

impl Updater {
    /// The one the app uses; it reads and writes nothing until it is asked to.
    pub(crate) fn official() -> Self {
        let downloads = downloads_directory();
        let running = running_version();
        let keys = verify::PUBLIC_KEYS.iter().map(|&key| key.to_owned());
        Self {
            source: Source::github(),
            keys: keys.collect(),
            running,
            machine: Machine::current(),
            kind: OnceLock::new(),
            downloads,
            launch: Box::new(install::start_process),
            state: Mutex::default(),
            downloading: Mutex::default(),
            leftovers: Once::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn install_kind(&self) -> InstallKind {
        *self.kind.get_or_init(|| self.machine.install_kind())
    }

    // @NOTE: what an earlier start downloaded has been used or given up by now.
    fn remove_leftovers(&self) {
        self.leftovers.call_once(|| {
            if let Some(downloads) = &self.downloads {
                download::remove_leftovers(downloads, SystemTime::now(), DOWNLOAD_TIMEOUT);
            }
        });
    }

    /// The newest version above the running one; `None` when there is none.
    pub(crate) fn check(&self) -> Result<Option<AvailableUpdate>, UpdateProblem> {
        self.remove_leftovers();
        let releases = self.releases()?;
        let found = check::newest(&releases, &self.running).cloned();
        let kind = self.install_kind();
        let available = found.as_ref().map(|release| AvailableUpdate {
            version: release.version.to_string(),
            notes: release.notes.clone(),
            page: format!("{PAGE_URL}/{}", release.tag),
            // @NOTE: without a key nothing could be verified, so nothing is offered.
            bytes: release.file_size(kind).filter(|_| !self.keys.is_empty()),
            install: kind,
        });
        self.state().found = found;
        Ok(available)
    }

    fn releases(&self) -> Result<Vec<Release>, UpdateProblem> {
        let (known, wait_until) = {
            let state = self.state();
            (state.list.clone(), state.wait_until)
        };
        if let Some(seconds) = wait_until.and_then(check::seconds_left) {
            return Err(UpdateProblem::RateLimited { seconds });
        }
        let agent = self.source.agent(CHECK_TIMEOUT);
        match check::fetch(&self.source, &agent, known.as_ref()) {
            Ok(list) => {
                let releases = list.releases.clone();
                self.state().list = Some(list);
                Ok(releases)
            }
            Err(problem) => {
                if let UpdateProblem::RateLimited { seconds } = problem {
                    let wait = Instant::now() + Duration::from_secs(seconds);
                    self.state().wait_until = Some(wait);
                }
                Err(problem)
            }
        }
    }

    /// Downloads and verifies what the last check found. On any failure nothing stays.
    pub(crate) fn download(
        &self,
        limit: u64,
        token: &CancellationToken,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<DownloadedUpdate, UpdateProblem> {
        let _one_at_a_time = self
            .downloading
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if token.is_cancelled() {
            return Err(UpdateProblem::Cancelled);
        }
        if self.keys.is_empty() {
            return Err(UpdateProblem::NoKey);
        }
        self.remove_leftovers();
        let release = self.state().found.clone().ok_or(UpdateProblem::NoFile)?;
        self.forget_ready();
        let fetched = self.fetch_verified(&release, limit, token, progress);
        let ready = match fetched {
            Ok(ready) => ready,
            // @NOTE: a connection given up on purpose fails like a broken one.
            Err(_) if token.is_cancelled() => return Err(UpdateProblem::Cancelled),
            Err(problem) => return Err(problem),
        };
        let downloaded = DownloadedUpdate {
            version: ready.version.to_string(),
            next: install::next_step(ready.kind, &ready.file),
            file: ready.file.clone(),
        };
        self.state().ready = Some(ready);
        Ok(downloaded)
    }

    /// The checks of 33.5, in order: signature, version, name, size, checksum.
    fn fetch_verified(
        &self,
        release: &Release,
        limit: u64,
        token: &CancellationToken,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Ready, UpdateProblem> {
        let kind = self.install_kind();
        let name = install::file_name(kind, &release.version).ok_or(UpdateProblem::NoFile)?;
        let size = release.file_size(kind).ok_or(UpdateProblem::NoFile)?;
        if size > limit {
            return Err(UpdateProblem::TooLarge);
        }
        let downloads = self.downloads.as_deref().ok_or(UpdateProblem::Storage)?;
        let directory = download::NewDirectory::create(downloads)?;
        let agent = self.source.agent(DOWNLOAD_TIMEOUT);
        let base = format!("{}/{}", self.source.files, release.tag);
        let sums_url = format!("{base}/{}", check::SUMS_NAME);
        let sums = download::small_file(&self.source, &agent, &sums_url, verify::SUMS_LIMIT)?;
        let signature_url = format!("{base}/{}", check::SIGNATURE_NAME);
        let signature = download::small_file(
            &self.source,
            &agent,
            &signature_url,
            verify::SIGNATURE_LIMIT,
        )?;
        let signed = verify::SignedSums {
            sums: &sums,
            signature: &signature,
        };
        let sha256 = signed.hash_of(&self.keys, &release.version, &self.running, &name)?;

        let file = directory.path().join(&name);
        let url = format!("{base}/{name}");
        let request = download::FileRequest {
            url: &url,
            size,
            target: &file,
        };
        request.fetch(&self.source, &agent, token, progress)?;
        verify::check_file(&file, size, &sha256)?;
        if token.is_cancelled() {
            return Err(UpdateProblem::Cancelled);
        }
        Ok(Ready {
            version: release.version.clone(),
            kind,
            directory: directory.keep(),
            file,
            size,
            sha256,
        })
    }

    fn forget_ready(&self) {
        if let Some(ready) = self.state().ready.take() {
            download::remove(&ready.directory);
        }
    }

    /// Verifies the downloaded file again and installs it.
    pub(crate) fn install(&self) -> Result<(), UpdateProblem> {
        // @NOTE: held to the end, so that two installs or a new download cannot cross it.
        let _no_download = match self.downloading.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(UpdateProblem::NothingToInstall),
        };
        let ready = self
            .state()
            .ready
            .clone()
            .ok_or(UpdateProblem::NothingToInstall)?;
        let applied = install::apply(&ready, &self.machine, &self.launch);
        match applied {
            Ok(()) => {
                self.state().ready = None;
                // @NOTE: the installer runs from there; a later start removes it.
                if ready.kind == InstallKind::TarGz {
                    download::remove(&ready.directory);
                }
                Ok(())
            }
            // @NOTE: the file is not the verified one, so it is not kept.
            Err(problem @ (UpdateProblem::NothingToInstall | UpdateProblem::NotVerified)) => {
                if matches!(
                    ready.kind,
                    InstallKind::WindowsInstaller | InstallKind::TarGz
                ) {
                    self.forget_ready();
                }
                Err(problem)
            }
            Err(problem) => Err(problem),
        }
    }
}
