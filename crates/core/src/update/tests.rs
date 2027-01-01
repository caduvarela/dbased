#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::time::{Duration, SystemTime};

use dbased_commands::{DownloadedUpdate, InstallKind, UpdateProblem, UpdateStep};
use flate2::Compression;
use flate2::write::GzEncoder;
use semver::Version;
use tar::{Builder, EntryType, Header};
use tokio_util::sync::CancellationToken;

use super::install::{Machine, System};
use super::test_server::{Answer, Publication, TestInstall, TestKey, TestServer, sha256_hex};
use super::{Origins, Source, Updater, check, download, verify};

const LIMIT: u64 = 10 * 1024 * 1024;
const NAME: &str = "dbased-0.5.0-linux-x64.tar.gz";

fn fetch(updater: &Updater) -> Result<DownloadedUpdate, UpdateProblem> {
    updater.download(LIMIT, &CancellationToken::new(), &mut |_, _| {})
}

/// A server with one honest release, and an installation that checked it.
struct Scene {
    server: TestServer,
    install: TestInstall,
    key: TestKey,
    release: Publication,
}

impl Scene {
    fn new(kind: InstallKind, name: &str, file: &[u8]) -> Self {
        let key = TestKey::new();
        let release = Publication::new(&key, "0.5.0", name, file);
        Self {
            server: TestServer::start(),
            install: TestInstall::new(kind),
            key,
            release,
        }
    }

    fn tarball() -> Self {
        Self::new(InstallKind::TarGz, NAME, &[7; 300_000])
    }

    fn checked(&self) -> Updater {
        self.release.publish(&self.server);
        let updater = self.install.updater(&self.server, &[&self.key]);
        assert!(updater.check().unwrap().is_some());
        updater
    }

    /// Publishes what the scene holds, then changes the server before downloading.
    fn download_after(&self, change: impl FnOnce(&TestServer)) -> UpdateProblem {
        let updater = self.checked();
        change(&self.server);
        let problem = fetch(&updater).unwrap_err();
        assert!(self.install.downloaded().is_empty(), "files stayed");
        assert_eq!(updater.install(), Err(UpdateProblem::NothingToInstall));
        problem
    }

    fn download(&self) -> UpdateProblem {
        self.download_after(|_| {})
    }
}

#[test]
fn an_honest_release_is_downloaded_with_its_progress() {
    let scene = Scene::tarball();
    let updater = scene.checked();
    let mut reports = Vec::new();

    let downloaded = updater
        .download(LIMIT, &CancellationToken::new(), &mut |bytes, total| {
            reports.push((bytes, total));
        })
        .unwrap();

    assert_eq!(downloaded.version, "0.5.0");
    assert_eq!(downloaded.next, UpdateStep::Restart);
    assert_eq!(downloaded.file.file_name().unwrap(), NAME);
    assert_eq!(fs::read(&downloaded.file).unwrap(), scene.release.file);
    assert_eq!(reports.last(), Some(&(300_000, 300_000)));
    assert!(reports.len() <= 101);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&downloaded.file), 0o600);
        assert_eq!(mode(downloaded.file.parent().unwrap()), 0o700);
        assert_eq!(mode(&scene.install.downloads()), 0o700);
    }
}

#[test]
fn a_changed_byte_is_refused() {
    let mut scene = Scene::tarball();
    scene.release.file[100] ^= 1;

    assert_eq!(scene.download(), UpdateProblem::NotVerified);
}

#[test]
fn a_changed_sums_file_is_refused() {
    let mut scene = Scene::tarball();
    scene.release.file[100] ^= 1;
    scene.release.sums = format!("{}  {NAME}\n", sha256_hex(&scene.release.file)).into_bytes();

    assert_eq!(scene.download(), UpdateProblem::NotVerified);
}

#[test]
fn a_signature_by_another_key_is_refused() {
    let mut scene = Scene::tarball();
    scene.release.signature = TestKey::new().sign(&scene.release.sums, "dbased 0.5.0");

    assert_eq!(scene.download(), UpdateProblem::NotVerified);
}

