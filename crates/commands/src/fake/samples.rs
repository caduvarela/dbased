//! The rows of `public.samples` (docs/PROJECT.md 23.8): one value per case of 23.3, so that
//! the viewer has each of them to show.

use crate::Value;

pub(super) const ROWS: u64 = 16;
/// The row whose `data` is larger than what the viewer loads by itself.
pub const LARGE_ROW: u64 = 15;
pub const LARGE_BYTES: usize = 12 * 1024 * 1024;

const PNG: &[u8] = include_bytes!("samples/landscape.png");
const JPEG: &[u8] = include_bytes!("samples/landscape.jpg");
const PNG_BASE64: &str = include_str!("samples/landscape.png.base64");
const JPEG_URL: &str = include_str!("samples/landscape.jpg.url");

const PAYLOADS: [&str; 3] = [
    r#"{"user":{"id":9007199254740993,"name":"Ana Souza","roles":["admin","billing"],"active":true},"total":129.90,"items":[{"sku":"A-10","quantity":2},{"sku":"B-7","quantity":1}],"note":null}"#,
    r#"{"user":{"id":12,"name":"Bruno Lima","roles":[],"active":false},"total":0,"items":[]}"#,
    r#"[{"event":"login","at":"2026-12-01T09:14:02Z"},{"event":"logout","at":"2026-12-01T17:40:55Z"}]"#,
];

const DOCUMENTS: [&str; 2] = [
    r#"<?xml version="1.0" encoding="UTF-8"?><order id="41" currency="BRL"><customer><name>Ana Souza</name><city>Recife</city></customer><items><item sku="A-10" quantity="2"/><item sku="B-7" quantity="1"/></items><!-- paid --><note>Deliver <b>after</b> six</note></order>"#,
    r#"<settings><theme>dark</theme><language>pt-BR</language><recent/></settings>"#,
];

fn label(row: u64) -> &'static str {
    [
        "PNG",
        "JPEG",
        "turned JPEG",
        "animated GIF",
        "animated WebP",
        "BMP",
        "gzip",
        "PDF",
        "TIFF",
        "ZIP",
        "program",
        "UTF-8 bytes",
        "16 bytes",
        "other bytes",
        "zlib",
        "12 MB",
    ][row as usize % ROWS as usize]
}

fn text(row: u64) -> Value {
    let text = match row {
        0 => "Plain text, exactly as it is stored.".to_string(),
        1 => r#"{"a":9007199254740993,"a":1.0}"#.to_string(),
        2 => r#"[1,2,{"three":[]}]"#.to_string(),
        3 => DOCUMENTS[0].to_string(),
        4 => "<!doctype html><html><body><h1>Invoice</h1></body></html>".to_string(),
        5 => PNG_BASE64.trim_end().to_string(),
        6 => JPEG_URL.trim_end().to_string(),
        7 => "{1,2,3}".to_string(),
        8 => "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_string(),
        9 => "0b5c7a12-4d7e-4f7a-9a51-2f6f0c1d9e10".to_string(),
        10 => return Value::Null,
        11 => String::new(),
        12 => "first line\nsecond line\n\tthird, indented".to_string(),
        13 => "one very long line; ".repeat(2_000),
        14 => "a line of its own\n".repeat(8_000),
        _ => return Value::Null,
    };
    Value::Text(text)
}

fn bytes(row: u64) -> Value {
    let bytes: Vec<u8> = match row {
        0 => PNG.to_vec(),
        1 => JPEG.to_vec(),
        2 => include_bytes!("samples/turned.jpg").to_vec(),
        3 => include_bytes!("samples/animated.gif").to_vec(),
        4 => include_bytes!("samples/animated.webp").to_vec(),
        5 => include_bytes!("samples/landscape.bmp").to_vec(),
        6 => include_bytes!("samples/notes.txt.gz").to_vec(),
        7 => include_bytes!("samples/landscape.pdf").to_vec(),
        8 => include_bytes!("samples/landscape.tiff").to_vec(),
        9 => include_bytes!("samples/notes.zip").to_vec(),
        10 => [&b"MZ\x90\0\x03\0\0\0"[..], &[0; 120]].concat(),
        11 => "Olá, this text is in a binary column.\n"
            .as_bytes()
            .to_vec(),
        12 => (0x10..0x20).collect(),
        13 => (0..600u32).map(|index| (index * 37 % 251) as u8).collect(),
        // @NOTE: "zlib packed text", deflated.
        14 => vec![
            120, 218, 171, 202, 201, 76, 82, 40, 72, 76, 206, 78, 77, 81, 40, 73, 173, 40, 1, 0,
            51, 199, 6, 31,
        ],
        _ => (0..LARGE_BYTES).map(|index| (index % 253) as u8).collect(),
    };
    Value::Bytes(bytes)
}

/// Each about 2 KB, the size the frame times are measured with (docs/PROJECT.md 23.9).
fn payload(row: u64) -> String {
    let events = (0..24)
        .map(|hour| {
            format!(r#"{{"event":"visit","at":"2026-12-01T{hour:02}:14:02Z","page":{hour}}}"#)
        })
        .collect::<Vec<_>>()
        .join(",");
    let start = PAYLOADS[row as usize % PAYLOADS.len()];
    match start.strip_suffix('}') {
        Some(open) => format!(r#"{open},"visits":[{events}]}}"#),
        None => format!(r#"{}, {events}]"#, start.trim_end_matches(']')),
    }
}

pub(super) fn row(index: u64) -> Vec<Value> {
    let row = index % ROWS;
    vec![
        Value::Int(index as i64 + 1),
        Value::Text(label(row).to_string()),
        text(row),
        Value::Json(payload(row)),
        Value::Text(DOCUMENTS[row as usize % DOCUMENTS.len()].to_string()),
        bytes(row),
    ]
}
