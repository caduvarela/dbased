//! Properties over generated input, and large inputs with loose time bounds.

use std::time::{Duration, Instant};

use dbased_commands::Value;

use super::super::detect::{Cell, decode_base64, detect, lossy_text};
use super::super::{Limits, hex, json, rows, xml};
use super::samples::{PNG, Random, encode_base64, gzip, zlib};
use super::{limits, never};

fn space(random: &mut Random) -> &'static str {
    random.pick(&["", "", " ", "\n", "\t ", "\r\n"])
}

fn json_value(random: &mut Random, depth: usize, out: &mut String) {
    out.push_str(space(random));
    let choice = random.below(if depth < 6 { 8 } else { 6 });
    match choice {
        0 => out.push_str(random.pick(&["null", "true", "false"])),
        1 => {
            out.push_str(random.pick(&["0", "-0.0", "1.50e+10", "123456789012345678901", "1E999"]))
        }
        2..=5 => out.push_str(random.pick(&[
            "\"\"",
            "\"a b\"",
            "\"{[,:]}\"",
            "\"\\ud800\"",
            "\"\\\"\\\\\"",
            "\"é😀\"",
        ])),
        _ => {
            let object = choice == 6;
            out.push(if object { '{' } else { '[' });
            for index in 0..random.below(4) {
                if index > 0 {
                    out.push(',');
                }
                if object {
                    out.push_str(space(random));
                    out.push_str(random.pick(&["\"a\"", "\"a\"", "\"b c\""]));
                    out.push_str(space(random));
                    out.push(':');
                }
                json_value(random, depth + 1, out);
            }
            out.push_str(space(random));
            out.push(if object { '}' } else { ']' });
        }
    }
    out.push_str(space(random));
}

