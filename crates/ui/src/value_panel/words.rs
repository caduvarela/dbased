//! Line 2 of the panel: what is on screen and every step taken (docs/PROJECT.md 23.2).

use dbased_commands::LimitKey;

use crate::{
    state::{format_bytes, format_count},
    value_view::{
        detect::{FileType, Shown, Step},
        present::{Body, Issue, Presented, ViewAs},
    },
};

fn word(key: &'static str) -> String {
    crate::i18n::text(key).to_string()
}

/// What is loaded of a value longer than the panel loads.
pub struct Partly {
    pub loaded: u64,
    pub total: u64,
}

pub fn description(presented: &Presented, stored: bool, partly: Option<&Partly>) -> String {
    let told = &presented.told;
    let mut parts = Vec::new();
    match &presented.body {
        Body::Null => parts.push("NULL".to_string()),
        Body::Empty => parts.push(word("value.empty")),
        Body::Failed => parts.push(word("value.cannot_be_shown")),
        Body::Image(picture) => {
            if let Shown::Image(file) = told.shown {
                let (width, height) = (picture.width, picture.height);
                parts.push(tr!(
                    "value.image_of",
                    name = file_name(file),
                    width = format_count(u64::from(width)),
                    height = format_count(u64::from(height))
                ));
            }
            if picture.is_reduced() {
                parts.push(word("value.shown_reduced"));
            }
            if picture.is_animated {
                parts.push(word("value.first_frame"));
            }
        }
        Body::Hex(bytes) => match told.file {
            Some(file) => {
                let key = if matches!(file, FileType::Pdf) {
                    "value.document_as_hex"
                } else {
                    "value.file_as_hex"
                };
                parts.push(tr!(key, name = file_name(file)));
            }
            None => {
                parts.push(word("value.hex"));
                // @NOTE: a part says both sizes further on.
                if partly.is_none() {
                    parts.push(format_bytes(bytes.len() as u64));
                }
            }
        },
        Body::Text(_) => {
            let shown = match told.shown {
                Shown::Json if told.formatted => "value.json_formatted",
                Shown::Json => "value.json",
                Shown::Xml if told.formatted => "value.xml_formatted",
                Shown::Xml => "value.xml",
                Shown::Html => "value.html",
                Shown::Plain | Shown::Text if told.is_binary_text => "value.binary_text",
                _ if stored => "value.text_stored",
                _ => "value.text",
            };
            parts.push(word(shown));
        }
    }
    parts.extend(told.steps.iter().map(|step| step_text(*step)));
    if told.json_level > 0 {
        parts.push(tr!("value.json_levels", level = told.json_level));
    }
    if let Some(partly) = partly {
        parts.push(tr!(
            "value.first_loaded",
            total = format_bytes(partly.total),
            loaded = format_bytes(partly.loaded)
        ));
    }
    if let Body::Text(words) = &presented.body
        && let Some(rows) = words.cut_at_rows
    {
        parts.push(tr!("value.first_lines", count = format_count(rows as u64)));
    }
    if told.invalid_marks > 0 {
        let count = format_count(told.invalid_marks as u64);
        parts.push(tr!("value.invalid_marks", count = count));
    }
    parts.join(", ")
}

fn step_text(step: Step) -> String {
    word(match step {
        Step::Base64 => "value.from_base64",
        Step::DataUrl => "value.from_data_url",
        Step::Gzip => "value.from_gzip",
        Step::Zlib => "value.from_zlib",
    })
}

/// Names that are the same in every language.
pub fn file_name(file: FileType) -> &'static str {
    match file {
        FileType::Png => "PNG",
        FileType::Jpeg => "JPEG",
        FileType::Gif => "GIF",
        FileType::Webp => "WebP",
        FileType::Bmp => "BMP",
        FileType::Gzip => "gzip",
        FileType::Zlib => "zlib",
        FileType::Pdf => "PDF",
        FileType::Tiff => "TIFF",
        FileType::Zip => "ZIP/Office",
        FileType::OfficeLegacy => "Office",
        FileType::SevenZip => "7-Zip",
        FileType::Rar => "RAR",
        FileType::Xz => "XZ",
        FileType::Zstd => "Zstandard",
        FileType::Bzip2 => "bzip2",
        FileType::Mp3 => "MP3",
        FileType::Flac => "FLAC",
        FileType::Ogg => "Ogg",
        FileType::Wav => "WAV",
        FileType::Mp4 => "MP4",
        FileType::Avi => "AVI",
        FileType::Matroska => "Matroska",
        FileType::Sqlite => "SQLite",
        FileType::WindowsProgram => "EXE",
        FileType::Elf => "ELF",
        FileType::MachO => "Mach-O",
        FileType::JavaClass => "CLASS",
        FileType::Wasm => "WebAssembly",
    }
}

/// Why the value is not shown the way asked, with the limit in force where one is.
pub fn issue_text(issue: Issue, limit: impl Fn(LimitKey) -> u64) -> String {
    match issue {
        Issue::NotJson(position) => tr!(
            "value.not_json",
            line = position.line,
            column = position.column
        ),
        Issue::NotXml(position) => tr!(
            "value.not_xml",
            line = position.line,
            column = position.column
        ),
        Issue::TooDeep => word("value.too_deep"),
        Issue::TooLarge => tr!(
            "value.too_large",
            limit = format_count(limit(LimitKey::ViewerFormatMb))
        ),
        Issue::Changed => word("value.not_laid_out"),
        Issue::NotBase64 => word("value.not_base64"),
        Issue::NotImage => word("value.not_image"),
        Issue::ImageTooLarge { width, height } => tr!(
            "value.image_too_large",
            width = format_count(u64::from(width)),
            height = format_count(u64::from(height))
        ),
        Issue::DamagedImage => word("value.damaged_image"),
        Issue::Cut => word("value.not_all_loaded"),
    }
}

pub fn view_name(view: ViewAs) -> String {
    word(match view {
        ViewAs::Auto => "value.view.auto",
        ViewAs::Text => "value.view.text",
        ViewAs::Json => "value.view.json",
        ViewAs::Xml => "value.view.xml",
        ViewAs::Image => "value.view.image",
        ViewAs::Hex => "value.view.hex",
        ViewAs::Base64 => "value.view.base64",
    })
}
