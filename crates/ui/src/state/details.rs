//! What a browse tab or a routine tab knows about the structure of its object
//! (docs/PROJECT.md Part 19). One request per view, sent the first time it is shown.

use std::sync::Arc;

use dbased_commands::{
    BrowseId, ConnectionId, DetailObject, DetailSection, Details, ErrorInfo, RequestId, TableName,
};

/// The six views of a browse tab, in the order they are always shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetailView {
    #[default]
    Data,
    Columns,
    Indexes,
    Keys,
    Triggers,
    Ddl,
}

impl DetailView {
    /// What the view asks the Core for; the rows of Data are not details.
    pub fn section(self) -> Option<DetailSection> {
        match self {
            Self::Data => None,
            Self::Columns => Some(DetailSection::Columns),
            Self::Indexes => Some(DetailSection::Indexes),
            Self::Keys => Some(DetailSection::Keys),
            Self::Triggers => Some(DetailSection::Triggers),
            Self::Ddl => Some(DetailSection::Ddl),
        }
    }
}

/// The answer to one view: what is shown, what is on its way and what went wrong.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SectionState {
    pub content: Option<Arc<Details>>,
    pub request: Option<RequestId>,
    /// The content is older than the database and is asked again when shown.
    pub stale: bool,
    pub failure: Option<String>,
}

impl SectionState {
    /// Whether showing the view should ask. A failure is only retried when the user asks.
    pub fn wanted(&self) -> bool {
        let missing = self.content.is_none() || self.stale;
        self.request.is_none() && self.failure.is_none() && missing
    }

    /// The request superseded by this one, if any.
    pub fn sent(&mut self, request: RequestId) -> Option<RequestId> {
        self.failure = None;
        self.request.replace(request)
    }

    /// False for an answer to another request.
    pub fn loaded(&mut self, request: RequestId, details: Details) -> bool {
        if self.request != Some(request) {
            return false;
        }
        self.request = None;
        self.stale = false;
        self.failure = None;
        self.content = Some(Arc::new(details));
        true
    }

    /// False for a failure of another request. The old content stays.
    pub fn failed(&mut self, request: RequestId, message: String) -> bool {
        if self.request != Some(request) {
            return false;
        }
        self.request = None;
        self.failure = Some(message);
        true
    }

    /// The request dropped by this, whose answer no longer counts.
    pub fn invalidate(&mut self) -> Option<RequestId> {
        self.stale = true;
        self.failure = None;
        self.request.take()
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DetailViews {
    pub shown: DetailView,
    sections: [SectionState; 5],
}

impl DetailViews {
    pub fn showing(view: DetailView) -> Self {
        Self {
            shown: view,
            ..Self::default()
        }
    }

    pub fn section(&self, section: DetailSection) -> &SectionState {
        &self.sections[position(section)]
    }

    pub fn section_mut(&mut self, section: DetailSection) -> &mut SectionState {
        &mut self.sections[position(section)]
    }

    /// The state behind the view on screen; none for Data.
    pub fn current(&self) -> Option<&SectionState> {
        self.shown.section().map(|section| self.section(section))
    }

    pub fn by_request_mut(&mut self, request: RequestId) -> Option<&mut SectionState> {
        self.sections
            .iter_mut()
            .find(|section| section.request == Some(request))
    }

    pub fn requests(&self) -> impl Iterator<Item = RequestId> + '_ {
        self.sections.iter().filter_map(|section| section.request)
    }

    /// Marks every view stale and returns the requests whose answers no longer count.
    pub fn invalidate(&mut self) -> Vec<RequestId> {
        self.sections
            .iter_mut()
            .filter_map(SectionState::invalidate)
            .collect()
    }
}

fn position(section: DetailSection) -> usize {
    match section {
        DetailSection::Columns => 0,
        DetailSection::Indexes => 1,
        DetailSection::Keys => 2,
        DetailSection::Triggers => 3,
        DetailSection::Ddl => 4,
    }
}

/// A function or procedure, as the explorer lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routine {
    pub schema: String,
    pub name: String,
    pub arguments: String,
    /// What a function returns, when the list says.
    pub result: Option<String>,
    pub procedure: bool,
}

impl Routine {
    pub fn title(&self) -> String {
        format!("{}.{}({})", self.schema, self.name, self.arguments)
    }

    pub fn object(&self) -> DetailObject {
        DetailObject::Routine {
            schema: self.schema.clone(),
            name: self.name.clone(),
            arguments: self.arguments.clone(),
            procedure: self.procedure,
        }
    }
}

/// What a tab that is only DDL shows: a routine, or an object of a group of the tree
/// (docs/PROJECT.md 33.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceObject {
    Routine(Routine),
    Trigger {
        table: TableName,
        name: String,
    },
    Sequence {
        schema: String,
        name: String,
    },
    Event {
        schema: String,
        name: String,
    },
    Role {
        name: String,
        /// Only MySQL accounts have one.
        host: Option<String>,
    },
}

impl SourceObject {
    pub fn name(&self) -> &str {
        match self {
            Self::Routine(routine) => &routine.name,
            Self::Trigger { name, .. }
            | Self::Sequence { name, .. }
            | Self::Event { name, .. }
            | Self::Role { name, .. } => name,
        }
    }

    /// Empty for a role, which is in no schema.
    pub fn schema(&self) -> &str {
        match self {
            Self::Routine(routine) => &routine.schema,
            Self::Trigger { table, .. } => &table.schema,
            Self::Sequence { schema, .. } | Self::Event { schema, .. } => schema,
            Self::Role { .. } => "",
        }
    }

