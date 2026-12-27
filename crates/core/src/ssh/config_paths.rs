//! The paths `ssh -G` prints: tokens, variables and `~` are still in some of them.

use std::collections::HashMap;
use std::path::PathBuf;

use super::error::{SshError, Unsupported};

/// What `%x` stands for in a path.
#[derive(Debug)]
pub(crate) struct Tokens<'a> {
    pub home: &'a std::path::Path,
    pub host: &'a str,
    pub port: u16,
    pub user: &'a str,
    pub local_user: &'a str,
    pub name: &'a str,
}

/// Turns one path of the config into a real one. An unknown token is refused: reading another
/// file than `ssh` would is worse than not connecting.
pub(crate) fn expand(
    value: &str,
    tokens: &Tokens<'_>,
    variables: &HashMap<String, String>,
) -> Result<PathBuf, SshError> {
    let refused = || SshError::Unsupported(Unsupported::ConfigPath(value.to_string()));
    let mut expanded = String::new();
    let mut rest = value;
    // @NOTE: how Windows' `ssh -G` writes the system's directory.
    if let Some(below) = rest.strip_prefix("__PROGRAMDATA__") {
        let program_data = variables.get("ProgramData").ok_or_else(refused)?;
        expanded.push_str(program_data);
        rest = below;
    } else if rest == "~" || rest.starts_with("~/") || rest.starts_with("~\\") {
        expanded.push_str(&tokens.home.to_string_lossy());
        rest = &rest[1..];
    } else if rest.starts_with('~') {
        return Err(refused());
    }
    let mut characters = rest.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '%' => match characters.next() {
                Some('%') => expanded.push('%'),
                Some('d') => expanded.push_str(&tokens.home.to_string_lossy()),
                Some('h') => expanded.push_str(tokens.host),
                Some('n') => expanded.push_str(tokens.name),
                Some('p') => expanded.push_str(&tokens.port.to_string()),
                Some('r') => expanded.push_str(tokens.user),
                Some('u') => expanded.push_str(tokens.local_user),
                _ => return Err(refused()),
            },
            '$' if characters.peek() == Some(&'{') => {
                characters.next();
                let mut name = String::new();
                loop {
                    match characters.next() {
                        Some('}') => break,
                        Some(part) => name.push(part),
                        None => return Err(refused()),
                    }
                }
                expanded.push_str(variables.get(&name).ok_or_else(refused)?);
            }
            other => expanded.push(other),
        }
    }
    Ok(PathBuf::from(expanded))
}

/// Splits a list of files. `ssh -G` prints them with spaces between and no quotes, so a piece
/// that does not start like a path belongs to the one before it.
pub(crate) fn split_list(value: &str) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for piece in value.split(' ') {
        match paths.last_mut() {
            Some(last) if !starts_like_a_path(piece) => {
                last.push(' ');
                last.push_str(piece);
            }
            _ if piece.is_empty() => {}
            _ => paths.push(piece.to_string()),
        }
    }
    paths
}

fn starts_like_a_path(piece: &str) -> bool {
    let mut characters = piece.chars();
    let first = characters.next();
    let is_drive =
        first.is_some_and(|first| first.is_ascii_alphabetic()) && characters.next() == Some(':');
    is_drive
        || matches!(first, Some('/' | '~' | '\\' | '%'))
        || piece.starts_with("__PROGRAMDATA__")
        || piece.starts_with("${")
        || piece == "none"
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::path::Path;

    use super::*;

    fn tokens(home: &Path) -> Tokens<'_> {
        Tokens {
            home,
            host: "10.1.2.3",
            port: 2222,
            user: "ana",
            local_user: "carlos",
            name: "work",
        }
    }

    #[test]
    fn tokens_variables_and_home_are_expanded() {
        let home = Path::new("/home/carlos");
        let variables = HashMap::from([("KEYS".to_string(), "/keys".to_string())]);
        let expanded = |value| expand(value, &tokens(home), &variables).unwrap();

        assert_eq!(
            expanded("~/.ssh/%n-%h-%p-%r-%u%%"),
            PathBuf::from("/home/carlos/.ssh/work-10.1.2.3-2222-ana-carlos%")
        );
        assert_eq!(expanded("%d/k"), PathBuf::from("/home/carlos/k"));
        assert_eq!(expanded("${KEYS}/a b"), PathBuf::from("/keys/a b"));
    }

    #[test]
    fn what_cannot_be_expanded_is_refused() {
        let home = Path::new("/home/carlos");
        for value in ["~other/key", "/k/%C", "${MISSING}/key", "${open", "/k/%"] {
            let result = expand(value, &tokens(home), &HashMap::new());
            assert!(matches!(result, Err(SshError::Unsupported(_))), "{value}");
        }
    }

    #[test]
    fn a_list_keeps_paths_with_spaces_whole() {
        assert_eq!(
            split_list("/home/a/kh /tmp/with space/kh ~/x"),
            ["/home/a/kh", "/tmp/with space/kh", "~/x"]
        );
        assert_eq!(
            split_list("C:\\Users\\Ana Maria/.ssh/known_hosts __PROGRAMDATA__\\ssh/h"),
            [
                "C:\\Users\\Ana Maria/.ssh/known_hosts",
                "__PROGRAMDATA__\\ssh/h"
            ]
        );
    }
}
