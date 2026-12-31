//! Puts the details the Core sent into words: the lists of docs/PROJECT.md 19.2, row by row,
//! once per answer. What the database does not report is said in words.

use dbased_commands::{
    ColumnDetail, ColumnExtra, Ddl, DetailLimit, DetailSection, DetailUnavailable, Details,
    ObjectSummary, RelationKind, RowEstimate, TableName,
};

use crate::{
    i18n::{self, PORTUGUESE},
    state::format_count,
};

mod lists;

use lists::{index_list, own_list, reference_list, trigger_list};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    /// Secondary information.
    pub muted: bool,
    /// Shown on hover instead of the text.
    pub hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// The table a foreign key leads to.
    pub target: Option<TableName>,
    /// The full statement of an index or trigger.
    pub definition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    pub title: Option<&'static str>,
    pub headers: Vec<&'static str>,
    pub rows: Vec<Row>,
    /// Said instead of an empty list.
    pub empty: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    Lists {
        lists: Vec<List>,
        footer: Vec<&'static str>,
    },
    Message(Vec<String>),
    Ddl(Ddl),
}

pub fn body(section: DetailSection, details: &Details) -> Body {
    let lists = |lists| Body::Lists {
        lists,
        footer: Vec::new(),
    };
    match details {
        Details::Columns { columns, .. } => lists(vec![column_list(columns)]),
        Details::Indexes(indexes) => lists(vec![index_list(indexes)]),
        Details::Keys {
            own,
            referenced_by,
            limits,
        } => Body::Lists {
            lists: vec![own_list(own), reference_list(referenced_by)],
            footer: limits.iter().map(|limit| limit_text(*limit)).collect(),
        },
        Details::Triggers(triggers) => lists(vec![trigger_list(triggers)]),
        Details::Ddl(ddl) => Body::Ddl(ddl.clone()),
        Details::Unavailable(reason) => Body::Message(vec![unavailable_text(section, *reason)]),
    }
}

fn unavailable_text(section: DetailSection, reason: DetailUnavailable) -> String {
    let key = match reason {
        DetailUnavailable::NotApplicable => match section {
            DetailSection::Keys => "detail.view_has_no_keys",
            DetailSection::Indexes => "detail.view_has_no_indexes",
            _ => "detail.not_applicable",
        },
        DetailUnavailable::TriggersHidden => "detail.triggers_hidden",
        DetailUnavailable::SourceHidden => "detail.source_hidden",
        DetailUnavailable::Aggregate => "detail.aggregate",
    };
    i18n::text(key).to_string()
}

fn limit_text(limit: DetailLimit) -> &'static str {
    i18n::text(match limit {
        DetailLimit::ChecksOnlyInDdl => "detail.checks_only_in_ddl",
        DetailLimit::OnlyVisibleTables => "detail.only_visible_tables",
    })
}

fn plain(text: impl Into<String>) -> Cell {
    Cell {
        text: text.into(),
        muted: false,
        hint: None,
    }
}

fn muted(text: impl Into<String>) -> Cell {
    Cell {
        muted: true,
        ..plain(text)
    }
}

fn word(key: &'static str) -> String {
    i18n::text(key).to_string()
}

fn not_reported() -> String {
    word("detail.not_reported")
}

fn yes_no(value: bool) -> String {
    word(if value { "detail.yes" } else { "detail.no" })
}

fn row(cells: Vec<Cell>) -> Row {
    Row {
        cells,
        target: None,
        definition: None,
    }
}

fn column_list(columns: &[ColumnDetail]) -> List {
    List {
        title: None,
        headers: vec![
            "detail.position",
            "detail.name",
            "detail.type",
            "detail.nullable",
            "detail.default",
            "detail.key",
            "detail.extra",
            "detail.collation",
            "detail.comment",
        ],
        rows: columns.iter().map(column_row).collect(),
        empty: "detail.no_columns",
    }
}