#[test]
fn a_changed_or_other_trusted_comment_is_refused() {
    for comment in ["dbased 0.2.0", "dbased 0.5.01", "0.5.0", "dbased 0.5.0 "] {
        let mut scene = Scene::tarball();
        scene.release.signature = scene.key.sign(&scene.release.sums, comment);

        assert_eq!(scene.download(), UpdateProblem::NotVerified, "{comment}");
    }
    let mut scene = Scene::tarball();
    let signed = scene.key.sign(&scene.release.sums, "dbased 0.2.0");
    let edited = String::from_utf8(signed).unwrap().replace("0.2.0", "0.5.0");
    scene.release.signature = edited.into_bytes();

    assert_eq!(scene.download(), UpdateProblem::NotVerified);
}

#[test]
fn a_signed_version_that_is_not_newer_is_refused() {
    let key = TestKey::new();
    let sums = format!("{}  {NAME}\n", sha256_hex(b"x")).into_bytes();
    for (version, running) in [("0.2.0", "0.3.0"), ("0.3.0", "0.3.0"), ("0.3.0+1", "0.3.0")] {
        let signature = key.sign(&sums, &format!("dbased {version}"));
        let signed = verify::SignedSums {
            sums: &sums,
            signature: &signature,
        };

        let outcome = signed.hash_of(
            &[key.public()],
            &Version::parse(version).unwrap(),
            &Version::parse(running).unwrap(),
            NAME,
        );

        assert_eq!(outcome, Err(UpdateProblem::NotVerified), "{version}");
    }
}

#[test]
fn either_of_the_two_keys_may_sign() {
    let scene = Scene::tarball();
    scene.release.publish(&scene.server);
    let in_use = TestKey::new();
    let updater = scene.install.updater(&scene.server, &[&in_use, &scene.key]);
    updater.check().unwrap();

    assert!(fetch(&updater).is_ok());
}

#[test]
fn a_renamed_a_missing_or_a_repeated_line_is_refused() {
    let hash = sha256_hex(&[7; 300_000]);
    let repeated = format!("{hash}  {NAME}\n{hash}  {NAME}\n");
    let renamed = format!("{hash}  dbased-0.4.0-linux-x64.tar.gz\n");
    for sums in [repeated, renamed, String::new()] {
        let mut scene = Scene::tarball();
        scene.release.signature = scene.key.sign(sums.as_bytes(), "dbased 0.5.0");
        scene.release.sums = sums.clone().into_bytes();

        assert_eq!(scene.download(), UpdateProblem::NotVerified, "{sums}");
    }
}

#[test]
fn a_file_longer_or_shorter_than_announced_is_refused() {
    for announced in [299_999, 300_001] {
        let mut scene = Scene::tarball();
        scene.release.announced = announced;

        assert_eq!(scene.download(), UpdateProblem::NotVerified, "{announced}");
    }
}

#[test]
fn a_file_above_the_limit_is_not_asked_for() {
    let mut scene = Scene::tarball();
    scene.release.announced = LIMIT + 1;

    assert_eq!(scene.download(), UpdateProblem::TooLarge);
    assert_eq!(scene.server.asked().len(), 1);
}

#[test]
fn oversized_sums_or_signature_are_refused() {
    let mut scene = Scene::tarball();
    scene.release.sums = vec![b'a'; 70_000];
    assert_eq!(scene.download(), UpdateProblem::NotVerified);

    let mut scene = Scene::tarball();
    scene.release.signature = vec![b'a'; 40_000];
    assert_eq!(scene.download(), UpdateProblem::NotVerified);
}

#[test]
fn a_cut_transfer_leaves_nothing() {
    let scene = Scene::tarball();
    let path = scene.release.path(NAME);
    let cut = Answer::ok(scene.release.file.clone()).cut_at(1000);

    let problem = scene.download_after(|server| server.serve(&path, cut));

    assert_eq!(problem, UpdateProblem::Unreachable);
}

#[test]
fn a_cancel_leaves_nothing() {
    let scene = Scene::tarball();
    let updater = scene.checked();
    let token = CancellationToken::new();

    let outcome = updater.download(LIMIT, &token, &mut |_, _| token.cancel());

    assert_eq!(outcome, Err(UpdateProblem::Cancelled));
    assert!(scene.install.downloaded().is_empty());
}

#[test]
fn a_redirect_elsewhere_is_not_followed() {
    let scene = Scene::tarball();
    let other = TestServer::start();
    other.serve("/file", Answer::ok(scene.release.file.clone()));
    let https = format!("https://{}/file", scene.server.authority);
    let user = format!("http://user@{}/file", scene.server.authority);
    for location in [other.url("/file"), https, user, "/files/there".to_owned()] {
        let scene = Scene::tarball();
        let path = scene.release.path(NAME);

        let problem =
            scene.download_after(|server| server.serve(&path, Answer::redirect(&location)));

        assert_eq!(problem, UpdateProblem::BadAnswer, "{location}");
    }
    assert!(other.asked().is_empty());
}

