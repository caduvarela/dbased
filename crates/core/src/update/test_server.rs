//! A local server that plays GitHub, and throwaway keys that sign as minisign does.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use blake2::{Blake2b512, Digest as _};
use dbased_commands::InstallKind;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair as _};
use semver::Version;
use sha2::Sha256;

use super::install::{Machine, System};
use super::{Launch, Origins, Source, Updater};

/// What the server sends for a path.
#[derive(Clone)]
pub(crate) struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    /// Closes after this many bytes of the body, having announced all of it.
    cut_at: Option<usize>,
    /// Waits this long after the first half of the body.
    pause: Option<Duration>,
}

impl Answer {
    pub(crate) fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self::status(200).with_body(body)
    }

    pub(crate) fn status(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
            cut_at: None,
            pause: None,
        }
    }

    pub(crate) fn redirect(location: &str) -> Self {
        Self::status(302).header("location", location)
    }

    pub(crate) fn with_body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }

    pub(crate) fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    pub(crate) fn cut_at(mut self, bytes: usize) -> Self {
        self.cut_at = Some(bytes);
        self
    }

    pub(crate) fn paused(mut self, pause: Duration) -> Self {
        self.pause = Some(pause);
        self
    }
}

/// One request as it arrived.
#[derive(Debug, Clone)]
pub(crate) struct Asked {
    pub(crate) path: String,
    /// Names in lower case.
    pub(crate) headers: Vec<(String, String)>,
}

#[derive(Default)]
struct Served {
    answers: HashMap<String, Answer>,
    asked: Vec<Asked>,
}

pub(crate) struct TestServer {
    pub(crate) authority: String,
    served: Arc<Mutex<Served>>,
}

impl TestServer {
    pub(crate) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let authority = listener.local_addr().unwrap().to_string();
        let served = Arc::new(Mutex::new(Served::default()));
        let shared = Arc::clone(&served);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let shared = Arc::clone(&shared);
                thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let Some(asked) = read_request(&mut reader) else {
                        return;
                    };
                    let answer = {
                        let mut served = shared.lock().unwrap();
                        let path = asked.path.split('?').next().unwrap().to_owned();
                        served.asked.push(asked);
                        served.answers.get(&path).cloned()
                    };
                    send(&mut stream, answer.unwrap_or(Answer::status(404)));
                });
            }
        });
        Self { authority, served }
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.authority)
    }

    pub(crate) fn serve(&self, path: &str, answer: Answer) {
        let mut served = self.served.lock().unwrap();
        served.answers.insert(path.to_owned(), answer);
    }

    pub(crate) fn asked(&self) -> Vec<Asked> {
        self.served.lock().unwrap().asked.clone()
    }
}

fn read_request(reader: &mut impl BufRead) -> Option<Asked> {
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let path = line.split_whitespace().nth(1)?.to_owned();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim_end().split_once(':') else {
            break;
        };
        headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
    }
    Some(Asked { path, headers })
}

// @NOTE: a client that gave up closes early, so write errors are expected.
fn send(stream: &mut impl Write, answer: Answer) {
    let mut head = format!("HTTP/1.1 {} Test\r\n", answer.status);
    for (name, value) in &answer.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    let length = answer.body.len();
    head.push_str(&format!(
        "content-length: {length}\r\nconnection: close\r\n\r\n"
    ));
    stream.write_all(head.as_bytes()).ok();
    let body = &answer.body[..answer.cut_at.unwrap_or(length).min(length)];
    let (first, rest) = body.split_at(body.len() / 2);
    stream.write_all(first).ok();
    stream.flush().ok();
    if let Some(pause) = answer.pause {
        thread::sleep(pause);
    }
    stream.write_all(rest).ok();
    stream.flush().ok();
}

/// A key made for one test run and thrown away with it.
pub(crate) struct TestKey {
    pair: Ed25519KeyPair,
    id: [u8; 8],
}

impl TestKey {
    pub(crate) fn new() -> Self {
        let random = SystemRandom::new();
        let document = Ed25519KeyPair::generate_pkcs8(&random).unwrap();
        let mut id = [0; 8];
        random.fill(&mut id).unwrap();
        Self {
            pair: Ed25519KeyPair::from_pkcs8(document.as_ref()).unwrap(),
            id,
        }
    }

    /// As the second line of `minisign.pub`.
    pub(crate) fn public(&self) -> String {
        base64(&[b"Ed", &self.id[..], self.pair.public_key().as_ref()].concat())
    }

