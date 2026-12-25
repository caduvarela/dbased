use super::builder::EditPlan;
use super::dialect::EditDialect;

/// The plan as SQL for reading and copying: values as literals, wrapped in a transaction, each
/// statement followed by the count it must report (docs/PROJECT.md 13.5).
pub fn render_preview(dialect: &dyn EditDialect, plan: &EditPlan) -> String {
    let mut lines = vec!["BEGIN;".to_owned()];
    for statement in &plan.statements {
        lines.push(String::new());
        lines.push("-- expects 1 row".to_owned());
        lines.push(format!("{};", statement.template.render(dialect)));
    }
    lines.push(String::new());
    lines.push("COMMIT;".to_owned());
    let sql = lines.join("\n");
    match dialect.preview_note(&sql) {
        Some(note) => format!("{note}\n{sql}"),
        None => sql,
    }
}