#[test]
fn a_redirect_to_an_allowed_place_is_followed() {
    let scene = Scene::tarball();
    let updater = scene.checked();
    let path = scene.release.path(NAME);
    let moved = scene.server.url("/moved");
    scene.server.serve(&path, Answer::redirect(&moved));
    scene
        .server
        .serve("/moved", Answer::ok(scene.release.file.clone()));

    assert!(fetch(&updater).is_ok());
}

#[test]
fn endless_redirects_end() {
    let scene = Scene::tarball();
    let path = scene.release.path(NAME);
    let again = scene.server.url(&path);

    let problem = scene.download_after(|server| server.serve(&path, Answer::redirect(&again)));

    assert_eq!(problem, UpdateProblem::BadAnswer);
}

// @NOTE: with the rule of the real source, so a server of ours can see it hold.
#[test]
fn github_is_never_left_for_plain_http() {
    let server = TestServer::start();
    let install = TestInstall::new(InstallKind::TarGz);
    let mut updater = install.updater(&server, &[]);
    updater.source.redirects = Origins::github();
    for location in [
        "http://github.com/x".to_owned(),
        "http://release-assets.githubusercontent.com/x".to_owned(),
        server.url("/releases"),
    ] {
        server.serve("/releases", Answer::redirect(&location));

        assert_eq!(updater.check(), Err(UpdateProblem::BadAnswer), "{location}");
    }
}

#[test]
fn only_the_hosts_of_github_over_https_are_allowed() {
    let github = Origins::github();
    for allowed in [
        "https://api.github.com/repos/x",
        "https://github.com/x",
        "https://objects.githubusercontent.com/x?sig=1",
        "https://release-assets.githubusercontent.com/x?sig=1",
    ] {
        assert!(github.allows(allowed), "{allowed}");
    }
    for refused in [
        "http://github.com/x",
        "https://github.com.example.org/x",
        "https://evilgithub.com/x",
        "https://raw.githubusercontent.com/x",
        "https://github.com:444/x",
        "https://user@github.com/x",
        "https://github.com@example.org/x",
        "//github.com/x",
        "/x",
        "file:///etc/passwd",
        "",
    ] {
        assert!(!github.allows(refused), "{refused}");
    }
}

#[test]
fn the_real_source_is_github_over_https() {
    let source = Source::github();

    assert!(source.https_only);
    assert!(source.redirects.allows(&source.releases));
    assert!(source.redirects.allows(&source.files));
}

#[test]
fn without_a_key_it_checks_but_downloads_nothing() {
    let scene = Scene::tarball();
    scene.release.publish(&scene.server);
    let updater = scene.install.updater(&scene.server, &[]);
    assert!(updater.check().unwrap().is_some());

    assert_eq!(fetch(&updater), Err(UpdateProblem::NoKey));
    assert_eq!(scene.server.asked().len(), 1);
}

#[test]
fn a_download_without_a_check_asks_for_nothing() {
    let scene = Scene::tarball();
    let updater = scene.install.updater(&scene.server, &[&scene.key]);

    assert_eq!(fetch(&updater), Err(UpdateProblem::NoFile));
    assert!(scene.server.asked().is_empty());
}

#[test]
fn a_release_without_a_signature_offers_no_file() {
    let scene = Scene::tarball();
    let list = serde_json::json!([{
        "tag_name": "v0.5.0", "draft": false, "prerelease": false, "body": null,
        "assets": [
            { "name": NAME, "size": 3, "state": "uploaded" },
            { "name": "SHA256SUMS", "size": 3, "state": "uploaded" },
        ],
    }]);
    scene
        .server
        .serve("/releases", Answer::ok(list.to_string()));
    let updater = scene.install.updater(&scene.server, &[&scene.key]);

    let available = updater.check().unwrap().unwrap();

    assert_eq!(available.bytes, None);
    assert_eq!(fetch(&updater), Err(UpdateProblem::NoFile));
}