fn xml_element(random: &mut Random, depth: usize, out: &mut String) {
    let name = random.pick(&["a", "b:c", "é"]);
    out.push('<');
    out.push_str(name);
    out.push_str(random.pick(&["", "", " x=\"1 >\"", " xml:space=\"preserve\""]));
    out.push('>');
    for _ in 0..random.below(4) {
        match random.below(7) {
            0 => out.push_str(random.pick(&["text", " ", "\n  ", "&amp;", " two words "])),
            1 => out.push_str("<!-- note -->"),
            2 => out.push_str(random.pick(&["<![CDATA[ <x> ]]>", "<?run it?>", "<e/>"])),
            _ if depth < 5 => xml_element(random, depth + 1, out),
            _ => out.push_str("<e/>"),
        }
        out.push_str(random.pick(&["", " ", "\n"]));
    }
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

fn without_json_space(text: &str) -> String {
    let (mut kept, mut in_string, mut escaped) = (String::new(), false, false);
    for character in text.chars() {
        if !in_string && matches!(character, ' ' | '\t' | '\r' | '\n') {
            continue;
        }
        if in_string {
            in_string = escaped || character != '"';
            escaped = !escaped && character == '\\';
        } else {
            in_string = character == '"';
        }
        kept.push(character);
    }
    kept
}

#[test]
fn laying_out_json_changes_only_the_space_between_tokens() {
    let mut random = Random::new(2);
    for _ in 0..2_000 {
        let mut text = String::new();
        json_value(&mut random, 0, &mut text);
        let output = json::lay_out(&text, &limits(), &never).unwrap();
        assert_eq!(
            without_json_space(&output),
            without_json_space(&text),
            "{text}"
        );
        let again = json::lay_out(&output, &limits(), &never).unwrap();
        assert_eq!(again, output);
    }
}

#[test]
fn laying_out_xml_is_stable_and_keeps_the_text() {
    let mut random = Random::new(3);
    let only_text = |text: &str| -> String {
        text.chars()
            .filter(|character| !character.is_whitespace())
            .collect()
    };
    for _ in 0..2_000 {
        let mut text = String::new();
        xml_element(&mut random, 0, &mut text);
        let output = xml::lay_out(&text, &limits(), &never).unwrap();
        assert_eq!(only_text(&output), only_text(&text), "{text}");
        assert_eq!(
            xml::lay_out(&output, &limits(), &never).unwrap(),
            output,
            "{text}"
        );
    }
}

/// Runs everything on the bytes, as bytes and as text; only a panic can fail it.
fn take_everything(bytes: &[u8]) {
    let small = Limits {
        output_bytes: 4096,
        screen_rows: 3,
        base64_min_chars: 4,
        stop_check_bytes: 7,
        ..limits()
    };
    let (text, _) = lossy_text(bytes);
    let values = [Value::Bytes(bytes.to_vec()), Value::Text(text.to_string())];
    for value in &values {
        for type_name in ["text", "xml"] {
            let cell = Cell {
                value,
                type_name,
                is_cut: false,
            };
            detect(cell, &small, &never);
            decode_base64(cell, &small, &never);
        }
    }
    let _ = json::lay_out(&text, &small, &never);
    let _ = xml::lay_out(&text, &small, &never);
    json::depth(&text);
    xml::depth(&text);
    rows::cut(&text, 5, &small);
    hex::row(bytes, 0, 16);
}

fn samples() -> Vec<Vec<u8>> {
    let json = "{\"a\":[1.5e3,\"\\u0041é\",true,null,{}]}";
    let markup = concat!(
        "<?xml version=\"1.0\"?><!DOCTYPE r [<!ENTITY a \"b\">]><r a='&a;'>",
        "<!-- c --><![CDATA[d]]><é/> t </r>"
    );
    vec![
        json.into(),
        markup.into(),
        "<!doctype html><br><p>".into(),
        encode_base64(json.as_bytes()).into(),
        format!("data:a/b;base64,{}", encode_base64(PNG)).into(),
        "data:,%41%4".into(),
        gzip(json.as_bytes()),
        zlib(markup.as_bytes()),
        encode_base64(&gzip(PNG)).into(),
        PNG.into(),
        b"RIFF\0\0\0\0WEBPVP8 ".into(),
    ]
}

#[test]
fn every_prefix_and_a_changed_byte_of_every_sample_is_safe() {
    let mut random = Random::new(4);
    for sample in samples() {
        for length in 0..=sample.len() {
            take_everything(&sample[..length]);
            take_everything(&sample[length..]);
        }
        for _ in 0..300 {
            let mut changed = sample.clone();
            let at = random.below(changed.len());
            changed[at] = random.below(256) as u8;
            take_everything(&changed);
        }
    }
}

#[test]
fn random_bytes_and_markup_soup_are_safe() {
    let pieces = [
        "<",
        ">",
        "/",
        "!",
        "-",
        "?",
        "[",
        "]",
        "{",
        "}",
        "\"",
        "'",
        ":",
        ",",
        "=",
        "&",
        ";",
        "a",
        "1",
        " ",
        "é",
        "\\",
        "%",
        "data:",
        "<!DOCTYPE",
        "<![CDATA[",
        "<!--",
        "\n",
    ];
    let mut random = Random::new(5);
    for _ in 0..3_000 {
        let length = random.below(200);
        take_everything(&random.bytes(length));
        let soup: String = (0..length).map(|_| random.pick(&pieces)).collect();
        take_everything(soup.as_bytes());
    }
}

// @NOTE: loose on purpose, for slow and busy machines in debug; a quadratic pass over
// these sizes takes far longer.
const LOOSE: Duration = Duration::from_secs(60);

#[test]
fn large_and_hostile_inputs_take_linear_time() {
    const SIZE: usize = 4 * 1024 * 1024;
    let started = Instant::now();
    let hostile = [
        "[".repeat(SIZE),
        "<a>".repeat(SIZE / 3),
        "<a ".repeat(SIZE / 3),
        "<!--".repeat(SIZE / 4),
        "<!DOCTYPE [\"".repeat(SIZE / 12),
        format!("<!DOCTYPE a {}", "[".repeat(SIZE)),
        format!("<a>{}</a>", "&".repeat(SIZE)),
        format!("<a>{}</a>", "&a".repeat(SIZE / 2)),
        format!("\"{}", "\\".repeat(SIZE)),
        format!("data:{}", ";".repeat(SIZE)),
        "A".repeat(SIZE),
        "\n".repeat(SIZE),
    ];
    for text in hostile {
        take_everything(text.as_bytes());
    }
    let elapsed = started.elapsed();
    assert!(elapsed < LOOSE, "{elapsed:?}");
}
