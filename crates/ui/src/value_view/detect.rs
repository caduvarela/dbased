//! What a cell holds: its type first, its content second (docs/PROJECT.md, 23.3).

use std::borrow::Cow;

use dbased_commands::Value;

use super::base64::{self, DataUrl, DecodeError};
use super::unpack::{self, Packing, UnpackError};
use super::{Limits, Stop, json, xml};

mod file_type;

pub use file_type::FileType;

/// A cell as loaded; `is_cut` when the value is longer than what is here.
#[derive(Clone, Copy)]
pub struct Cell<'a> {
    pub value: &'a Value,
    pub type_name: &'a str,
    pub is_cut: bool,
}

/// How the panel shows the result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Null,
    Empty,
    /// A number, boolean, date, time or UUID: its text, nothing guessed.
    Plain,
    Text,
    Json,
    Xml,
    /// Source only: never laid out or rendered.
    Html,
    Image(FileType),
    /// Bytes of a known file type, as hex with its name.
    File(FileType),
    Binary,
}

/// What was done to reach what is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Base64,
    DataUrl,
    Gzip,
    Zlib,
}

/// Why a step that should have been taken was not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// The value is not all loaded: nothing is decoded, formatted or drawn.
    Cut,
    TooLarge,
    NotBase64,
    Stopped,
}

#[derive(Clone)]
pub struct Found<'a> {
    pub shown: Shown,
    /// What is shown: the stored value, or what the steps made of it.
    pub bytes: Cow<'a, [u8]>,
    /// In the order they were taken.
    pub steps: Vec<Step>,
    /// Text stored in a column of bytes.
    pub is_binary_text: bool,
    pub problem: Option<Problem>,
}

// @NOTE: values are never logged, so only sizes are printed.
impl std::fmt::Debug for Found<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Found")
            .field("shown", &self.shown)
            .field("length", &self.bytes.len())
            .field("steps", &self.steps)
            .field("is_binary_text", &self.is_binary_text)
            .field("problem", &self.problem)
            .finish()
    }
}

impl<'a> Found<'a> {
    fn new(shown: Shown, bytes: Cow<'a, [u8]>) -> Self {
        Self {
            shown,
            bytes,
            steps: Vec::new(),
            is_binary_text: false,
            problem: None,
        }
    }

    fn after(shown: Shown, bytes: Cow<'a, [u8]>, steps: Vec<Step>) -> Self {
        let mut found = Self::new(shown, bytes);
        found.steps = steps;
        found
    }

    fn with_problem(mut self, problem: Option<Problem>) -> Self {
        self.problem = problem;
        self
    }

    /// The bytes as text, when they are UTF-8.
    pub fn text(&self) -> Option<&str> {
        std::str::from_utf8(&self.bytes).ok()
    }
}

struct Context<'s> {
    limits: Limits,
    stop: Stop<'s>,
}

/// What "Auto" shows for a cell.
pub fn detect<'a>(cell: Cell<'a>, limits: &Limits, stop: Stop) -> Found<'a> {
    let context = Context {
        limits: *limits,
        stop,
    };
    match cell.value {
        Value::Null => Found::new(Shown::Null, Cow::Borrowed(&[])),
        Value::Bool(value) => plain(value.to_string()),
        Value::Int(value) => plain(value.to_string()),
        Value::Float(value) => plain(value.to_string()),
        Value::Decimal(value)
        | Value::Timestamp(value)
        | Value::Date(value)
        | Value::Time(value)
        | Value::Uuid(value) => Found::new(Shown::Plain, Cow::Borrowed(value.as_bytes())),
        Value::Bytes(bytes) => stored_bytes(bytes, cell.is_cut, &context),
        Value::Json(text) => stored_text(text, Some(Shown::Json), cell.is_cut, &context),
        Value::Text(text) | Value::Unknown(text) => {
            let by_type = shown_by_type(cell.type_name);
            stored_text(text, by_type, cell.is_cut, &context)
        }
    }
}

fn plain(text: String) -> Found<'static> {
    Found::new(Shown::Plain, Cow::Owned(text.into_bytes()))
}

/// Types whose content is not guessed: XML is XML, and the braces of a Postgres array or
/// range are not JSON.
fn shown_by_type(type_name: &str) -> Option<Shown> {
    let name = type_name.to_ascii_lowercase();
    if name == "xml" {
        return Some(Shown::Xml);
    }
    let structured = name.ends_with("[]") || name.starts_with('_') || name.ends_with("range");
    structured.then_some(Shown::Text)
}

