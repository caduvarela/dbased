//! Views and materialized views.

use super::super::facts::View;
use super::table::{column_comments, column_settings};
use super::text::{comment_on, options};
use super::{access, objects};

pub(in super::super) fn view(view: &View) -> Vec<String> {
    let kind = if view.materialized {
        "MATERIALIZED VIEW"
    } else {
        "VIEW"
    };
    let name = &view.name;
    let mut statements = vec![create(view, kind)];
    if view.materialized {
        statements.extend(column_settings(name, &view.columns, false));
    } else {
        statements.extend(column_defaults(view));
    }
    statements.extend(objects::indexes(&view.indexes));
    statements.extend(objects::index_marks(name, &view.indexes));
    statements.extend(objects::statistics(&view.statistics));
    statements.extend(objects::rules(name, &view.rules));
    statements.extend(objects::triggers(name, &view.triggers));
    statements.extend(comment_on(
        &format!("{kind} {name}"),
        view.comment.as_deref(),
    ));
    statements.extend(column_comments(name, &view.columns));
    statements.extend(objects::comments(
        name,
        &view.indexes,
        &view.statistics,
        &view.rules,
        &view.triggers,
    ));
    statements.extend(access::statements(&view.access, &view.statistics));
    statements
}

fn create(view: &View, kind: &str) -> String {
    let mut statement = format!("CREATE {kind} {}", view.name);
    if let Some(method) = &view.access_method {
        statement.push_str(&format!(" USING {method}"));
    }
    if !view.options.is_empty() {
        statement.push_str(&format!(" WITH ({})", options(&view.options)));
    }
    if let Some(tablespace) = &view.tablespace {
        statement.push_str(&format!(" TABLESPACE {tablespace}"));
    }
    let query = view.definition.trim_end().trim_end_matches(';');
    statement.push_str(&format!(" AS\n{query}"));
    if view.materialized {
        statement.push_str("\nWITH NO DATA");
    }
    statement.push(';');
    statement
}

fn column_defaults(view: &View) -> Vec<String> {
    view.columns
        .iter()
        .filter_map(|column| {
            let default = column.default.as_ref()?;
            Some(format!(
                "ALTER VIEW {} ALTER COLUMN {} SET DEFAULT {default};",
                view.name, column.name
            ))
        })
        .collect()
}
