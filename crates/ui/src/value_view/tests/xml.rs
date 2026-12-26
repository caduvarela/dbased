use super::super::xml::{check, depth, lay_out};
use super::super::{LayoutError, Limits};
use super::{limits, never};

fn laid_out(text: &str) -> Result<String, LayoutError> {
    lay_out(text, &limits(), &never)
}

#[test]
fn breaks_lines_only_where_an_element_has_no_text() {
    let table = [
        ("<a/>", "<a/>"),
        ("\u{feff}<a><b/></a>", "\u{feff}<a>\n  <b/>\n</a>"),
        ("<a></a>", "<a></a>"),
        ("<a>   </a>", "<a>   </a>"),
        ("<a><b>1</b><c/></a>", "<a>\n  <b>1</b>\n  <c/>\n</a>"),
        ("<a>\n\n   <b> </b>\n</a>", "<a>\n  <b> </b>\n</a>"),
        (
            "<p>Hello <b><i>x</i></b> <u/></p>",
            "<p>Hello <b><i>x</i></b> <u/></p>",
        ),
        ("<a><![CDATA[<x>]]><b/></a>", "<a><![CDATA[<x>]]><b/></a>"),
        (
            "<a><!-- > <q> --><?pi ?></a>",
            "<a>\n  <!-- > <q> -->\n  <?pi ?>\n</a>",
        ),
        (
            "<a xml:space=\"preserve\"><b><c/></b></a>",
            "<a xml:space=\"preserve\"><b><c/></b></a>",
        ),
        (
            "<r><a xml:space='preserve'> <b/> </a><d><e/></d></r>",
            "<r>\n  <a xml:space='preserve'> <b/> </a>\n  <d>\n    <e/>\n  </d>\n</r>",
        ),
        (
            "<a  x = \"1 > 0\"\n y='&amp;'><b/></a >",
            "<a  x = \"1 > 0\"\n y='&amp;'>\n  <b/>\n</a >",
        ),
        (
            "<?xml version=\"1.0\"?><!-- c --><r><é/></r>",
            "<?xml version=\"1.0\"?>\n<!-- c -->\n<r>\n  <é/>\n</r>",
        ),
    ];
    for (input, expected) in table {
        assert_eq!(laid_out(input).as_deref(), Ok(expected), "{input}");
    }
}

#[test]
fn entities_are_left_as_written() {
    let text = concat!(
        "<!DOCTYPE l [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;\">",
        "<!-- ] > --><!ENTITY x SYSTEM 'file:///etc/passwd'>]>",
        "<l><v>&b;&x;</v></l>"
    );
    let output = laid_out(text).unwrap();
    assert!(output.ends_with("<l>\n  <v>&b;&x;</v>\n</l>"), "{output}");
    assert!(output.len() < text.len() + 8);
}

#[test]
fn what_is_not_well_formed_is_refused() {
    let table = [
        "",
        "plain",
        "<a>",
        "</a>",
        "<a></b>",
        "<a><b></a></b>",
        "<a/><b/>",
        "<a/>x",
        "x<a/>",
        "<a x=1/>",
        "<a x=\"<\"/>",
        "<a x=\"1\"y=\"2\"/>",
        "<a>a & b</a>",
        "<a>&;</a>",
        "<a><!-- </a>",
        "<a><![CDATA[x</a>",
        "<!DOCTYPE a [ <a/>",
        "< a/>",
        "<1/>",
        "<a/><!DOCTYPE a>",
    ];
    for text in table {
        let found = check(text, &limits(), &never);
        assert!(
            matches!(found, Err(LayoutError::NotWellFormed(_))),
            "{text:?}"
        );
    }
}

#[test]
fn very_deep_markup_is_checked_but_not_laid_out() {
    let text = "<a>".repeat(100_000) + &"</a>".repeat(100_000);
    assert_eq!(check(&text, &limits(), &never), Ok(()));
    assert_eq!(laid_out(&text), Err(LayoutError::TooDeep));
    assert_eq!(depth(&text), 100_000);
}

#[test]
fn void_and_empty_elements_open_no_level() {
    let html = "<html><body><br><BR/><img src=x><p/><input></body></html>";
    assert_eq!(depth(html), 2);
    assert_eq!(depth("<bra><bra>"), 2);
}

#[test]
fn stops_at_the_output_limit_and_when_asked() {
    let small = Limits {
        output_bytes: 12,
        ..limits()
    };
    let text = "<a><b/><b/></a>";
    assert_eq!(lay_out(text, &small, &never), Err(LayoutError::TooLarge));
    assert_eq!(
        lay_out(text, &limits(), &|| true),
        Err(LayoutError::Stopped)
    );
}
