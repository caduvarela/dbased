//! What the panel puts on screen for a cell, with every step it took to get there
//! (docs/PROJECT.md 23.2, 23.3). Runs in the background and never takes the application down.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use dbased_commands::Value;

use super::detect::{self, Cell, FileType, Found, Problem, Shown, Step};
use super::picture::{self, Picture, PictureError, PictureLimits};
use super::{LayoutError, Limits, Position, Stop, json, rows, xml};

/// The "View as" menu; `Auto` unless the user chose otherwise for the column.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ViewAs {
    #[default]
    Auto,
    Text,
    Json,
    Xml,
    Image,
    Hex,
    Base64,
}

#[derive(Clone, Copy)]
pub struct Ask<'a> {
    pub value: &'a Value,
    pub type_name: &'a str,
    /// The value is longer than what is here.
    pub is_cut: bool,
    pub view: ViewAs,
    /// The stored text exactly, or hex for bytes.
    pub stored: bool,
    /// Characters a line holds before it wraps, to count the rows on screen.
    pub wrap_columns: usize,
}

/// Which grammar colors and folds a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Plain,
    Json,
    /// HTML, and XML, which its grammar reads well enough.
    Markup,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Words {
    /// Cut at the rows the screen takes.
    pub shown: Arc<str>,
    /// What Copy takes, whole.
    pub whole: Arc<str>,
    pub language: Language,
    /// The rows shown, when the text goes on past them.
    pub cut_at_rows: Option<usize>,
}

#[derive(Clone)]
pub enum Body {
    Null,
    Empty,
    Text(Words),
    Hex(Arc<[u8]>),
    Image(Arc<Picture>),
    /// A decoder panicked.
    Failed,
}

/// Why a value is not shown the way it was asked, or the way it looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    NotJson(Position),
    NotXml(Position),
    TooDeep,
    TooLarge,
    /// The layout would have changed more than the spacing.
    Changed,
    NotBase64,
    NotImage,
    ImageTooLarge {
        width: u32,
        height: u32,
    },
    DamagedImage,
    /// Asked to format or draw a value that is not all loaded.
    Cut,
}

/// What line 2 of the panel says, in parts; the UI puts them into words.
#[derive(Clone, PartialEq)]
pub struct Told {
    pub shown: Shown,
    /// JSON or XML with a line per member or element.
    pub formatted: bool,
    pub steps: Vec<Step>,
    pub is_binary_text: bool,
    pub issue: Option<Issue>,
    /// Marks `�` standing for bytes that are not UTF-8.
    pub invalid_marks: usize,
    /// The file type of what is shown, when it has one.
    pub file: Option<FileType>,
    /// Sixteen bytes written as a UUID.
    pub uuid: Option<String>,
}

#[derive(Clone)]
pub struct Presented {
    pub body: Body,
    pub told: Told,
    /// The bytes the steps made of the stored value, which Save writes instead of it.
    pub decoded: Option<Arc<[u8]>>,
}

// @NOTE: values are never logged, so only sizes and kinds are printed.
impl std::fmt::Debug for Presented {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (kind, size) = match &self.body {
            Body::Null => ("Null", 0),
            Body::Empty => ("Empty", 0),
            Body::Text(words) => ("Text", words.whole.len()),
            Body::Hex(bytes) => ("Hex", bytes.len()),
            Body::Image(picture) => ("Image", picture.pixels.len()),
            Body::Failed => ("Failed", 0),
        };
        formatter
            .debug_struct("Presented")
            .field("body", &kind)
            .field("bytes", &size)
            .field("shown", &self.told.shown)
            .field("steps", &self.told.steps)
            .field("issue", &self.told.issue)
            .finish()
    }
}