#[test]
fn the_request_says_only_who_asks_and_what_is_known() {
    let scene = Scene::tarball();
    scene.release.publish(&scene.server);
    let updater = scene.install.updater(&scene.server, &[]);

    updater.check().unwrap();

    let headers = scene.server.asked().remove(0).headers;
    let mut names: Vec<_> = headers.iter().map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["accept", "host", "user-agent"]);
    assert!(headers.contains(&("user-agent".to_owned(), "dbased".to_owned())));
    assert!(headers.contains(&("accept".to_owned(), "*/*".to_owned())));
}

#[test]
fn an_unchanged_list_is_not_sent_again() {
    let scene = Scene::tarball();
    scene.release.publish(&scene.server);
    let updater = scene.install.updater(&scene.server, &[]);
    let list = serde_json::json!([{
        "tag_name": "v0.5.0", "draft": false, "prerelease": false, "body": "Notes", "assets": [],
    }]);
    let tagged = Answer::ok(list.to_string()).header("etag", "W/\"abc\"");
    scene.server.serve("/releases", tagged);
    let first = updater.check().unwrap();
    scene.server.serve("/releases", Answer::status(304));

    let second = updater.check().unwrap();

    assert_eq!(first, second);
    let sent = scene.server.asked().remove(1).headers;
    assert!(sent.contains(&("if-none-match".to_owned(), "W/\"abc\"".to_owned())));
}

#[test]
fn a_refusal_says_how_long_to_wait_and_is_obeyed() {
    let reset = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 600;
    let retry = Answer::status(429).header("retry-after", "120");
    let used_up = Answer::status(403)
        .header("x-ratelimit-remaining", "0")
        .header("x-ratelimit-reset", &reset.to_string());
    let silent = Answer::status(403);
    for (answer, least, most) in [(retry, 120, 120), (used_up, 590, 600), (silent, 60, 60)] {
        let server = TestServer::start();
        let install = TestInstall::new(InstallKind::TarGz);
        let updater = install.updater(&server, &[]);
        server.serve("/releases", answer);

        let Err(UpdateProblem::RateLimited { seconds }) = updater.check() else {
            panic!("not rate limited");
        };
        let Err(UpdateProblem::RateLimited { seconds: again }) = updater.check() else {
            panic!("asked again");
        };

        assert!((least..=most).contains(&seconds), "{seconds}");
        assert!(again <= seconds + 1);
        assert_eq!(server.asked().len(), 1);
    }
}

#[test]
fn answers_that_cannot_be_read_say_so() {
    let huge = Answer::ok(vec![b' '; 5 * 1024 * 1024]);
    for (answer, problem) in [
        (Answer::ok("{}"), UpdateProblem::BadAnswer),
        (Answer::status(404), UpdateProblem::BadAnswer),
        (Answer::status(503), UpdateProblem::Unreachable),
        (huge, UpdateProblem::BadAnswer),
    ] {
        let server = TestServer::start();
        let install = TestInstall::new(InstallKind::TarGz);
        server.serve("/releases", answer);

        assert_eq!(install.updater(&server, &[]).check(), Err(problem));
    }
}

fn listed(releases: &[(&str, bool, bool)]) -> String {
    let releases: Vec<_> = releases
        .iter()
        .map(|&(tag, draft, prerelease)| {
            serde_json::json!({
                "tag_name": tag, "draft": draft, "prerelease": prerelease,
                "body": "", "assets": [],
            })
        })
        .collect();
    serde_json::Value::from(releases).to_string()
}

fn offered(releases: &[(&str, bool, bool)]) -> Option<String> {
    let server = TestServer::start();
    let install = TestInstall::new(InstallKind::TarGz);
    server.serve("/releases", Answer::ok(listed(releases)));
    let found = install.updater(&server, &[]).check().unwrap();
    found.map(|update| update.version)
}

#[test]
fn the_newest_by_version_is_offered() {
    let pre_releases = [
        ("v0.4.0", false, true),
        ("v0.10.0", false, true),
        ("v0.9.0", false, true),
        ("v1.0.0", true, false),
        ("nightly", false, false),
        ("v2", false, false),
    ];
    assert_eq!(offered(&pre_releases).as_deref(), Some("0.10.0"));

    let with_full = [("v0.4.0", false, false), ("v0.5.0", false, true)];
    assert_eq!(offered(&with_full).as_deref(), Some("0.4.0"));

    let old_full = [("v0.1.0", false, false), ("v0.5.0", false, true)];
    assert_eq!(offered(&old_full), None);

    assert_eq!(
        offered(&[("v0.3.0", false, false), ("v0.2.9", false, false)]),
        None
    );
    assert_eq!(offered(&[]), None);
}

