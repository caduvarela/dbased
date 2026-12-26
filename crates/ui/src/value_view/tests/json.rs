use super::super::json::{check, depth, is_document, lay_out};
use super::super::{LayoutError, Limits, Position};
use super::{limits, never};

fn laid_out(text: &str) -> Result<String, LayoutError> {
    lay_out(text, &limits(), &never)
}

#[test]
fn lays_out_without_touching_the_tokens() {
    let table = [
        (r#"{}"#, "{}"),
        (" [ ] ", "[]"),
        (r#"{"a":1}"#, "{\n  \"a\": 1\n}"),
        (
            r#"{"a":9007199254740993,"a":1.0}"#,
            "{\n  \"a\": 9007199254740993,\n  \"a\": 1.0\n}",
        ),
        (
            "[1E400,-0.0,\"\\ud800\",\"\\u0041\\/\",null]",
            "[\n  1E400,\n  -0.0,\n  \"\\ud800\",\n  \"\\u0041\\/\",\n  null\n]",
        ),
        (
            "{\r\n\t\"é {[,:\":{\"b\":[{},[]]}}",
            "{\n  \"é {[,:\": {\n    \"b\": [\n      {},\n      []\n    ]\n  }\n}",
        ),
        ("true", "true"),
    ];
    for (input, expected) in table {
        assert_eq!(laid_out(input).as_deref(), Ok(expected), "{input}");
    }
}

#[test]
fn says_where_a_text_stops_being_json() {
    let table = [
        ("", 1, 1),
        ("{", 1, 2),
        ("{\"a\":1,}", 1, 8),
        ("[1,]", 1, 4),
        ("[01]", 1, 3),
        ("[1.]", 1, 4),
        ("[+1]", 1, 2),
        ("[NaN]", 1, 2),
        ("[\"\\x\"]", 1, 3),
        ("[\"a\nb\"]", 1, 4),
        ("{'a':1}", 1, 2),
        ("[] []", 1, 4),
        ("{\n\"é\": tru}", 2, 6),
        ("[}", 1, 2),
    ];
    for (input, line, column) in table {
        let expected = LayoutError::NotWellFormed(Position { line, column });
        assert_eq!(laid_out(input), Err(expected), "{input:?}");
    }
}

#[test]
fn only_an_object_or_an_array_is_taken_from_text() {
    for text in ["{}", " [1] ", "\n{\"a\":[]}\n"] {
        assert!(is_document(text, &limits(), &never), "{text}");
    }
    for text in ["1", "\"a\"", "true", "{a}", "[1] x", "\u{feff}{}"] {
        assert!(!is_document(text, &limits(), &never), "{text}");
    }
}

#[test]
fn very_deep_nesting_is_checked_but_not_laid_out() {
    let text = "[".repeat(100_000) + &"]".repeat(100_000);
    assert_eq!(check(&text, &limits(), &never), Ok(()));
    assert_eq!(laid_out(&text), Err(LayoutError::TooDeep));
    assert_eq!(depth(&text), 100_000);

    let at_limit = "[".repeat(256) + &"]".repeat(256);
    assert!(laid_out(&at_limit).is_ok());
    let past_limit = "[".repeat(257) + &"]".repeat(257);
    assert_eq!(laid_out(&past_limit), Err(LayoutError::TooDeep));
}

#[test]
fn brackets_inside_strings_open_no_level() {
    assert_eq!(depth(r#"["[[[[", "\"{{{"]"#), 1);
}

#[test]
fn stops_at_the_output_limit_and_when_asked() {
    let small = Limits {
        output_bytes: 16,
        ..limits()
    };
    let text = "[1,2,3,4,5,6,7,8]";
    assert_eq!(lay_out(text, &small, &never), Err(LayoutError::TooLarge));
    assert_eq!(
        lay_out(text, &limits(), &|| true),
        Err(LayoutError::Stopped)
    );
}