fn column_row(column: &ColumnDetail) -> Row {
    let marks = [(column.primary_key, "PK"), (column.foreign_key, "FK")];
    let marks: Vec<&str> = marks
        .into_iter()
        .filter_map(|(set, mark)| set.then_some(mark))
        .collect();
    let extras: Vec<String> = column.extras.iter().map(extra_text).collect();
    let optional = |text: &Option<String>| muted(text.clone().unwrap_or_default());
    row(vec![
        muted(column.position.to_string()),
        plain(&column.name),
        plain(&column.type_name),
        muted(yes_no(column.nullable)),
        optional(&column.default),
        plain(marks.join(" ")),
        muted(extras.join(", ")),
        optional(&column.collation),
        optional(&column.comment),
    ])
}

fn extra_text(extra: &ColumnExtra) -> String {
    match extra {
        ColumnExtra::IdentityAlways => word("detail.identity_always"),
        ColumnExtra::IdentityByDefault => word("detail.identity_by_default"),
        ColumnExtra::Generated { expression, stored } => {
            let expression = expression.clone().unwrap_or_else(not_reported);
            if *stored {
                tr!("detail.generated_stored", expression = expression)
            } else {
                tr!("detail.generated_virtual", expression = expression)
            }
        }
        ColumnExtra::AutoIncrement => word("detail.auto_increment"),
        ColumnExtra::OnUpdate { expression } => {
            tr!("detail.on_update_extra", expression = expression)
        }
        ColumnExtra::Invisible => word("detail.invisible"),
        ColumnExtra::NotNullNotValidated => word("detail.not_null_not_validated"),
    }
}

/// The line under the toolbar of the Columns view.
pub fn summary_line(summary: &ObjectSummary) -> String {
    let kind = word(match summary.kind {
        RelationKind::Table => "detail.kind_table",
        RelationKind::Partitioned => "detail.kind_partitioned",
        RelationKind::Partition => "detail.kind_partition",
        RelationKind::View => "detail.kind_view",
        RelationKind::MaterializedView => "detail.kind_materialized_view",
        RelationKind::Virtual => "detail.kind_virtual",
    });
    let mut parts = vec![kind];
    parts.extend(summary.comment.clone());
    let owner = summary.owner.as_ref();
    parts.extend(owner.map(|owner| tr!("detail.owner", owner = owner)));
    let engine = summary.engine.as_ref();
    parts.extend(engine.map(|engine| tr!("detail.engine", engine = engine)));
    if summary.partitions > 0 {
        parts.push(tr_count!("detail.partitions", summary.partitions));
    }
    // @NOTE: a view stores nothing, so it has no size or rows to report.
    if summary.kind != RelationKind::View {
        parts.push(size_text(summary));
        parts.push(rows_text(summary.rows));
    }
    parts.join(" · ")
}

fn size_text(summary: &ObjectSummary) -> String {
    let Some(size) = summary.size else {
        return word("detail.size_not_reported");
    };
    let table = format_bytes(size.table_bytes);
    let indexes = format_bytes(size.index_bytes);
    if size.exact {
        tr!("detail.size_exact", table = table, indexes = indexes)
    } else {
        tr!("detail.size_about", table = table, indexes = indexes)
    }
}

fn rows_text(rows: RowEstimate) -> String {
    match rows {
        RowEstimate::About(count) => tr_count!("detail.about_rows", count),
        RowEstimate::NotAnalyzed => word("detail.not_analyzed"),
        RowEstimate::Unknown => word("detail.rows_not_reported"),
    }
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["kB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{} B", format_count(bytes));
    }
    let mut size = bytes as f64 / 1024.0;
    let mut unit = 0;
    while size >= 1024.0 && unit + 1 < UNITS.len() {
        size /= 1024.0;
        unit += 1;
    }
    let number = format!("{size:.1}");
    let number = if i18n::current() == PORTUGUESE {
        number.replace('.', ",")
    } else {
        number
    };
    format!("{number} {}", UNITS[unit])
}

#[cfg(test)]
mod tests;
