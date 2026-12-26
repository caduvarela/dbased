//! The word at the cursor, its qualifier, and the tokens around them.

use super::{Name, Silence};
use crate::scanner::tokenize;
use crate::token::{Dialect, Span, Token, TokenKind};

pub(super) struct Located {
    pub(super) word: Span,
    pub(super) typed: String,
    pub(super) quoted: bool,
    pub(super) qualifier: Vec<Name>,
    /// The significant tokens, without the word and its qualifier.
    pub(super) tokens: Vec<Token>,
    /// How many of `tokens` come before the word.
    pub(super) cursor_at: usize,
    /// `).|`: a dot that follows no name.
    pub(super) after_unnamed_dot: bool,
}

pub(super) fn locate(statement: &str, cursor: usize, dialect: Dialect) -> Result<Located, Silence> {
    let mut tokens = tokens_around(statement, cursor, dialect);
    let holding = tokens
        .iter()
        .position(|token| token.span.start < cursor && cursor <= token.span.end);
    let mut word = Span {
        start: cursor,
        end: cursor,
    };
    let mut typed = String::new();
    let mut quoted = false;
    let mut word_index = None;
    if let Some(index) = holding {
        let token = tokens[index];
        if let Some(silence) = silence_of(statement, &tokens, index, cursor, dialect) {
            return Err(silence);
        }
        let before_cursor = statement.get(token.span.start..cursor).unwrap_or_default();
        match token.kind {
            TokenKind::Word => {
                word = token.span;
                typed = before_cursor.to_owned();
                word_index = Some(index);
            }
            // @NOTE: after its closing quote a name is complete, not being typed.
            TokenKind::QuotedIdentifier
                if cursor < token.span.end || is_open(token.text(statement), dialect) =>
            {
                word = token.span;
                typed = unquoted(before_cursor).text;
                quoted = true;
                word_index = Some(index);
            }
            _ => {}
        }
    }

    // @NOTE: filtered in place, since a long statement has too many tokens to copy.
    let mut index = 0;
    tokens.retain(|token| {
        let kept = !token.kind.is_trivia() && word_index != Some(index);
        index += 1;
        kept
    });
    let mut cursor_at = tokens.partition_point(|token| token.span.start < word.start);
    let (qualifier, after_unnamed_dot) = take_qualifier(statement, &mut tokens, &mut cursor_at)?;
    Ok(Located {
        word,
        typed,
        quoted,
        qualifier,
        tokens,
        cursor_at,
        after_unnamed_dot,
    })
}

/// The statement's tokens; an unterminated quoted name ends at the cursor, so that it does
/// not swallow what follows.
fn tokens_around(statement: &str, cursor: usize, dialect: Dialect) -> Vec<Token> {
    let tokens = tokenize(statement, dialect);
    let runs_away = tokens.iter().any(|token| {
        let holds = token.span.start < cursor && cursor <= token.span.end;
        if !holds || token.kind != TokenKind::QuotedIdentifier {
            return false;
        }
        let rest = statement.get(cursor..token.span.end).unwrap_or_default();
        rest.contains('\n') || is_open(token.text(statement), dialect)
    });
    if !runs_away {
        return tokens;
    }
    let (Some(head), Some(tail)) = (statement.get(..cursor), statement.get(cursor..)) else {
        return tokens;
    };
    let mut cut = tokenize(head, dialect);
    cut.extend(tokenize(tail, dialect).into_iter().map(|token| Token {
        kind: token.kind,
        span: Span {
            start: token.span.start + cursor,
            end: token.span.end + cursor,
        },
    }));
    cut
}

/// Whether a comment or quoted token would swallow what is typed after it.
fn is_open(text: &str, dialect: Dialect) -> bool {
    let extended = format!("{text} ");
    tokenize(&extended, dialect)
        .first()
        .is_some_and(|token| token.span.end > text.len())
}

fn silence_of(
    statement: &str,
    tokens: &[Token],
    index: usize,
    cursor: usize,
    dialect: Dialect,
) -> Option<Silence> {
    let token = tokens[index];
    let inside = || cursor < token.span.end || is_open(token.text(statement), dialect);
    match token.kind {
        TokenKind::LineComment => Some(Silence::Comment),
        TokenKind::BlockComment | TokenKind::ExecutableComment => {
            inside().then_some(Silence::Comment)
        }
        TokenKind::String | TokenKind::DollarString => inside().then_some(Silence::String),
        TokenKind::Number => Some(Silence::Number),
        TokenKind::Parameter(_) => Some(Silence::Parameter),
        TokenKind::Word => {
            // @NOTE: MySQL user variables, which the scanner reads as `@` and a word.
            let follows_at = index
                .checked_sub(1)
                .and_then(|previous| tokens.get(previous))
                .is_some_and(|previous| {
                    previous.span.end == token.span.start && previous.text(statement).ends_with('@')
                });
            follows_at.then_some(Silence::Parameter)
        }
        _ => None,
    }
}

/// Takes `a.b.` off the tokens before the cursor. The flag says a dot is left that follows no
/// name.
fn take_qualifier(
    statement: &str,
    tokens: &mut Vec<Token>,
    cursor_at: &mut usize,
) -> Result<(Vec<Name>, bool), Silence> {
    let end = *cursor_at;
    let mut start = end;
    let mut names = Vec::new();
    let mut unnamed = false;
    while start > 0 && tokens[start - 1].text(statement) == "." {
        let named = start.checked_sub(2).and_then(|index| tokens.get(index));
        let name = match named {
            Some(token) if token.kind == TokenKind::Word => Name {
                text: token.text(statement).to_owned(),
                quoted: false,
            },
            Some(token) if token.kind == TokenKind::QuotedIdentifier => {
                unquoted(token.text(statement))
            }
            Some(token) if token.kind == TokenKind::Number => return Err(Silence::Number),
            _ => {
                unnamed = true;
                break;
            }
        };
        start -= 2;
        names.insert(0, name);
    }
    tokens.drain(start..end);
    *cursor_at = start;
    Ok((names, unnamed))
}

/// The name a quoted identifier stands for; the closing quote may still be missing.
pub(super) fn unquoted(text: &str) -> Name {
    let closing = match text.chars().next() {
        Some('[') => ']',
        Some(quote) => quote,
        None => '"',
    };
    let inner = text.get(1..).unwrap_or_default();
    let inner = inner.strip_suffix(closing).unwrap_or(inner);
    let doubled = format!("{closing}{closing}");
    Name {
        text: inner.replace(&doubled, &closing.to_string()),
        quoted: true,
    }
}
