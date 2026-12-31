use crate::indentation::{Indentation, detect_indentation};

#[test]
fn the_indentation_is_told_from_the_steps_between_lines() {
    let spaces = |width| Some(Indentation::Spaces(width));
    let table = [
        ("create table t (\n  a int,\n  b int\n);", spaces(2)),
        ("select\n   a,\n   b\nfrom t\nwhere\n   c", spaces(3)),
        ("select\n    a,\n    b\nfrom t", spaces(4)),
        (
            "case\n        when a then\n                b\nend",
            spaces(8),
        ),
        ("select\r\n  a\r\nfrom t\r\n  where b\r\n", spaces(2)),
        ("a\n\tb\n\t\tc\nd", Some(Indentation::Tabs)),
        // Blank lines do not break a run.
        ("a\n\n  b\n\n\nc", spaces(2)),
        // Nested levels of the smaller step win a tie.
        ("a\n  b\nc\n    d\ne", spaces(2)),
        ("a\n  b\n    c\n  d", spaces(2)),
        // The body of a function is code.
        ("do $$\nbegin\n  a;\nb;\n  c;\nend $$;", spaces(2)),
        // Too little evidence.
        ("", None),
        ("select 1", None),
        ("select a\nfrom t\nwhere x\n    and y", None),
        // Alignment is not an indentation.
        ("select a,\n       b,\n       c\nfrom t", None),
        // One tab-indented line among spaces.
        ("a\n    b\n    c\nd\n\te", spaces(4)),
        // What is inside a string or a comment does not count.
        ("select '\n  a\n  b\nc\n  d';", None),
        ("/*\n  a\nb\n  c\n*/\nselect 1", None),
        ("select\n    '\n  a\nb\n  c',\n    b\nfrom t", spaces(4)),
    ];
    for (text, expected) in table {
        assert_eq!(detect_indentation(text), expected, "{text:?}");
    }
}

#[test]
fn only_the_start_of_a_huge_text_is_looked_at() {
    let head = "a\n  b\nc\n".repeat(20_000);
    let tail = "a\n    b\nc\n".repeat(100_000);
    assert_eq!(
        detect_indentation(&(head + &tail)),
        Some(Indentation::Spaces(2))
    );
    assert_eq!(detect_indentation(&"é".repeat(100_000)), None);
}

#[test]
fn the_river_style_is_alignment_and_not_a_level() {
    let query = "select * \n  from app.logs \n where user_id is not null;\n";
    let long = "select a,\n       b\n  from t\n  left join u\n    on u.id = t.id\n where x\n   and y\n group by a\n order by b;\n";
    let writes = "update t\n   set a = 1\n where b;\ndelete from t\n where c;\n";
    for text in [query.repeat(3), format!("{long}\n{long}"), writes.repeat(2)] {
        assert_eq!(detect_indentation(&text), None, "{text:?}");
    }
    // Levels written beside a river still count.
    let body = "create table t (\n    a int,\n    b int\n);\ncreate table u (\n    c int\n);\n";
    assert_eq!(
        detect_indentation(&format!("{body}{query}")),
        Some(Indentation::Spaces(4))
    );
}
