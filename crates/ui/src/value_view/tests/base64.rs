use super::super::Limits;
use super::super::base64::{DecodeError, data_url, decode, is_candidate};
use super::samples::{Random, encode_base64};
use super::{limits, never};

fn decoded(text: &str) -> Result<Vec<u8>, DecodeError> {
    decode(text, &limits(), &never)
}

#[test]
fn decodes_both_alphabets_and_line_breaks() {
    let table: [(&str, &[u8]); 7] = [
        ("Zg==", b"f"),
        ("Zm8=", b"fo"),
        ("Zm9v", b"foo"),
        ("Zg", b"f"),
        ("Zm9v\r\nYmFy\n", b"foobar"),
        ("+/8=", b"\xfb\xff"),
        ("-_8", b"\xfb\xff"),
    ];
    for (text, expected) in table {
        assert_eq!(decoded(text).as_deref(), Ok(expected), "{text}");
    }
}

#[test]
fn refuses_what_is_not_base64() {
    for text in [
        "", "Z", "Zm9vY", "Zg=", "Zg===", "Zm=v", "+-AA", "Zm 9v", "Zm9v!", "é",
    ] {
        assert_eq!(decoded(text), Err(DecodeError::NotBase64), "{text:?}");
    }
}

#[test]
fn round_trips_generated_bytes() {
    let mut random = Random::new(1);
    for length in 1..300 {
        let bytes = random.bytes(length);
        assert_eq!(decoded(&encode_base64(&bytes)), Ok(bytes));
    }
}

#[test]
fn only_long_regular_text_is_tried_unasked() {
    let long = encode_base64(&[7; 48]);
    assert!(is_candidate(&long, &limits()));
    assert!(!is_candidate(&long[..60], &limits()));
    assert!(!is_candidate(&(long + "AA"), &limits()));
}

#[test]
fn takes_a_data_url_apart() {
    let table: [(&str, bool, &[u8]); 4] = [
        ("data:text/plain,a%20b%zz%", false, b"a b%zz%"),
        ("DATA:;BASE64,Zm9v", true, b"foo"),
        ("data:,", false, b""),
        ("data:image/svg+xml;utf8,<a b='1'/>", false, b"<a b='1'/>"),
    ];
    for (text, is_base64, expected) in table {
        let url = data_url(text, &limits()).unwrap();
        assert_eq!(url.is_base64, is_base64, "{text}");
        assert_eq!(url.decode(&limits(), &never).as_deref(), Ok(expected));
    }
    for text in [
        "data",
        "data:no comma",
        "date: 1, 2",
        "data:a\n,b",
        "dáta:,",
    ] {
        assert!(data_url(text, &limits()).is_none(), "{text:?}");
    }
}

#[test]
fn stops_at_the_output_limit_and_when_asked() {
    let small = Limits {
        output_bytes: 2,
        ..limits()
    };
    assert_eq!(decode("Zm9v", &small, &never), Err(DecodeError::TooLarge));
    let url = data_url("data:,abc", &small).unwrap();
    assert_eq!(url.decode(&small, &never), Err(DecodeError::TooLarge));
    assert_eq!(
        decode("Zm9v", &limits(), &|| true),
        Err(DecodeError::Stopped)
    );
}
