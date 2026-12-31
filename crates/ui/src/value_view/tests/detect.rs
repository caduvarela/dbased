use dbased_commands::Value;

use super::super::Limits;
use super::super::detect::{Cell, FileType, Found, Problem, Shown, Step};
use super::super::detect::{decode_base64, detect, lossy_text};
use super::samples::{PNG, encode_base64, gzip, zlib};
use super::{limits, never};

fn cell<'a>(value: &'a Value, type_name: &'a str) -> Cell<'a> {
    Cell {
        value,
        type_name,
        is_cut: false,
    }
}

fn found<'a>(value: &'a Value, type_name: &'a str) -> Found<'a> {
    detect(cell(value, type_name), &limits(), &never)
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

#[test]
fn the_type_decides_first() {
    let table = [
        (Value::Null, "text", Shown::Null),
        (text(""), "text", Shown::Empty),
        (Value::Bytes(Vec::new()), "bytea", Shown::Empty),
        (Value::Bool(true), "bool", Shown::Plain),
        (Value::Int(1_700_000_000), "int8", Shown::Plain),
        (Value::Float(1.5), "float8", Shown::Plain),
        (Value::Decimal("1.0".into()), "numeric", Shown::Plain),
        (
            Value::Timestamp("2026-01-01".into()),
            "timestamp",
            Shown::Plain,
        ),
        (Value::Uuid("x".into()), "uuid", Shown::Plain),
        (Value::Json("1".into()), "jsonb", Shown::Json),
        (text("not closed <"), "XML", Shown::Xml),
        (text("{}"), "text[]", Shown::Text),
        (text("{}"), "_int4", Shown::Text),
        (text("[1,2]"), "int4range", Shown::Text),
        (Value::Unknown("{}".into()), "datemultirange", Shown::Text),
    ];
    for (value, type_name, shown) in &table {
        assert_eq!(
            found(value, type_name).shown,
            *shown,
            "{value:?} {type_name}"
        );
    }
}

#[test]
fn text_is_recognised_by_content() {
    let table = [
        ("{\"a\":1}", Shown::Json),
        (" [1] ", Shown::Json),
        ("42", Shown::Text),
        ("{not json}", Shown::Text),
        ("<a><b/></a>", Shown::Xml),
        ("<?xml version=\"1.0\"?><a/>", Shown::Xml),
        ("<a>", Shown::Text),
        ("<!DOCTYPE HTML><p>", Shown::Html),
        ("  <html><body>", Shown::Html),
        ("<3", Shown::Text),
    ];
    for (input, shown) in table {
        assert_eq!(found(&text(input), "text").shown, shown, "{input}");
    }
}

#[test]
fn words_hashes_tokens_and_sql_are_not_base64() {
    let jwt = format!(
        "{}.{}.{}",
        encode_base64(b"{\"alg\":\"HS256\",\"typ\":\"JWT\"}"),
        encode_base64(b"{\"sub\":\"1234567890\",\"name\":\"John Doe\"}"),
        "SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c"
    );
    let table = [
        "internationalization",
        "Pneumonoultramicroscopicsilicovolcanoconiosisandalsoothersverylong",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "ThisIsAVeryLongCamelCaseIdentifierThatGoesOnAndOnWithoutAnyBreakAtAll1234",
        "d41d8cd98f00b204e9800998ecf8427e",
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        "da39a3ee5e6b4b0d3255bfef95601890afd80709da39a3ee5e6b4b0d3255bfef95601890afd80709",
        "550E8400E29B41D4A716446655440000550E8400E29B41D4A716446655440000",
        "550e8400-e29b-41d4-a716-446655440000",
        "550e8400-e29b-41d4-a716-446655440000-550e8400-e29b-41d4-a716-446655440000",
        "0000000000000000000000000000000000000000000000000000000000000000",
        "1234567890123456789012345678901234567890123456789012345678901234",
        "SELECT id, name FROM customers WHERE created_at > now() - interval '1 day'",
        "SELECT/**/id/**/FROM/**/customers/**/WHERE/**/id=1/**/ORDER/**/BY/**/id",
        "/usr/share/applications/defaults/list/of/very/long/path/names/here00",
        "$2b$12$R9h/cIPz0gi.URNNX3kh2OPST9/PgBkqquzi.Ss7KIUgO2t0jWMUW",
        &jwt,
    ];
    for input in table {
        let value = text(input);
        let found = found(&value, "text");
        assert_eq!(found.shown, Shown::Text, "{input}");
        assert_eq!(found.steps, [], "{input}");
        assert_eq!(found.problem, None, "{input}");
    }
}

#[test]
fn sure_base64_is_decoded_and_classified() {
    let sentence = "a sentence that is long enough to be taken for encoded text, twice over";
    let json = format!("{{\"note\":\"{sentence}\"}}");
    let picture = [PNG, &[0; 40]].concat();
    let table: [(Vec<u8>, Shown, &[Step]); 6] = [
        (sentence.into(), Shown::Text, &[Step::Base64]),
        (json.clone().into(), Shown::Json, &[Step::Base64]),
        (picture, Shown::Image(FileType::Png), &[Step::Base64]),
        (
            [b"%PDF-1.7\n", &[0; 60][..]].concat(),
            Shown::File(FileType::Pdf),
            &[Step::Base64],
        ),
        (
            gzip(json.as_bytes()),
            Shown::Json,
            &[Step::Base64, Step::Gzip],
        ),
        (
            zlib(json.as_bytes()),
            Shown::Json,
            &[Step::Base64, Step::Zlib],
        ),
    ];
    for (content, shown, steps) in table {
        let value = text(&encode_base64(&content));
        let found = found(&value, "text");
        assert_eq!((found.shown, found.steps.as_slice()), (shown, steps));
    }
}

#[test]
fn at_most_two_steps_are_taken() {
    let inner = encode_base64(&[PNG, &[0; 60]].concat());
    let value = text(&encode_base64(&gzip(inner.as_bytes())));
    let found = found(&value, "text");
    assert_eq!(found.steps, [Step::Base64, Step::Gzip]);
    assert_eq!(found.shown, Shown::Text);
    assert_eq!(found.text(), Some(inner.as_str()));

    let value = Value::Bytes(gzip(&gzip(&gzip(b"x"))));
    let found = detect(cell(&value, "bytea"), &limits(), &never);
    assert_eq!(found.steps, [Step::Gzip, Step::Gzip]);
    assert_eq!(found.shown, Shown::File(FileType::Gzip));
}

#[test]
fn data_urls_are_opened_by_content_not_media_type() {
    let value = text(&format!("data:text/plain;base64,{}", encode_base64(PNG)));
    let png = found(&value, "text");
    assert_eq!(png.shown, Shown::Image(FileType::Png));
    assert_eq!(png.steps, [Step::DataUrl]);

    let value = text("data:image/png,%7B%22a%22%3A1%7D");
    assert_eq!(found(&value, "text").shown, Shown::Json);

    let value = text("data:;base64,???");
    assert_eq!(found(&value, "text").problem, Some(Problem::NotBase64));
}

#[test]
fn bytes_are_recognised_by_their_start() {
    let riff = |kind: &[u8]| [b"RIFF\0\0\0\0", kind, &[0; 8]].concat();
    let bitmap = [
        b"BM".as_slice(),
        &[9, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0],
    ]
    .concat();
    let program = [b"MZ".as_slice(), &[0; 64]].concat();
    let table: [(Vec<u8>, Shown); 14] = [
        (PNG.into(), Shown::Image(FileType::Png)),
        (b"\xff\xd8\xff\xe0".into(), Shown::Image(FileType::Jpeg)),
        (b"GIF89a\x01\0".into(), Shown::Image(FileType::Gif)),
        (riff(b"WEBP"), Shown::Image(FileType::Webp)),
        (bitmap, Shown::Image(FileType::Bmp)),
        (b"%PDF-1.4".into(), Shown::File(FileType::Pdf)),
        (b"II*\0\x08\0".into(), Shown::File(FileType::Tiff)),
        (b"PK\x03\x04\x14\0".into(), Shown::File(FileType::Zip)),
        (riff(b"WAVE"), Shown::File(FileType::Wav)),
        (b"SQLite format 3\0".into(), Shown::File(FileType::Sqlite)),
        (program, Shown::File(FileType::WindowsProgram)),
        (b"BM is a text".into(), Shown::Text),
        (b"MZ is a text".into(), Shown::Text),
        (b"\x00\x01\x02".into(), Shown::Binary),
    ];
    for (bytes, shown) in table {
        let value = Value::Bytes(bytes);
        assert_eq!(found(&value, "bytea").shown, shown, "{value:?}");
    }
}

#[test]
fn text_in_a_binary_column_says_so() {
    let value = Value::Bytes(b"{\"a\":1}".to_vec());
    let json = found(&value, "bytea");
    assert_eq!(json.shown, Shown::Json);
    assert!(json.is_binary_text);
    let value = text("{}");
    assert!(!found(&value, "text").is_binary_text);
}

#[test]
fn packed_data_is_entered_only_when_it_unpacks_to_the_end() {
    let whole = gzip(b"hello");
    let value = Value::Bytes(whole.clone());
    assert_eq!(found(&value, "bytea").steps, [Step::Gzip]);

    let value = Value::Bytes(whole[..whole.len() - 3].to_vec());
    assert_eq!(found(&value, "bytea").shown, Shown::Binary);

    // A valid zlib header that is also the start of a text.
    let value = Value::Bytes(b"x^2 + y^2".to_vec());
    assert_eq!(found(&value, "bytea").shown, Shown::Text);
}

#[test]
fn a_bomb_keeps_the_stored_value() {
    let small = Limits {
        output_bytes: 1024,
        ..limits()
    };
    let value = Value::Bytes(gzip(&[0; 100_000]));
    let found = detect(cell(&value, "bytea"), &small, &never);
    assert_eq!(found.shown, Shown::File(FileType::Gzip));
    assert_eq!(found.problem, Some(Problem::TooLarge));
    assert_eq!(found.steps, []);
}

#[test]
fn a_cut_value_is_never_decoded_or_drawn() {
    let cut = |value| Cell {
        value,
        type_name: "text",
        is_cut: true,
    };
    let value = text("{\"a\":1}");
    let found = detect(cut(&value), &limits(), &never);
    assert_eq!(
        (found.shown, found.problem),
        (Shown::Text, Some(Problem::Cut))
    );
    let value = Value::Bytes(PNG.to_vec());
    let found = detect(cut(&value), &limits(), &never);
    assert_eq!(found.shown, Shown::Binary);
    let found = decode_base64(cut(&value), &limits(), &never);
    assert_eq!(found.problem, Some(Problem::Cut));
}

#[test]
fn the_menu_decodes_anything_that_can_be() {
    let value = text("Zm9v");
    let decoded = decode_base64(cell(&value, "text"), &limits(), &never);
    assert_eq!(decoded.text(), Some("foo"));
    assert_eq!(decoded.steps, [Step::Base64]);

    let value = text("not base64");
    let refused = decode_base64(cell(&value, "text"), &limits(), &never);
    assert_eq!(refused.problem, Some(Problem::NotBase64));
    assert_eq!(refused.text(), Some("not base64"));
}

#[test]
fn debug_output_holds_no_value() {
    let value = text("secret-password");
    let printed = format!("{:?}", found(&value, "text"));
    assert!(!printed.contains("secret"), "{printed}");
    assert!(!printed.contains("115, 101"), "{printed}");
}

#[test]
fn counts_the_marks_for_invalid_utf8() {
    assert_eq!(lossy_text(b"a\xffb\xfe"), ("a\u{fffd}b\u{fffd}".into(), 2));
    assert_eq!(lossy_text(b"plain").1, 0);
}

#[test]
fn says_when_it_was_stopped() {
    let value = text("{}");
    let found = detect(cell(&value, "text"), &limits(), &|| true);
    assert_eq!(found.problem, Some(Problem::Stopped));
}