#[test]
fn notes_are_plain_text_and_bounded() {
    let server = TestServer::start();
    let install = TestInstall::new(InstallKind::TarGz);
    let body = format!("a\u{1b}[31m\r\nb\t\u{202e}c\u{0}{}", "d".repeat(20_000));
    let list = serde_json::json!([{
        "tag_name": "v0.5.0", "draft": false, "prerelease": false, "body": body,
        "html_url": "https://example.org/", "assets": [],
    }]);
    server.serve("/releases", Answer::ok(list.to_string()));

    let found = install.updater(&server, &[]).check().unwrap().unwrap();

    assert!(found.notes.starts_with("a[31m\nb\tcd"));
    assert_eq!(found.notes.chars().count(), 16_000);
    assert_eq!(
        found.page,
        "https://github.com/caduvarela/dbased/releases/tag/v0.5.0"
    );
}

#[test]
fn a_tag_cannot_carry_a_path() {
    assert_eq!(offered(&[("v0.5.0/../x", false, false)]), None);
    assert_eq!(offered(&[("v0.5.0?x=1", false, false)]), None);
}

#[test]
fn each_installation_has_its_file() {
    let version = Version::parse("0.4.1").unwrap();
    let names = [
        InstallKind::WindowsInstaller,
        InstallKind::WindowsPortable,
        InstallKind::Deb,
        InstallKind::TarGz,
        InstallKind::Other,
    ]
    .map(|kind| super::install::file_name(kind, &version));

    assert_eq!(
        names.map(|name| name.unwrap_or_default()),
        [
            "dbased-0.4.1-windows-x64-setup.exe",
            "dbased-0.4.1-windows-x64.zip",
            "dbased_0.4.1_amd64.deb",
            "dbased-0.4.1-linux-x64.tar.gz",
            "",
        ]
    );
    assert_eq!(check::SUMS_NAME, "SHA256SUMS");
}

#[test]
fn a_package_is_installed_by_the_user() {
    let scene = Scene::new(InstallKind::Deb, "dbased_0.5.0_amd64.deb", b"deb");
    let updater = scene.checked();

    let downloaded = fetch(&updater).unwrap();

    let command = format!("sudo apt install '{}'", downloaded.file.display());
    assert_eq!(downloaded.next, UpdateStep::RunCommand { command });
    assert_eq!(updater.install(), Err(UpdateProblem::NothingToInstall));
    assert!(downloaded.file.exists());
}

#[test]
fn a_quote_in_the_path_stays_inside_the_command() {
    let step = super::install::next_step(InstallKind::Deb, Path::new("/home/o'x; y/a.deb"));

    let command = r"sudo apt install '/home/o'\''x; y/a.deb'".to_owned();
    assert_eq!(step, UpdateStep::RunCommand { command });
}

#[test]
fn a_portable_copy_is_only_shown() {
    let name = "dbased-0.5.0-windows-x64.zip";
    let scene = Scene::new(InstallKind::WindowsPortable, name, b"zip");
    let updater = scene.checked();

    assert_eq!(fetch(&updater).unwrap().next, UpdateStep::ShowInFolder);
}

fn installer() -> Scene {
    let name = "dbased-0.5.0-windows-x64-setup.exe";
    Scene::new(InstallKind::WindowsInstaller, name, b"installer")
}

#[test]
fn the_installer_is_started_without_questions() {
    let scene = installer();
    let updater = scene.checked();
    let downloaded = fetch(&updater).unwrap();

    updater.install().unwrap();

    let started = scene.install.started.lock().unwrap().clone();
    let downloads = scene.install.downloads();
    let log = format!("/LOG={}", downloads.join("install.log").display());
    let arguments = ["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/UPDATE=1"];
    let mut arguments = arguments.map(str::to_owned).to_vec();
    arguments.push(log);
    assert_eq!(started, [(downloaded.file, arguments)]);
}

#[test]
fn an_installer_that_changed_nothing_is_told_once_at_the_next_start() {
    let scene = installer();
    let updater = scene.checked();
    fetch(&updater).unwrap();
    updater.install().unwrap();
    let downloads = scene.install.downloads();
    let earlier = Version::parse("0.4.0").unwrap();

    let failed = super::outcome::take(&downloads, &earlier).unwrap();

    assert_eq!(failed.version, "0.5.0");
    assert_eq!(failed.log, downloads.join("install.log"));
    assert_eq!(super::outcome::take(&downloads, &earlier), None);
}

