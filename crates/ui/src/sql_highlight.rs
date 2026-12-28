//! Keeps command words colored where the SQL grammar loses its place, as it does in the
//! statement after a `create table (...)` that ends without a semicolon, and colors the
//! `:name` parameters it does not know.

use gpui_component::highlighter::LanguageRegistry;

const LANGUAGE: &str = "sql";

/// Quoted names keep their quotes in the text, so they never match.
const COMMAND_WORDS: &str = "^(?i:select|from|where|insert|into|values|update|set|delete|create|\
    alter|drop|truncate|with|join|on|union|group|order|having|grant|revoke|begin|commit|\
    rollback|table)$";

// @NOTE: of the rules that name a word, the one that starts first in the text wins, and then
// the first in this list. So a word taken for an alias needs a rule that starts where the
// grammar's own rule for aliases does.
const PLACES: [&str; 3] = [
    "(term alias: (identifier) @keyword",
    "(relation alias: (identifier) @keyword",
    "((identifier) @keyword",
];

// @NOTE: the grammar knows no `:name`. It takes the colon for an error and leaves the name as
// the first word of whatever follows, as deep as that goes; after `and` or `or` it reads
// `a > :name` as a path into `a`, with the operator as the error instead.
const PARAMETERS: &str = r#"
((ERROR) @constant (#eq? @constant ":"))
((ERROR) @_colon . (_) @constant (#eq? @_colon ":") (#match? @constant "^[A-Za-z_][A-Za-z0-9_]*$"))
((ERROR) @_colon . (_ . (identifier) @constant) (#eq? @_colon ":"))
((ERROR) @_colon . (_ . (_ . (identifier) @constant)) (#eq? @_colon ":"))
((ERROR) @_colon . (_ . (_ . (_ . (identifier) @constant))) (#eq? @_colon ":"))
((ERROR) @_colon . (_ . (_ . (_ . (_ . (identifier) @constant)))) (#eq? @_colon ":"))
(path_expression ":" @constant key: (identifier) @constant)
"#;

/// Must be called once, before any editor opens.
pub fn install() {
    let registry = LanguageRegistry::singleton();
    let Some(mut config) = registry.language(LANGUAGE) else {
        return;
    };
    let rules: String = PLACES
        .iter()
        .map(|place| format!("{place} (#match? @keyword \"{COMMAND_WORDS}\"))\n"))
        .collect();
    config.highlights = format!("{PARAMETERS}{rules}{}", config.highlights).into();
    registry.register(LANGUAGE, &config);
}

#[cfg(test)]
mod tests {
    use std::sync::Once;

    use gpui_component::{
        Rope,
        highlighter::{HighlightTheme, SyntaxHighlighter},
    };

    use super::*;

    static INSTALLED: Once = Once::new();

    fn highlighter() -> SyntaxHighlighter {
        INSTALLED.call_once(install);
        SyntaxHighlighter::new(LANGUAGE)
    }

    fn color(text: &str, offset: usize) -> Option<gpui::Hsla> {
        color_with(&mut highlighter(), text, offset)
    }

    // @NOTE: a highlighter compiles every rule when made, so a test of many texts keeps one.
    fn color_with(
        highlighter: &mut SyntaxHighlighter,
        text: &str,
        offset: usize,
    ) -> Option<gpui::Hsla> {
        highlighter.update(None, &Rope::from(text), None);
        let theme = HighlightTheme::default_dark();
        highlighter
            .styles(&(0..text.len()), &*theme)
            .into_iter()
            .find(|(range, _)| range.contains(&offset))
            .and_then(|(_, style)| style.color)
    }

    /// Whether the word at `offset` has the color of the `select` that opens a script.
    fn is_command(script: &str, offset: usize) -> bool {
        let command = color("select 1", 0);
        assert!(command.is_some());
        color(script, offset) == command
    }

    #[test]
    fn a_statement_after_an_unended_create_table_keeps_its_color() {
        let statements = [
            "select * from inventory.products;",
            "SELECT * FROM c",
            "insert into c values (1)",
            "delete from c where d = 1",
            "alter table c add d int",
            "drop table c",
            "create table c (d int)",
            "with x as (select 1) select * from x",
        ];
        for statement in statements {
            let script = format!("create table a.b (\n  id serial primary key\n)\n\n{statement}");
            let start = script.len() - statement.len();
            assert!(is_command(&script, start), "{statement}");
        }
    }

    #[test]
    fn an_update_after_a_query_is_not_taken_for_an_alias() {
        for query in ["select 1", "select * from a"] {
            let script = format!("{query}\n\nupdate c set d = 1");
            assert!(is_command(&script, query.len() + 2), "{query}");
        }
    }

    #[test]
    fn a_parameter_has_its_own_color_and_the_words_after_it_keep_theirs() {
        let scripts = [
            "select * from a where id = :id and x = 1",
            "select :id, :other from t",
            "select * from a where s in (:id) order by y",
            "update a set b = :id where c = :other",
            "insert into a values (:id, :other)",
            "select x from a limit :id",
        ];
        for script in scripts {
            let colon = script.find(':').unwrap();
            assert_ne!(color(script, colon), None, "{script}");
            assert_eq!(color(script, colon + 1), color(script, colon), "{script}");
        }
        assert!(is_command("select :id from t where a", 11));
        assert_eq!(color("select x::int from t", 8), None);
    }

    #[test]
    fn a_parameter_is_colored_after_every_operator_and_wherever_it_stands() {
        let operators = [
            "=", ">", "<", ">=", "<=", "<>", "!=", "+", "-", "*", "/", "%", "||", "->", "@>",
            "like", "and",
        ];
        let mut scripts = Vec::new();
        for operator in operators {
            scripts.push(format!("select * from t where a {operator} :x"));
            scripts.push(format!("select * from t where a {operator}:x"));
            // @NOTE: after a connective the grammar reads the comparison another way.
            scripts.push(format!(
                "select * from t where b = 1 and a {operator} :since order by a"
            ));
        }
        let others = [
            "select * from t where a between :a and :b",
            "select :x + 1",
            "select a, :x || 'y' from t",
            "select * from t where (:x is null or a = :x)",
            "select * from t where a > :since and b < :until order by 1",
            "select * from t where s in (:status) and created_at > :since\norder by id",
            "select f(:x, 2)",
        ];
        scripts.extend(others.map(str::to_string));
        let parameter = color("select * from a where id = :id", 27);
        assert!(parameter.is_some());
        let mut kept = highlighter();
        for script in scripts {
            for (colon, _) in script.match_indices(':') {
                assert_eq!(color_with(&mut kept, &script, colon), parameter, "{script}");
                let name = color_with(&mut kept, &script, colon + 1);
                assert_eq!(name, parameter, "{script}");
            }
        }
    }

    #[test]
    fn names_are_not_commands() {
        for script in ["select total", "select \"from\"", "select 1 updated"] {
            let name = script.rfind(' ').unwrap() + 1;
            assert!(!is_command(script, name), "{script}");
        }
    }
}
