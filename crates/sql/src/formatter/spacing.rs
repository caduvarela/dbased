//! Whether one space goes between two tokens on the same line. Where whitespace can carry
//! meaning, the answer is whatever the input had.

use super::atom::Atom;
use crate::token::TokenKind;

/// Keywords after which a space before `(` changes nothing.
const SPACED_BEFORE_PARENTHESIS: [&str; 26] = [
    "all",
    "and",
    "any",
    "as",
    "by",
    "else",
    "except",
    "exists",
    "filter",
    "from",
    "in",
    "intersect",
    "join",
    "lateral",
    "not",
    "on",
    "or",
    "over",
    "select",
    "some",
    "then",
    "union",
    "using",
    "when",
    "where",
    "with",
];
const SPACED_OPERATORS: [&str; 28] = [
    "=", "<>", "!=", "<=", ">=", "<", ">", "+", "-", "*", "/", "||", "&&", ":=", "<=>", "~", "!~",
    "~*", "!~*", "@>", "<@", "<<", ">>", "|", "&", "=>", "==", "^",
];
/// Words after which `-`, `+` or `~` applies to what follows alone.
const BEFORE_AN_OPERAND: [&str; 16] = [
    "and", "between", "by", "case", "else", "in", "like", "limit", "not", "offset", "on", "or",
    "select", "then", "when", "where",
];

/// One flag an atom: whether a space precedes it when it does not start a line.
pub(super) fn spaces(atoms: &[Atom]) -> Vec<bool> {
    (0..atoms.len())
        .map(|index| needs_space(atoms, index))
        .collect()
}

fn needs_space(atoms: &[Atom], index: usize) -> bool {
    let Some(previous) = index.checked_sub(1).map(|before| &atoms[before]) else {
        return false;
    };
    let next = &atoms[index];
    // @NOTE: MySQL reads `--#` as two signs and a comment; `-- #` would be one comment.
    if next.is_comment() && is_symbol(previous) {
        return next.space_before;
    }
    if previous.is_comment() && matches!(next.text, "," | ";" | ")") {
        return false;
    }
    if previous.is_comment() || next.is_comment() {
        return true;
    }
    let before_previous = index.checked_sub(2).map(|before| &atoms[before]);
    let kept = next.space_before;
    if previous.kind == TokenKind::Delimiter || next.kind == TokenKind::Delimiter {
        return kept;
    }
    match (previous.text, next.text) {
        (_, "," | ";" | ")" | "]") | ("(" | "[", _) => false,
        (",", _) => true,
        // @NOTE: `: ::` written together would read as `::` and `:`.
        (":", "::") | ("::", ":") => true,
        ("::", _) | (_, "::") => false,
        (_, ".") => previous.kind == TokenKind::Number && kept,
        (".", _) => next.kind == TokenKind::Number && kept,
        (_, "{" | "}" | ":" | "[") | ("{" | "}" | ":", _) => kept,
        _ if is_symbol(previous) && is_symbol(next) && !kept => splits_sign(previous, next),
        _ if is_symbol(previous) && ends_a_run(atoms, index - 1) => kept,
        _ if is_symbol(next) && starts_a_run(atoms, index) => kept,
        (_, "(") => space_before_parenthesis(previous, before_previous, kept),
        _ if previous.kind == TokenKind::Operator => {
            space_after_operator(previous, before_previous, next)
        }
        _ if next.kind == TokenKind::Operator => space_before_operator(previous, next),
        _ if is_operand(previous) && is_operand(next) => kept,
        _ => true,
    }
}

fn space_before_parenthesis(previous: &Atom, before: Option<&Atom>, kept: bool) -> bool {
    if previous.kind == TokenKind::Operator {
        return SPACED_OPERATORS.contains(&previous.text) || kept;
    }
    let qualified = before.is_some_and(|atom| atom.text == ".");
    // @NOTE: `VALUES(a)` after `=` calls a MySQL function.
    let called_values =
        previous.is("values") && before.is_none_or(|atom| atom.kind != TokenKind::Operator);
    let spaced =
        !qualified && (previous.is_any(&SPACED_BEFORE_PARENTHESIS) || called_values && !kept);
    spaced || kept
}

fn space_after_operator(operator: &Atom, before: Option<&Atom>, next: &Atom) -> bool {
    if !SPACED_OPERATORS.contains(&operator.text) || is_glued_prefix(operator, before) {
        return next.space_before;
    }
    // @NOTE: removing the space of `- -1` would start a comment.
    let applies_to_next = matches!(operator.text, "-" | "+" | "~")
        && is_prefix_position(before)
        && next.kind != TokenKind::Operator;
    !applies_to_next
}

fn space_before_operator(previous: &Atom, operator: &Atom) -> bool {
    if !SPACED_OPERATORS.contains(&operator.text) || is_glued_prefix(operator, Some(previous)) {
        return operator.space_before;
    }
    true
}

/// Postgres `U&'...'` is one literal.
fn is_glued_prefix(operator: &Atom, before: Option<&Atom>) -> bool {
    let unicode_prefix = operator.text == "&" && before.is_some_and(|atom| atom.is("u"));
    unicode_prefix && !operator.space_before
}

/// Part of what may be an operator: `?` is one in Postgres JSON.
fn is_symbol(atom: &Atom) -> bool {
    atom.kind == TokenKind::Operator || atom.text == "?"
}

// @NOTE: Postgres and MySQL read `=-1` as `=` and `-1`; other runs, such as `<->`, stay whole.
fn splits_sign(first: &Atom, second: &Atom) -> bool {
    matches!(second.text, "-" | "+")
        && matches!(first.text, "=" | "<" | ">" | "<=" | ">=" | "<>" | "*" | "/")
}

fn glued(atoms: &[Atom], first: usize) -> bool {
    let (Some(one), Some(two)) = (atoms.get(first), atoms.get(first + 1)) else {
        return false;
    };
    is_symbol(one) && is_symbol(two) && !two.space_before && !splits_sign(one, two)
}

fn ends_a_run(atoms: &[Atom], index: usize) -> bool {
    index > 0 && glued(atoms, index - 1)
}

fn starts_a_run(atoms: &[Atom], index: usize) -> bool {
    glued(atoms, index)
}

fn is_prefix_position(before: Option<&Atom>) -> bool {
    before.is_none_or(|atom| {
        atom.kind == TokenKind::Operator
            || matches!(atom.text, "(" | "," | "[")
            || atom.is_any(&BEFORE_AN_OPERAND)
    })
}

fn is_operand(atom: &Atom) -> bool {
    matches!(
        atom.kind,
        TokenKind::Word
            | TokenKind::String
            | TokenKind::DollarString
            | TokenKind::QuotedIdentifier
            | TokenKind::Number
            | TokenKind::Parameter(_)
    )
}