#[test]
fn an_installed_version_is_not_told_as_a_failure() {
    let scene = installer();
    let updater = scene.checked();
    fetch(&updater).unwrap();
    updater.install().unwrap();
    let downloads = scene.install.downloads();
    let installed = Version::parse("0.5.0").unwrap();

    assert_eq!(super::outcome::take(&downloads, &installed), None);
}

#[test]
fn a_build_without_keys_offers_the_page_only() {
    let scene = installer();
    scene.release.publish(&scene.server);
    let updater = scene.install.updater(&scene.server, &[]);

    let available = updater.check().unwrap().unwrap();

    assert_eq!(available.version, "0.5.0");
    assert_eq!(available.bytes, None);
}

#[test]
fn a_file_changed_after_the_download_is_not_run() {
    let scene = installer();
    let updater = scene.checked();
    let downloaded = fetch(&updater).unwrap();
    fs::write(&downloaded.file, b"Installer").unwrap();

    assert_eq!(updater.install(), Err(UpdateProblem::NothingToInstall));

    assert!(scene.install.started.lock().unwrap().is_empty());
    assert!(scene.install.downloaded().is_empty());
}

struct Entry<'a> {
    path: &'a str,
    kind: EntryType,
    data: &'a [u8],
}

fn entry<'a>(path: &'a str, data: &'a [u8]) -> Entry<'a> {
    Entry {
        path,
        kind: EntryType::Regular,
        data,
    }
}

fn typed(path: &str, kind: EntryType) -> Entry<'_> {
    Entry {
        path,
        kind,
        data: &[],
    }
}

// @NOTE: the name is written straight into the header, which the library refuses to do for a
// path that climbs out.
fn archive(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut builder = Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for entry in entries {
        let mut header = Header::new_gnu();
        header.as_old_mut().name[..entry.path.len()].copy_from_slice(entry.path.as_bytes());
        header.set_entry_type(entry.kind);
        header.set_size(entry.data.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append(&header, entry.data).unwrap();
    }
    let mut encoder = builder.into_inner().unwrap();
    encoder.flush().unwrap();
    encoder.finish().unwrap()
}

const FOLDER: &str = "dbased-0.5.0-linux-x64/";

fn downloaded_archive(bytes: &[u8]) -> (Scene, Updater) {
    let scene = Scene::new(InstallKind::TarGz, NAME, bytes);
    let executable = scene.install.executable();
    fs::create_dir_all(executable.parent().unwrap()).unwrap();
    fs::write(&executable, b"old").unwrap();
    let updater = scene.checked();
    fetch(&updater).unwrap();
    (scene, updater)
}

fn install_archive(bytes: &[u8]) -> (Scene, Result<(), UpdateProblem>) {
    let (scene, updater) = downloaded_archive(bytes);
    let outcome = updater.install();
    (scene, outcome)
}

fn new_release_of(binary: &[u8]) -> Vec<u8> {
    archive(&[entry("dbased-0.5.0-linux-x64/dbased", binary)])
}

fn names_in(folder: &Path) -> Vec<std::ffi::OsString> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    names
}

#[test]
fn a_tarball_replaces_the_binary_and_keeps_the_old_one() {
    let bytes = archive(&[
        typed(FOLDER, EntryType::Directory),
        entry("dbased-0.5.0-linux-x64/LICENSE", b"license"),
        entry("dbased-0.5.0-linux-x64/dbased", b"new"),
    ]);

    let (scene, outcome) = install_archive(&bytes);

    outcome.unwrap();
    let executable = scene.install.executable();
    let folder = executable.parent().unwrap();
    assert_eq!(fs::read(&executable).unwrap(), b"new");
    assert_eq!(fs::read(folder.join("dbased.previous")).unwrap(), b"old");
    let mut files: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    files.sort();
    assert_eq!(files, ["dbased", "dbased.previous"]);
    assert!(scene.install.downloaded().is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&executable).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }
}