fn stored_text<'a>(
    text: &'a str,
    by_type: Option<Shown>,
    is_cut: bool,
    context: &Context,
) -> Found<'a> {
    let bytes = Cow::Borrowed(text.as_bytes());
    if is_cut {
        return Found::new(Shown::Text, bytes).with_problem(Some(Problem::Cut));
    }
    if text.is_empty() {
        return Found::new(Shown::Empty, bytes);
    }
    match by_type {
        Some(shown) => Found::new(shown, bytes),
        None => text_content(bytes, Vec::new(), context),
    }
}

fn stored_bytes<'a>(bytes: &'a [u8], is_cut: bool, context: &Context) -> Found<'a> {
    let content = Cow::Borrowed(bytes);
    if is_cut {
        return Found::new(Shown::Binary, content).with_problem(Some(Problem::Cut));
    }
    if bytes.is_empty() {
        return Found::new(Shown::Empty, content);
    }
    byte_content(content, Vec::new(), context)
}

/// What a run of bytes holds, stored or decoded.
// @NOTE: this and `text_content` call each other only after adding a step, so `decode_steps`
// bounds the depth.
fn byte_content<'a>(bytes: Cow<'a, [u8]>, mut steps: Vec<Step>, context: &Context) -> Found<'a> {
    if let Some(packing) = unpack::packing(&bytes) {
        let may_unpack = steps.len() < context.limits.decode_steps;
        match unpacked(&bytes, packing, may_unpack, context) {
            Ok(Some(content)) => {
                steps.push(step_of(packing));
                return byte_content(Cow::Owned(content), steps, context);
            }
            // @NOTE: a zlib header is two bytes that text can start with.
            Ok(None) if is_printable(&bytes) => {}
            Ok(None) if !may_unpack => {
                let file = FileType::of_packing(packing);
                return Found::after(Shown::File(file), bytes, steps);
            }
            Ok(None) => {}
            Err(error) => {
                let file = FileType::of_packing(packing);
                let found = Found::after(Shown::File(file), bytes, steps);
                return found.with_problem(Some(error));
            }
        }
    }
    if let Some(file) = FileType::of(&bytes) {
        let shown = if file.is_image() {
            Shown::Image(file)
        } else {
            Shown::File(file)
        };
        return Found::after(shown, bytes, steps);
    }
    if is_printable(&bytes) {
        let stored = steps.is_empty();
        let mut found = text_content(bytes, steps, context);
        found.is_binary_text = stored;
        return found;
    }
    Found::after(Shown::Binary, bytes, steps)
}

/// `Ok(None)` when it stays packed: damaged, or no more steps are taken.
fn unpacked(
    bytes: &[u8],
    packing: Packing,
    may_unpack: bool,
    context: &Context,
) -> Result<Option<Vec<u8>>, Problem> {
    if !may_unpack {
        return Ok(None);
    }
    match unpack::unpack(bytes, packing, &context.limits, context.stop) {
        Ok(content) => Ok(Some(content)),
        Err(UnpackError::Damaged) => Ok(None),
        Err(UnpackError::TooLarge) => Err(Problem::TooLarge),
        Err(UnpackError::Stopped) => Err(Problem::Stopped),
    }
}

fn step_of(packing: Packing) -> Step {
    match packing {
        Packing::Gzip => Step::Gzip,
        Packing::Zlib => Step::Zlib,
    }
}

/// Valid UTF-8 with no control character but tabs and line ends.
fn is_printable(bytes: &[u8]) -> bool {
    let is_allowed =
        |character: char| !character.is_control() || matches!(character, '\t' | '\n' | '\r');
    std::str::from_utf8(bytes).is_ok_and(|text| text.chars().all(is_allowed))
}

/// What a UTF-8 text holds.
fn text_content<'a>(bytes: Cow<'a, [u8]>, mut steps: Vec<Step>, context: &Context) -> Found<'a> {
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Found::after(Shown::Binary, bytes, steps);
    };
    let mut problem = None;
    if steps.len() < context.limits.decode_steps {
        match decoded(text, context) {
            Ok(Some((content, step))) => {
                steps.push(step);
                return byte_content(Cow::Owned(content), steps, context);
            }
            Ok(None) => {}
            Err(error) => problem = Some(error),
        }
    }
    let shown = markup_or_json(text, context);
    let problem = problem.or((context.stop)().then_some(Problem::Stopped));
    Found::after(shown, bytes, steps).with_problem(problem)
}