    pub fn title(&self) -> String {
        match self {
            Self::Routine(routine) => routine.title(),
            Self::Trigger { table, name } => format!("{}.{name} · {}", table.schema, table.name),
            Self::Sequence { schema, name } | Self::Event { schema, name } => {
                format!("{schema}.{name}")
            }
            Self::Role {
                name,
                host: Some(host),
            } => format!("{name}@{host}"),
            Self::Role { name, host: None } => name.clone(),
        }
    }

    pub fn object(&self) -> DetailObject {
        match self.clone() {
            Self::Routine(routine) => routine.object(),
            Self::Trigger { table, name } => DetailObject::Trigger { table, name },
            Self::Sequence { schema, name } => DetailObject::Sequence { schema, name },
            Self::Event { schema, name } => DetailObject::Event { schema, name },
            Self::Role { name, host } => DetailObject::Role { name, host },
        }
    }
}

/// A center tab that shows only the DDL of one object.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutineModel {
    pub id: BrowseId,
    pub connection: ConnectionId,
    pub routine: SourceObject,
    pub details: DetailViews,
}

const POSTGRES_LOCK_NOT_AVAILABLE: &str = "55P03";
const MYSQL_GENERIC_STATE: &str = "HY000";
const MYSQL_LOCK_WAIT_TIMEOUT: &str = "MySQL error 1205";
const SQLITE_BUSY: u32 = 5;

/// Whether a detail request failed because another session holds the table (19.3).
pub fn table_is_locked(error: &ErrorInfo) -> bool {
    let Some(database) = &error.database else {
        return false;
    };
    let code = database.sqlstate.as_str();
    let mysql =
        code == MYSQL_GENERIC_STATE && database.detail.as_deref() == Some(MYSQL_LOCK_WAIT_TIMEOUT);
    // @NOTE: SQLite sends its result code as decimal; an SQLSTATE always has five characters,
    // and the low byte of an extended code is the primary one.
    let sqlite = code.len() < 5
        && code
            .parse::<u32>()
            .is_ok_and(|extended| extended & 0xff == SQLITE_BUSY);
    code == POSTGRES_LOCK_NOT_AVAILABLE || mysql || sqlite
}

#[cfg(test)]
mod tests {
    use dbased_commands::{DatabaseError, ErrorKind};

    use dbased_commands::{DetailUnavailable, Details};

    use super::*;

    fn answer() -> Details {
        Details::Unavailable(DetailUnavailable::NotApplicable)
    }

    #[test]
    fn a_view_is_asked_once_and_again_only_when_stale() {
        let mut section = SectionState::default();
        assert!(section.wanted());
        section.sent(RequestId(1));
        assert!(!section.wanted());
        assert!(section.loaded(RequestId(1), answer()));
        assert!(!section.wanted());
        assert_eq!(section.invalidate(), None);
        assert!(section.wanted());
        assert!(section.content.is_some());
    }

    #[test]
    fn a_late_answer_after_a_newer_request_is_ignored() {
        let mut section = SectionState::default();
        section.sent(RequestId(1));
        assert_eq!(section.sent(RequestId(2)), Some(RequestId(1)));
        assert!(!section.loaded(RequestId(1), answer()));
        assert!(!section.failed(RequestId(1), "late".to_string()));
        assert!(section.loaded(RequestId(2), answer()));
    }

    #[test]
    fn a_failure_keeps_the_content_and_waits_to_be_asked() {
        let mut section = SectionState::default();
        section.sent(RequestId(1));
        section.loaded(RequestId(1), answer());
        section.sent(RequestId(2));
        assert!(section.failed(RequestId(2), "gone".to_string()));
        assert!(section.content.is_some());
        assert!(!section.wanted());
    }

    #[test]
    fn invalidating_drops_what_is_in_flight_and_leaves_unasked_views_unasked() {
        let mut views = DetailViews::showing(DetailView::Keys);
        views.section_mut(DetailSection::Keys).sent(RequestId(7));
        assert_eq!(views.invalidate(), vec![RequestId(7)]);
        assert_eq!(views.requests().count(), 0);
        assert_eq!(
            views.current().and_then(|state| state.content.clone()),
            None
        );
    }

    fn failure(sqlstate: &str, detail: Option<&str>) -> ErrorInfo {
        ErrorInfo {
            kind: ErrorKind::Database,
            message: "no".to_string(),
            database: Some(DatabaseError {
                sqlstate: sqlstate.to_string(),
                message: "no".to_string(),
                detail: detail.map(str::to_string),
                hint: None,
                position: None,
            }),
            identity: None,
        }
    }

    #[test]
    fn a_lock_is_recognised_in_each_database() {
        for (code, detail) in [
            ("55P03", None),
            ("HY000", Some("MySQL error 1205")),
            ("5", None),
            ("517", None),
        ] {
            assert!(table_is_locked(&failure(code, detail)), "{code}");
        }
    }

    #[test]
    fn other_errors_are_not_taken_for_a_lock() {
        // 42501 has the low byte of SQLite's busy code.
        for (code, detail) in [
            ("42501", None),
            ("HY000", Some("MySQL error 1105")),
            ("1", None),
        ] {
            assert!(!table_is_locked(&failure(code, detail)), "{code}");
        }
        let without_server = ErrorInfo {
            kind: ErrorKind::Timeout,
            message: "slow".to_string(),
            database: None,
            identity: None,
        };
        assert!(!table_is_locked(&without_server));
    }
}
