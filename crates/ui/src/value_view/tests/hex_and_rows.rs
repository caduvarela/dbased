use super::super::Limits;
use super::super::hex::{row, row_count, uuid_text};
use super::super::rows::cut;
use super::limits;

#[test]
fn writes_hex_rows() {
    let bytes: Vec<u8> = (b'A'..=b'P').chain([0, 0xff, b' ']).collect();
    assert_eq!(row_count(bytes.len(), 16), 2);
    let first = row(&bytes, 0, 16).unwrap();
    assert_eq!(first.offset, "00000000");
    assert_eq!(first.hex, "41 42 43 44 45 46 47 48 49 4a 4b 4c 4d 4e 4f 50");
    assert_eq!(first.ascii, "ABCDEFGHIJKLMNOP");
    let second = row(&bytes, 1, 16).unwrap();
    assert_eq!(second.offset, "00000010");
    assert_eq!(second.hex, "00 ff 20");
    assert_eq!(second.ascii, ".. ");
    assert!(row(&bytes, 2, 16).is_none());
    assert!(row(&bytes, usize::MAX, 16).is_none());
    assert!(row(&[], 0, 16).is_none());
    assert_eq!(row_count(3, 0), 3);
}

#[test]
fn writes_sixteen_bytes_as_a_uuid() {
    let bytes: Vec<u8> = (0..16).collect();
    assert_eq!(
        uuid_text(&bytes).as_deref(),
        Some("00010203-0405-0607-0809-0a0b0c0d0e0f")
    );
    assert_eq!(uuid_text(&bytes[1..]), None);
}

#[test]
fn cuts_at_the_row_limit_with_wraps_counted() {
    let two_rows = Limits {
        screen_rows: 2,
        ..limits()
    };
    // Text, wrap width, what is shown, rows, cut.
    let table = [
        ("", 10, "", 0, false),
        ("a\nb", 10, "a\nb", 2, false),
        ("a\nb\n", 10, "a\nb\n", 2, false),
        ("a\nb\nc", 10, "a\nb\n", 2, true),
        ("abcdef", 3, "abcdef", 2, false),
        ("abcdefg", 3, "abcdef", 2, true),
        ("éééé", 2, "éééé", 2, false),
        ("ééééé", 2, "éééé", 2, true),
        ("\t\t\t", 4, "\t\t", 2, true),
        ("abc", 0, "ab", 2, true),
    ];
    for (text, width, shown, rows, is_cut) in table {
        let found = cut(text, width, &two_rows);
        assert_eq!(&text[..found.shown_bytes], shown, "{text:?}");
        assert_eq!((found.rows, found.is_cut), (rows, is_cut), "{text:?}");
    }
}
