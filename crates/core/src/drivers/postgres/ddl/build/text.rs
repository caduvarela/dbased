//! Writing text into SQL and into its comments.

/// A string literal, safe whatever `standard_conforming_strings` says.
pub(super) fn literal(text: &str) -> String {
    let quoted = text.replace('\'', "''");
    if text.contains('\\') {
        return format!("E'{}'", quoted.replace('\\', "\\\\"));
    }
    format!("'{quoted}'")
}

/// `name='value'` for each `name=value` of a catalog option list.
pub(super) fn options(options: &[String]) -> String {
    let written: Vec<String> = options
        .iter()
        .map(|option| match option.split_once('=') {
            Some((name, value)) => format!("{name}={}", literal(value)),
            None => option.clone(),
        })
        .collect();
    written.join(", ")
}

/// Line breaks would end a `--` comment and turn what follows into SQL.
pub(super) fn one_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

pub(super) fn comment_on(object: &str, comment: Option<&str>) -> Option<String> {
    comment.map(|comment| format!("COMMENT ON {object} IS {};", literal(comment)))
}