    /// As `minisign -S -H -t <comment>` writes `SHA256SUMS.minisig`.
    pub(crate) fn sign(&self, data: &[u8], comment: &str) -> Vec<u8> {
        let signature = self.pair.sign(&Blake2b512::digest(data));
        let signed_comment = [signature.as_ref(), comment.as_bytes()].concat();
        let global = self.pair.sign(&signed_comment);
        let line = base64(&[b"ED", &self.id[..], signature.as_ref()].concat());
        let global = base64(global.as_ref());
        format!("untrusted comment: test\n{line}\ntrusted comment: {comment}\n{global}\n")
            .into_bytes()
    }
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let mut group = [0; 4];
        group[1..=chunk.len()].copy_from_slice(chunk);
        let number = u32::from_be_bytes(group);
        for index in 0..4 {
            if index <= chunk.len() {
                text.push(ALPHABET[(number >> (18 - 6 * index)) as usize & 63] as char);
            } else {
                text.push('=');
            }
        }
    }
    text
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A release on the server; change the fields, then `publish` it.
pub(crate) struct Publication {
    pub(crate) version: String,
    pub(crate) file_name: String,
    /// What is served, which may differ from what was signed.
    pub(crate) file: Vec<u8>,
    pub(crate) announced: u64,
    pub(crate) sums: Vec<u8>,
    pub(crate) signature: Vec<u8>,
}

impl Publication {
    /// An honest one, signed by `key`.
    pub(crate) fn new(key: &TestKey, version: &str, name: &str, file: &[u8]) -> Self {
        let sums = format!("{}  {name}\n", sha256_hex(file)).into_bytes();
        Self {
            version: version.to_owned(),
            file_name: name.to_owned(),
            file: file.to_vec(),
            announced: file.len() as u64,
            signature: key.sign(&sums, &format!("dbased {version}")),
            sums,
        }
    }

    pub(crate) fn path(&self, name: &str) -> String {
        format!("/files/v{}/{name}", self.version)
    }

    pub(crate) fn publish(&self, server: &TestServer) {
        let list = serde_json::json!([{
            "tag_name": format!("v{}", self.version),
            "draft": false,
            "prerelease": true,
            "body": "Notes",
            "assets": [
                { "name": self.file_name, "size": self.announced, "state": "uploaded" },
                { "name": "SHA256SUMS", "size": self.sums.len(), "state": "uploaded" },
                { "name": "SHA256SUMS.minisig", "size": self.signature.len(), "state": "uploaded" },
            ],
        }]);
        server.serve("/releases", Answer::ok(list.to_string()));
        server.serve(&self.path("SHA256SUMS"), Answer::ok(self.sums.clone()));
        let signature = Answer::ok(self.signature.clone());
        server.serve(&self.path("SHA256SUMS.minisig"), signature);
        server.serve(&self.path(&self.file_name), Answer::ok(self.file.clone()));
    }
}

/// The programs started, each with its arguments.
pub(crate) type Started = Arc<Mutex<Vec<(PathBuf, Vec<String>)>>>;

/// What the tests change of an installation; the rest is a folder of its own for each.
pub(crate) struct TestInstall {
    pub(crate) directory: tempfile::TempDir,
    pub(crate) kind: InstallKind,
    pub(crate) started: Started,
}

impl TestInstall {
    pub(crate) fn new(kind: InstallKind) -> Self {
        Self {
            directory: tempfile::tempdir().unwrap(),
            kind,
            started: Arc::default(),
        }
    }

    pub(crate) fn downloads(&self) -> PathBuf {
        self.directory.path().join("updates")
    }

    pub(crate) fn executable(&self) -> PathBuf {
        self.directory.path().join("app").join("dbased")
    }

    /// What is left of any download.
    pub(crate) fn downloaded(&self) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(self.downloads()) else {
            return Vec::new();
        };
        entries.map(|entry| entry.unwrap().path()).collect()
    }

    pub(crate) fn updater(&self, server: &TestServer, keys: &[&TestKey]) -> Updater {
        let started = Arc::clone(&self.started);
        let launch: Launch = Box::new(move |program: &Path, arguments: &[&str]| {
            let arguments = arguments.iter().map(|&argument| argument.to_owned());
            let call = (program.to_owned(), arguments.collect());
            started.lock().unwrap().push(call);
            Ok(())
        });
        let machine = Machine {
            system: System::Other,
            x86_64: true,
            executable: Some(self.executable()),
            root: self.directory.path().join("root"),
        };
        Updater {
            source: Source {
                releases: server.url("/releases"),
                files: server.url("/files"),
                redirects: Origins {
                    scheme: "http",
                    authorities: vec![server.authority.clone()],
                },
                https_only: false,
                system_proxy: false,
            },
            keys: keys.iter().map(|key| key.public()).collect(),
            running: Version::new(0, 3, 0),
            machine,
            kind: OnceLock::from(self.kind),
            downloads: Some(self.downloads()),
            launch,
            state: Mutex::default(),
            downloading: Mutex::default(),
            leftovers: std::sync::Once::new(),
        }
    }
}