impl Told {
    fn of(shown: Shown) -> Self {
        Self {
            shown,
            formatted: false,
            steps: Vec::new(),
            is_binary_text: false,
            issue: None,
            invalid_marks: 0,
            file: None,
            uuid: None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Rules {
    pub limits: Limits,
    pub picture: PictureLimits,
}

pub fn present(ask: Ask, rules: &Rules, stop: Stop) -> Presented {
    let presented = catch_unwind(AssertUnwindSafe(|| {
        Presenter { ask, rules, stop }.present()
    }));
    presented.unwrap_or_else(|_| Presented {
        body: Body::Failed,
        told: Told::of(Shown::Binary),
        decoded: None,
    })
}

struct Presenter<'a, 's> {
    ask: Ask<'a>,
    rules: &'a Rules,
    stop: Stop<'s>,
}

impl Presenter<'_, '_> {
    fn present(&self) -> Presented {
        if matches!(self.ask.value, Value::Null) {
            return bare(Body::Null, Shown::Null);
        }
        if self.ask.stored {
            return self.stored();
        }
        let cell = Cell {
            value: self.ask.value,
            type_name: self.ask.type_name,
            is_cut: self.ask.is_cut,
        };
        let found = match self.ask.view {
            ViewAs::Base64 => detect::decode_base64(cell, &self.rules.limits, self.stop),
            _ => detect::detect(cell, &self.rules.limits, self.stop),
        };
        let mut told = Told::of(found.shown);
        told.steps = found.steps.clone();
        told.is_binary_text = found.is_binary_text;
        told.issue = found.problem.and_then(issue_of);
        told.file = FileType::of(&found.bytes);
        let body = self.body(&found, &mut told);
        let decoded = (!found.steps.is_empty()).then(|| Arc::from(found.bytes.as_ref()));
        Presented {
            body,
            told,
            decoded,
        }
    }

    fn body(&self, found: &Found, told: &mut Told) -> Body {
        let asked = match self.ask.view {
            ViewAs::Auto | ViewAs::Base64 => None,
            view => Some(view),
        };
        if found.shown == Shown::Empty {
            return Body::Empty;
        }
        if self.ask.is_cut && matches!(asked, Some(ViewAs::Json | ViewAs::Xml | ViewAs::Image)) {
            told.issue = Some(Issue::Cut);
            return self.as_it_comes(found, told);
        }
        match asked {
            Some(ViewAs::Text) => self.text(&found.bytes, Language::Plain, told),
            Some(ViewAs::Json) => self.json(&found.bytes, told),
            Some(ViewAs::Xml) => self.xml(&found.bytes, told),
            Some(ViewAs::Hex) => self.hex(&found.bytes, told),
            Some(ViewAs::Image) => match told.file.filter(|file| file.is_image()) {
                Some(file) => self.image(&found.bytes, file, told),
                None => {
                    told.issue = Some(Issue::NotImage);
                    self.as_it_comes(found, told)
                }
            },
            _ => self.automatic(found, told),
        }
    }

    fn automatic(&self, found: &Found, told: &mut Told) -> Body {
        match found.shown {
            Shown::Null => Body::Null,
            Shown::Empty => Body::Empty,
            Shown::Plain | Shown::Text => self.text(&found.bytes, Language::Plain, told),
            Shown::Json => self.json(&found.bytes, told),
            Shown::Xml => self.xml(&found.bytes, told),
            Shown::Html => self.text(&found.bytes, Language::Markup, told),
            Shown::Image(file) => self.image(&found.bytes, file, told),
            Shown::File(_) | Shown::Binary => self.hex(&found.bytes, told),
        }
    }

    /// Text when it reads as text, else hex: what a refused choice falls back to.
    fn as_it_comes(&self, found: &Found, told: &mut Told) -> Body {
        let is_bytes = matches!(
            found.shown,
            Shown::Binary | Shown::File(_) | Shown::Image(_)
        );
        if is_bytes || found.text().is_none() {
            return self.hex(&found.bytes, told);
        }
        self.text(&found.bytes, Language::Plain, told)
    }

    fn stored(&self) -> Presented {
        let shown = match self.ask.value {
            Value::Bytes(bytes) => {
                let mut told = Told::of(Shown::Binary);
                let body = self.hex(bytes, &mut told);
                return Presented {
                    body,
                    told,
                    decoded: None,
                };
            }
            _ => Shown::Text,
        };
        let text = stored_text(self.ask.value);
        let told = Told::of(shown);
        if text.is_empty() {
            return bare(Body::Empty, Shown::Empty);
        }
        let body = self.words(text.into(), self.color_of(self.ask.value));
        Presented {
            body,
            told,
            decoded: None,
        }
    }

    fn color_of(&self, value: &Value) -> Language {
        match value {
            Value::Json(_) if !self.ask.is_cut => Language::Json,
            _ => Language::Plain,
        }
    }

    fn text(&self, bytes: &[u8], language: Language, told: &mut Told) -> Body {
        let (text, marks) = detect::lossy_text(bytes);
        told.invalid_marks = marks;
        if !matches!(told.shown, Shown::Plain | Shown::Html) {
            told.shown = Shown::Text;
        }
        self.words(text.as_ref().into(), language)
    }

    fn json(&self, bytes: &[u8], told: &mut Told) -> Body {
        let Ok(text) = std::str::from_utf8(bytes) else {
            told.issue = Some(Issue::NotJson(Position { line: 1, column: 1 }));
            return self.hex(bytes, told);
        };
        match json::lay_out(text, &self.rules.limits, self.stop) {
            Ok(formatted) => {
                told.shown = Shown::Json;
                told.formatted = true;
                self.words(formatted.into(), Language::Json)
            }
            Err(error) => self.refused(bytes, error, Issue::NotJson, told),
        }
    }

    fn xml(&self, bytes: &[u8], told: &mut Told) -> Body {
        let Ok(text) = std::str::from_utf8(bytes) else {
            told.issue = Some(Issue::NotXml(Position { line: 1, column: 1 }));
            return self.hex(bytes, told);
        };
        match xml::lay_out(text, &self.rules.limits, self.stop) {
            Ok(formatted) => {
                told.shown = Shown::Xml;
                told.formatted = true;
                self.words(formatted.into(), Language::Markup)
            }
            Err(error) => self.refused(bytes, error, Issue::NotXml, told),
        }
    }

    /// The stored text above which line 2 says why it is not laid out.
    fn refused(
        &self,
        bytes: &[u8],
        error: LayoutError,
        not_that: fn(Position) -> Issue,
        told: &mut Told,
    ) -> Body {
        let issue = match error {
            LayoutError::NotWellFormed(position) => not_that(position),
            LayoutError::TooDeep => Issue::TooDeep,
            LayoutError::TooLarge => Issue::TooLarge,
            LayoutError::Changed | LayoutError::Stopped => Issue::Changed,
        };
        let body = self.text(bytes, Language::Plain, told);
        told.issue = Some(issue);
        body
    }

    fn hex(&self, bytes: &[u8], told: &mut Told) -> Body {
        told.uuid = super::hex::uuid_text(bytes);
        if !matches!(told.shown, Shown::File(_)) {
            told.shown = Shown::Binary;
        }
        Body::Hex(Arc::from(bytes))
    }

    fn image(&self, bytes: &[u8], file: FileType, told: &mut Told) -> Body {
        match picture::decode(bytes, file, &self.rules.picture) {
            Ok(picture) => {
                told.shown = Shown::Image(file);
                Body::Image(Arc::new(picture))
            }
            Err(error) => {
                told.issue = Some(match error {
                    PictureError::TooLarge { width, height } => {
                        Issue::ImageTooLarge { width, height }
                    }
                    PictureError::Damaged => Issue::DamagedImage,
                });
                told.shown = Shown::File(file);
                self.hex(bytes, told)
            }
        }
    }

    fn words(&self, whole: Arc<str>, language: Language) -> Body {
        let cut = rows::cut(&whole, self.ask.wrap_columns, &self.rules.limits);
        let shown: Arc<str> = if cut.is_cut {
            whole[..cut.shown_bytes].into()
        } else {
            whole.clone()
        };
        let language = self.colored(&shown, language);
        Body::Text(Words {
            shown,
            whole,
            language,
            cut_at_rows: cut.is_cut.then_some(cut.rows),
        })
    }

    // @NOTE: the library parses and folds by recursion, so deep text gets no grammar.
    fn colored(&self, text: &str, language: Language) -> Language {
        let depth = match language {
            Language::Plain => return Language::Plain,
            Language::Json => json::depth(text),
            Language::Markup => xml::depth(text),
        };
        if depth > self.rules.limits.nesting_levels {
            Language::Plain
        } else {
            language
        }
    }
}

fn bare(body: Body, shown: Shown) -> Presented {
    Presented {
        body,
        told: Told::of(shown),
        decoded: None,
    }
}

fn issue_of(problem: Problem) -> Option<Issue> {
    match problem {
        // @NOTE: the panel says how much is loaded, which says it better.
        Problem::Cut | Problem::Stopped => None,
        Problem::TooLarge => Some(Issue::TooLarge),
        Problem::NotBase64 => Some(Issue::NotBase64),
    }
}

/// The stored value as text; only for values that are not bytes.
pub fn stored_text(value: &Value) -> String {
    dbased_commands::stored_bytes(value)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Rules {
        Rules {
            limits: Limits::default(),
            picture: PictureLimits::default(),
        }
    }

    fn ask(value: &Value, view: ViewAs) -> Ask<'_> {
        Ask {
            value,
            type_name: "text",
            is_cut: false,
            view,
            stored: false,
            wrap_columns: 80,
        }
    }

    fn shown(ask: Ask) -> Presented {
        present(ask, &rules(), &|| false)
    }

    fn words(presented: &Presented) -> &Words {
        match &presented.body {
            Body::Text(words) => words,
            _ => panic!("not text: {presented:?}"),
        }
    }

    #[test]
    fn json_is_laid_out_and_stored_is_exact() {
        let value = Value::Text(r#"{"a":1.0}"#.to_string());

        let formatted = shown(ask(&value, ViewAs::Auto));
        assert!(formatted.told.formatted);
        assert_eq!(&*words(&formatted).whole, "{\n  \"a\": 1.0\n}");

        let stored = shown(Ask {
            stored: true,
            ..ask(&value, ViewAs::Auto)
        });
        assert_eq!(&*words(&stored).whole, r#"{"a":1.0}"#);
    }

    #[test]
    fn a_refused_choice_says_why_and_keeps_the_stored_text() {
        let value = Value::Text("{\"a\":1,}".to_string());

        let presented = shown(ask(&value, ViewAs::Json));

        assert!(matches!(presented.told.issue, Some(Issue::NotJson(_))));
        assert_eq!(&*words(&presented).whole, "{\"a\":1,}");
    }

    #[test]
    fn a_cut_value_is_never_formatted() {
        let value = Value::Text("{\"a\":1}".to_string());

        let presented = shown(Ask {
            is_cut: true,
            ..ask(&value, ViewAs::Json)
        });

        assert_eq!(presented.told.issue, Some(Issue::Cut));
        assert!(!presented.told.formatted);
    }

    #[test]
    fn invalid_utf8_as_text_is_marked_and_counted() {
        let value = Value::Bytes(vec![b'a', 0xff, b'b']);

        let presented = shown(ask(&value, ViewAs::Text));

        assert_eq!(presented.told.invalid_marks, 1);
    }

    #[test]
    fn printing_never_shows_the_value() {
        let value = Value::Text("secret".to_string());

        let printed = format!("{:?}", shown(ask(&value, ViewAs::Auto)));

        assert!(!printed.contains("secret"));
    }
}
