//! Fake exact counts. A statement picks the outcome like an execution does; `sleep` and the
//! `public.sleep` table keep a count running until something cancels it.

use dbased_sql::is_countable;

use super::portions::is_slow;
use super::script::{Cue, dialect_of, parse_cue};
use super::{FakeCore, failed, unknown_connection};
use crate::{
    BrowseId, ConnectionId, ConnectionState, CountOutcome, CountTarget, DatabaseError, ErrorInfo,
    ErrorKind, Event, LocalTime, Parameters, RequestId, RowCount,
};

/// The moment every fake count was taken.
pub const COUNTED_AT: LocalTime = LocalTime {
    year: 2026,
    month: 1,
    day: 15,
    hour: 14,
    minute: 30,
};

/// A count that is still running.
pub(super) struct PendingCount {
    connection: ConnectionId,
    browse: Option<BrowseId>,
}

impl FakeCore {
    pub(super) fn count_rows(&mut self, request: RequestId, target: CountTarget) -> Vec<Event> {
        match target {
            CountTarget::Table { browse } => self.count_table(request, browse),
            CountTarget::Statement {
                connection,
                tab,
                sql,
                parameters,
            } => {
                // @NOTE: the Core ends a tab's pause to read what its session holds.
                let mut events = tab.map_or_else(Vec::new, |tab| self.end_pause(tab));
                events.extend(self.count_statement(request, connection, (&sql, &parameters)));
                events
            }
        }
    }

    pub(super) fn cancel_count(&mut self, request: RequestId) -> Vec<Event> {
        match self.counts.remove(&request) {
            Some(_) => vec![Event::RowsCounted {
                request,
                outcome: CountOutcome::Cancelled,
            }],
            None => Vec::new(),
        }
    }

    pub(super) fn cancel_counts_of(&mut self, connection: ConnectionId) -> Vec<Event> {
        self.cancel_counts_where(|count| count.connection == connection)
    }

    pub(super) fn cancel_counts_of_browse(&mut self, browse: BrowseId) -> Vec<Event> {
        self.cancel_counts_where(|count| count.browse == Some(browse))
    }

    fn cancel_counts_where(&mut self, stops: impl Fn(&PendingCount) -> bool) -> Vec<Event> {
        let mut requests: Vec<RequestId> = self
            .counts
            .iter()
            .filter(|(_, count)| stops(count))
            .map(|(request, _)| *request)
            .collect();
        requests.sort_by_key(|request| request.0);
        requests
            .into_iter()
            .flat_map(|request| self.cancel_count(request))
            .collect()
    }

    fn count_table(&mut self, request: RequestId, browse: BrowseId) -> Vec<Event> {
        let counted = match self.browse_to_count(browse) {
            Ok(counted) => counted,
            Err((kind, message)) => return vec![failed(request, kind, message)],
        };
        let Some(rows) = counted.rows else {
            let count = PendingCount {
                connection: counted.connection,
                browse: Some(browse),
            };
            self.counts.insert(request, count);
            return Vec::new();
        };
        vec![counted_event(request, rows)]
    }

    fn count_statement(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        (sql, parameters): (&str, &Parameters),
    ) -> Vec<Event> {
        let Some(known) = self.connections.iter().find(|known| known.id == connection) else {
            return vec![unknown_connection(request)];
        };
        if known.state != ConnectionState::Connected {
            return vec![super::browse::not_open(request)];
        }
        let dialect = dialect_of(known.settings.kind());
        let statement = [sql].into_iter();
        let refused = self.refuses_postgres_values;
        let refusal = super::parameters::refusal(request, parameters, dialect, refused, statement);
        if let Some(event) = refusal {
            return vec![event];
        }
        match parse_cue(sql) {
            Cue::Sleep => {
                let count = PendingCount {
                    connection,
                    browse: None,
                };
                self.counts.insert(request, count);
                Vec::new()
            }
            Cue::Fail { position } => vec![syntax_error(request, position)],
            Cue::Select { .. } if is_slow(sql) => {
                let count = PendingCount {
                    connection,
                    browse: None,
                };
                self.counts.insert(request, count);
                Vec::new()
            }
            _ if !is_countable(sql, dialect) => vec![failed(
                request,
                ErrorKind::Unsupported,
                "only one query that reads and changes nothing can be counted",
            )],
            Cue::Select { rows } => vec![counted_event(request, rows)],
            Cue::Other => vec![counted_event(request, 1)],
        }
    }
}

fn counted_event(request: RequestId, rows: u64) -> Event {
    let count = RowCount {
        rows,
        counted_at: COUNTED_AT,
    };
    Event::RowsCounted {
        request,
        outcome: CountOutcome::Counted(count),
    }
}

fn syntax_error(request: RequestId, position: u32) -> Event {
    let message = "syntax error";
    let database = DatabaseError {
        sqlstate: "42601".to_string(),
        message: message.to_string(),
        detail: None,
        hint: None,
        position: Some(position),
    };
    Event::RequestFailed {
        request,
        error: ErrorInfo {
            database: Some(database),
            ..super::error_info(ErrorKind::Database, message)
        },
    }
}