#[test]
fn an_archive_with_anything_else_is_refused() {
    let binary = || entry("dbased-0.5.0-linux-x64/dbased", b"new");
    let hostile = [
        vec![binary(), entry("dbased-0.5.0-linux-x64/../escaped", b"x")],
        vec![binary(), entry("dbased-0.5.0-linux-x64/..", b"x")],
        vec![binary(), entry("../escaped", b"x")],
        vec![binary(), entry("/tmp/escaped", b"x")],
        vec![binary(), entry("other/dbased", b"x")],
        vec![binary(), entry("dbased-0.5.0-linux-x64/more/file", b"x")],
        vec![
            binary(),
            typed("dbased-0.5.0-linux-x64/link", EntryType::Symlink),
        ],
        vec![
            binary(),
            typed("dbased-0.5.0-linux-x64/link", EntryType::Link),
        ],
        vec![
            binary(),
            typed("dbased-0.5.0-linux-x64/pipe", EntryType::Fifo),
        ],
        vec![
            binary(),
            typed("dbased-0.5.0-linux-x64/more/", EntryType::Directory),
        ],
        vec![typed("dbased-0.5.0-linux-x64/dbased", EntryType::Symlink)],
        vec![binary(), binary()],
        vec![entry("dbased-0.5.0-linux-x64/LICENSE", b"license")],
    ];
    for (index, entries) in hostile.iter().enumerate() {
        let (scene, outcome) = install_archive(&archive(entries));

        assert_eq!(outcome, Err(UpdateProblem::NotVerified), "case {index}");
        assert_eq!(fs::read(scene.install.executable()).unwrap(), b"old");
        assert!(scene.install.downloaded().is_empty());
    }
}

#[test]
fn a_tarball_changed_after_the_download_is_not_installed() {
    let (scene, updater) = downloaded_archive(&new_release_of(b"new"));
    let download = scene.install.downloaded().remove(0);
    fs::write(download.join(NAME), new_release_of(b"bad")).unwrap();

    let outcome = updater.install();

    assert!(matches!(
        outcome,
        Err(UpdateProblem::NothingToInstall | UpdateProblem::NotVerified)
    ));
    assert_eq!(fs::read(scene.install.executable()).unwrap(), b"old");
    assert!(scene.install.downloaded().is_empty());
}

// @NOTE: what stands in the way also stops an administrator, and is the same on Windows.
#[test]
fn a_swap_that_cannot_finish_leaves_the_program_and_can_be_tried_again() {
    for in_the_way in ["dbased.new", "dbased.previous"] {
        let (scene, updater) = downloaded_archive(&new_release_of(b"new"));
        let executable = scene.install.executable();
        let folder = executable.parent().unwrap();
        file_at(folder, &format!("{in_the_way}/file"), "");

        assert_eq!(updater.install(), Err(UpdateProblem::Storage));

        assert_eq!(fs::read(&executable).unwrap(), b"old", "{in_the_way}");
        assert_eq!(names_in(folder), ["dbased", in_the_way]);
        fs::remove_dir_all(folder.join(in_the_way)).unwrap();
        updater.install().unwrap();
        assert_eq!(fs::read(&executable).unwrap(), b"new", "{in_the_way}");
    }
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_written_keeps_the_program() {
    use std::os::unix::fs::PermissionsExt as _;

    let (scene, updater) = downloaded_archive(&new_release_of(b"new"));
    let executable = scene.install.executable();
    let folder = executable.parent().unwrap();
    fs::write(folder.join("THIRD-PARTY-LICENSES.txt"), "").unwrap();
    let mode = |mode| fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    mode(0o500);
    // @NOTE: an administrator writes anyway, and then there is nothing to see here.
    if fs::write(folder.join("probe"), "").is_ok() {
        return;
    }
    let linux = Machine {
        system: System::Linux,
        x86_64: true,
        executable: Some(executable.clone()),
        root: folder.to_owned(),
    };

    let kind = linux.install_kind();
    let outcome = updater.install();
    mode(0o700);

    assert_eq!(kind, InstallKind::Other);
    assert_eq!(outcome, Err(UpdateProblem::Storage));
    assert_eq!(fs::read(&executable).unwrap(), b"old");
    assert_eq!(names_in(folder), ["THIRD-PARTY-LICENSES.txt", "dbased"]);
}

// @NOTE: another window of DBased still runs the old version and offers the same update.
#[test]
fn installing_the_same_version_again_keeps_the_one_before() {
    let bytes = new_release_of(b"new");
    let (scene, updater) = downloaded_archive(&bytes);
    updater.install().unwrap();
    let other_window = scene.install.updater(&scene.server, &[&scene.key]);
    other_window.check().unwrap();
    fetch(&other_window).unwrap();

    other_window.install().unwrap();

    let executable = scene.install.executable();
    let previous = executable.parent().unwrap().join("dbased.previous");
    assert_eq!(fs::read(&executable).unwrap(), b"new");
    assert_eq!(fs::read(previous).unwrap(), b"old");
}

/// A program just written can be busy for a moment, while another test forks.
#[cfg(target_os = "linux")]
fn when_free<T>(mut run: impl FnMut() -> std::io::Result<T>) -> T {
    let limit = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match run() {
            Ok(value) => return value,
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                assert!(std::time::Instant::now() < limit, "the program stayed busy");
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("cannot run the program: {error}"),
        }
    }
}

