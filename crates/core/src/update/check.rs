//! Asking GitHub for the releases and picking the one to offer.

use std::io::Read as _;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use dbased_commands::{InstallKind, UpdateProblem};
use semver::Version;
use serde::Deserialize;
use ureq::http::Response;
use ureq::{Agent, Body};

use super::{Source, header, install};

pub(super) const SUMS_NAME: &str = "SHA256SUMS";
pub(super) const SIGNATURE_NAME: &str = "SHA256SUMS.minisig";
/// A hundred releases with long notes fit many times over.
const LIST_LIMIT: u64 = 4 * 1024 * 1024;
const NOTES_LIMIT: usize = 16_000;
const VERSION_LIMIT: usize = 64;
const DEFAULT_WAIT_SECONDS: u64 = 60;
const LONGEST_WAIT_SECONDS: u64 = 24 * 60 * 60;

#[derive(Deserialize)]
struct ListedRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<ListedFile>,
}

#[derive(Deserialize)]
struct ListedFile {
    name: String,
    size: u64,
    state: Option<String>,
}

/// A published release whose tag is a version.
#[derive(Debug, Clone)]
pub(super) struct Release {
    pub(super) version: Version,
    /// `version`, with or without a `v`: safe in an address.
    pub(super) tag: String,
    pub(super) prerelease: bool,
    pub(super) notes: String,
    /// Name and size of each file that is there.
    pub(super) files: Vec<(String, u64)>,
}

impl Release {
    fn size_of(&self, name: &str) -> Option<u64> {
        self.files
            .iter()
            .find(|(file, _)| file == name)
            .map(|&(_, size)| size)
    }

    /// The bytes of the file for this installation; `None` when it, the sums or their
    /// signature are missing.
    pub(super) fn file_size(&self, kind: InstallKind) -> Option<u64> {
        let name = install::file_name(kind, &self.version)?;
        self.size_of(SUMS_NAME)?;
        self.size_of(SIGNATURE_NAME)?;
        self.size_of(&name)
    }
}

/// The last answer, kept for when GitHub says it has not changed.
#[derive(Debug, Clone)]
pub(super) struct ReleaseList {
    entity_tag: Option<String>,
    pub(super) releases: Vec<Release>,
}

pub(super) fn fetch(
    source: &Source,
    agent: &Agent,
    known: Option<&ReleaseList>,
) -> Result<ReleaseList, UpdateProblem> {
    let entity_tag = known.and_then(|list| list.entity_tag.as_deref());
    let response = source.get(agent, &source.releases, entity_tag)?;
    let status = response.status().as_u16();
    if status == 304 {
        return known.cloned().ok_or(UpdateProblem::BadAnswer);
    }
    refusal(&response)?;
    let entity_tag = header(&response, "etag").map(str::to_owned);
    let mut bytes = Vec::new();
    let mut reader = response.into_body().into_reader().take(LIST_LIMIT + 1);
    reader
        .read_to_end(&mut bytes)
        .map_err(|_| UpdateProblem::Unreachable)?;
    if bytes.len() as u64 > LIST_LIMIT {
        return Err(UpdateProblem::BadAnswer);
    }
    Ok(ReleaseList {
        entity_tag,
        releases: parse(&bytes)?,
    })
}

/// What an answer other than the one asked for means.
pub(super) fn refusal(response: &Response<Body>) -> Result<(), UpdateProblem> {
    match response.status().as_u16() {
        200 => Ok(()),
        403 | 429 => Err(UpdateProblem::RateLimited {
            seconds: wait_seconds(response, SystemTime::now()),
        }),
        500..=599 => Err(UpdateProblem::Unreachable),
        _ => Err(UpdateProblem::BadAnswer),
    }
}

fn wait_seconds(response: &Response<Body>, now: SystemTime) -> u64 {
    let number = |name| header(response, name).and_then(|value| value.trim().parse::<u64>().ok());
    let until_reset = || {
        let used_up = number("x-ratelimit-remaining") == Some(0);
        let reset = number("x-ratelimit-reset").filter(|_| used_up)?;
        let now = now.duration_since(UNIX_EPOCH).ok()?.as_secs();
        Some(reset.saturating_sub(now))
    };
    number("retry-after")
        .or_else(until_reset)
        .unwrap_or(DEFAULT_WAIT_SECONDS)
        .clamp(1, LONGEST_WAIT_SECONDS)
}

pub(super) fn seconds_left(until: Instant) -> Option<u64> {
    let left = until.checked_duration_since(Instant::now())?;
    Some(left.as_secs() + 1)
}

fn parse(bytes: &[u8]) -> Result<Vec<Release>, UpdateProblem> {
    let listed: Vec<ListedRelease> =
        serde_json::from_slice(bytes).map_err(|_| UpdateProblem::BadAnswer)?;
    Ok(listed.into_iter().filter_map(published).collect())
}

fn published(listed: ListedRelease) -> Option<Release> {
    if listed.draft {
        return None;
    }
    let text = listed
        .tag_name
        .strip_prefix('v')
        .unwrap_or(&listed.tag_name);
    if text.len() > VERSION_LIMIT {
        return None;
    }
    // @NOTE: a parsed version holds only letters, digits, `.`, `-` and `+`, so it cannot
    // leave a path or an address it is put into.
    let version = Version::parse(text).ok()?;
    if version.to_string() != text {
        return None;
    }
    let files = listed
        .assets
        .into_iter()
        .filter(|file| {
            file.state
                .as_deref()
                .is_none_or(|state| state == "uploaded")
        })
        .map(|file| (file.name, file.size))
        .collect();
    Some(Release {
        prerelease: listed.prerelease || !version.pre.is_empty(),
        version,
        tag: listed.tag_name,
        notes: plain_text(listed.body.as_deref().unwrap_or_default()),
        files,
    })
}

/// Pre-releases count only while there is no full release at all.
pub(super) fn newest<'a>(releases: &'a [Release], running: &Version) -> Option<&'a Release> {
    let has_full_release = releases.iter().any(|release| !release.prerelease);
    releases
        .iter()
        .filter(|release| !has_full_release || !release.prerelease)
        .filter(|release| release.version.cmp_precedence(running).is_gt())
        .max_by(|one, other| one.version.cmp_precedence(&other.version))
}

/// The notes as they can be shown: bounded, without control characters or the ones that
/// reorder the text around them.
fn plain_text(notes: &str) -> String {
    let hidden = |character: char| {
        (character.is_control() && !matches!(character, '\n' | '\t'))
            || matches!(
                character,
                '\u{061c}'
                    | '\u{200b}'..='\u{200f}'
                    | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{2069}'
                    | '\u{feff}'
            )
    };
    notes
        .chars()
        .filter(|&character| !hidden(character))
        .take(NOTES_LIMIT)
        .collect()
}