/// The content of a `data:` URL, or of a text that is surely Base64.
fn decoded(text: &str, context: &Context) -> Result<Option<(Vec<u8>, Step)>, Problem> {
    if let Some(url) = base64::data_url(text, &context.limits) {
        return decoded_url(&url, context);
    }
    if !base64::is_candidate(text, &context.limits) {
        return Ok(None);
    }
    match base64::decode(text, &context.limits, context.stop) {
        Ok(content) if is_recognized(&content, context) => Ok(Some((content, Step::Base64))),
        Ok(_) | Err(DecodeError::NotBase64) => Ok(None),
        Err(DecodeError::TooLarge) => Err(Problem::TooLarge),
        Err(DecodeError::Stopped) => Err(Problem::Stopped),
    }
}

fn decoded_url(url: &DataUrl, context: &Context) -> Result<Option<(Vec<u8>, Step)>, Problem> {
    match url.decode(&context.limits, context.stop) {
        Ok(content) => Ok(Some((content, Step::DataUrl))),
        Err(error) => Err(problem_of(error)),
    }
}

fn problem_of(error: DecodeError) -> Problem {
    match error {
        DecodeError::NotBase64 => Problem::NotBase64,
        DecodeError::TooLarge => Problem::TooLarge,
        DecodeError::Stopped => Problem::Stopped,
    }
}

/// Whether decoded bytes are clearly something: a file type or printable text, which JSON
/// and XML are. A hash or a token is neither.
fn is_recognized(content: &[u8], context: &Context) -> bool {
    if FileType::of(content).is_some() || is_printable(content) {
        return true;
    }
    let Some(packing) = unpack::packing(content) else {
        return false;
    };
    let unpacks = unpack::unpack(content, packing, &context.limits, context.stop);
    // @NOTE: past the limit it is still packed data, only too much of it.
    matches!(unpacks, Ok(_) | Err(UnpackError::TooLarge))
}

fn markup_or_json(text: &str, context: &Context) -> Shown {
    if json::is_document(text, &context.limits, context.stop) {
        return Shown::Json;
    }
    let start = text.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
    if !start.starts_with('<') {
        return Shown::Text;
    }
    if starts_like_html(start) {
        return Shown::Html;
    }
    match xml::check(text, &context.limits, context.stop) {
        Ok(()) => Shown::Xml,
        Err(_) => Shown::Text,
    }
}

fn starts_like_html(text: &str) -> bool {
    ["<!doctype html", "<html"].iter().any(|opening| {
        let head = text.as_bytes().get(..opening.len());
        head.is_some_and(|head| head.eq_ignore_ascii_case(opening.as_bytes()))
    })
}

/// "Decode Base64" from the menu: decodes anything that can be, then looks inside.
pub fn decode_base64<'a>(cell: Cell<'a>, limits: &Limits, stop: Stop) -> Found<'a> {
    let context = Context {
        limits: *limits,
        stop,
    };
    let stored: &'a [u8] = match cell.value {
        Value::Text(text) | Value::Unknown(text) | Value::Json(text) => text.as_bytes(),
        Value::Bytes(bytes) => bytes,
        _ => &[],
    };
    let refused = |problem| {
        let shown = match cell.value {
            Value::Bytes(_) => Shown::Binary,
            _ => Shown::Text,
        };
        Found::new(shown, Cow::Borrowed(stored)).with_problem(Some(problem))
    };
    if cell.is_cut {
        return refused(Problem::Cut);
    }
    let text = std::str::from_utf8(stored).unwrap_or_default();
    let decoded = match base64::data_url(text, limits) {
        Some(url) => url
            .decode(limits, stop)
            .map(|content| (content, Step::DataUrl)),
        None => base64::decode(text, limits, stop).map(|content| (content, Step::Base64)),
    };
    match decoded {
        Ok((content, step)) => byte_content(Cow::Owned(content), vec![step], &context),
        Err(error) => refused(problem_of(error)),
    }
}

/// The text of bytes that may not be UTF-8, with how many marks `�` stand for what is not.
/// Only for showing: it is never what gets copied.
pub fn lossy_text(bytes: &[u8]) -> (Cow<'_, str>, usize) {
    let invalid = bytes
        .utf8_chunks()
        .filter(|chunk| !chunk.invalid().is_empty())
        .count();
    (String::from_utf8_lossy(bytes), invalid)
}