// @NOTE: the `tar.gz` is for Linux, where a running program cannot be written over.
#[cfg(target_os = "linux")]
#[test]
fn a_running_program_goes_on_and_its_place_holds_the_new_one() {
    use std::process::{Command, Stdio};

    let scene = Scene::new(
        InstallKind::TarGz,
        NAME,
        &new_release_of(b"#!/bin/sh\necho new\n"),
    );
    let executable = scene.install.executable();
    let folder = executable.parent().unwrap();
    fs::create_dir_all(folder).unwrap();
    // @NOTE: a shell under our name stands in for DBased: a real program, waiting for a line.
    fs::copy("/bin/sh", &executable).unwrap();
    let mut running = when_free(|| {
        Command::new(&executable)
            .args(["-c", "read line; echo still here"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
    });
    let updater = scene.checked();
    fetch(&updater).unwrap();

    updater.install().unwrap();

    running.stdin.take().unwrap().write_all(b"go\n").unwrap();
    let old = running.wait_with_output().unwrap();
    assert_eq!(old.stdout, b"still here\n");
    let new = when_free(|| Command::new(&executable).output());
    assert_eq!(new.stdout, b"new\n");
    let previous = folder.join("dbased.previous");
    let kept = when_free(|| Command::new(&previous).args(["-c", "echo old"]).output());
    assert_eq!(kept.stdout, b"old\n");
}

fn machine(system: System, root: &Path, executable: &str) -> Machine {
    Machine {
        system,
        x86_64: true,
        executable: Some(root.join(executable)),
        root: root.to_owned(),
    }
}

fn file_at(root: &Path, path: &str, contents: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

#[test]
fn windows_is_told_apart_by_the_uninstaller() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    file_at(root, "app/dbased.exe", "");
    let windows = machine(System::Windows, root, "app/dbased.exe");
    assert_eq!(windows.install_kind(), InstallKind::WindowsPortable);

    file_at(root, "app/unins000.exe", "");

    assert_eq!(windows.install_kind(), InstallKind::WindowsInstaller);
}

#[test]
fn linux_is_a_package_a_tarball_or_neither() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    file_at(root, "usr/bin/dbased", "");
    let system = machine(System::Linux, root, "usr/bin/dbased");
    assert_eq!(system.install_kind(), InstallKind::Other);
    file_at(
        root,
        "var/lib/dpkg/info/dbased.list",
        "/usr\n/usr/bin/dbased\n",
    );
    assert_eq!(system.install_kind(), InstallKind::Deb);

    file_at(root, "home/dbased", "");
    let unpacked = machine(System::Linux, root, "home/dbased");
    assert_eq!(unpacked.install_kind(), InstallKind::Other);
    file_at(root, "home/THIRD-PARTY-LICENSES.txt", "");
    assert_eq!(unpacked.install_kind(), InstallKind::TarGz);
    assert_eq!(fs::read_dir(root.join("home")).unwrap().count(), 2);

    let other_processor = Machine {
        x86_64: false,
        ..unpacked
    };
    assert_eq!(other_processor.install_kind(), InstallKind::Other);
}

#[test]
fn only_old_downloads_are_cleared_away() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    file_at(root, "download-0123/file", "");
    file_at(root, "keep/file", "");
    let hour = Duration::from_secs(3600);

    download::remove_leftovers(root, SystemTime::now(), hour);
    assert!(root.join("download-0123").exists());
    download::remove_leftovers(root, SystemTime::now() + hour * 2, hour);

    assert!(!root.join("download-0123").exists());
    assert!(root.join("keep").exists());
}
