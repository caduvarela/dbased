//! A connected tab, for tests that run a query, copy from its result or export it, and run the
//! text back.

use std::path::Path;

use dbased_commands::{
    Command, ConnectionId, ConnectionSettings, CopiedText, CopyFormat, CopyNote, CopyOutcome,
    CopySelection, Event, ExecuteTarget, ExecutionStatus, ExportFormat, PasswordSource,
    PasswordUpdate, ResultId, TabId, Value,
};

use super::rig::Rig;

const TAB: TabId = TabId(1);

pub struct CopyTab {
    rig: Rig,
    connection: ConnectionId,
}

/// One query and the table its copied `INSERT` must name, with the columns it must list.
pub struct Case {
    pub query: &'static str,
    pub table: String,
    pub columns: Vec<String>,
}

impl CopyTab {
    pub async fn open(settings: ConnectionSettings, password: PasswordSource) -> Self {
        let mut rig = Rig::start().await;
        let id = rig.save(settings, PasswordUpdate::Keep).await;
        let events = rig
            .ask(|request| Command::Connect {
                request,
                id,
                password,
                ssh_secret: PasswordSource::Saved,
            })
            .await;
        assert!(
            matches!(events.last(), Some(Event::RequestCompleted { .. })),
            "{events:?}"
        );
        rig.send(Command::OpenTab {
            tab: TAB,
            connection: id,
        })
        .await;
        Self {
            rig,
            connection: id,
        }
    }

    /// Exports one statement from the tab and returns every event of the export.
    pub async fn export(&mut self, sql: &str, path: &Path, format: ExportFormat) -> Vec<Event> {
        let connection = self.connection;
        let sql = sql.to_owned();
        let path = path.to_owned();
        self.rig
            .ask(|request| Command::Export {
                parameters: dbased_commands::Parameters::AsWritten,
                request,
                connection,
                tab: Some(TAB),
                sql,
                path,
                format,
                confirmed: false,
            })
            .await
    }

    /// Exports, cancels once rows are flowing and returns the events from then on.
    pub async fn cancel_export(
        &mut self,
        sql: &str,
        path: &Path,
        format: ExportFormat,
    ) -> Vec<Event> {
        let request = self.rig.request_id();
        self.rig
            .send(Command::Export {
                parameters: dbased_commands::Parameters::AsWritten,
                request,
                connection: self.connection,
                tab: Some(TAB),
                sql: sql.to_owned(),
                path: path.to_owned(),
                format,
                confirmed: false,
            })
            .await;
        self.rig
            .until(|event| matches!(event, Event::ExportProgress { .. }))
            .await;
        self.rig
            .request(Command::CancelExport { request }, request)
            .await
    }

    /// The name `LoadSourceTable` offers for a result.
    pub async fn source_table(&mut self, result: ResultId) -> Option<String> {
        let events = self
            .rig
            .ask(|request| Command::LoadSourceTable { request, result })
            .await;
        match events.last() {
            Some(Event::SourceTableLoaded { table, .. }) => table.clone(),
            other => panic!("no source table answer: {other:?}"),
        }
    }

    /// Runs a script that must succeed and returns the result of its first statement.
    pub async fn execute(&mut self, script: &str) -> ResultId {
        let request = self.rig.request_id();
        let command = Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            tab: TAB,
            script: script.to_owned(),
            target: ExecuteTarget::All,
            confirmed: true,
        };
        let events = self.rig.request(command, request).await;
        assert!(
            matches!(
                events.last(),
                Some(Event::ExecutionFinished {
                    status: ExecutionStatus::Completed,
                    ..
                })
            ),
            "{script}: {events:?}"
        );
        ResultId {
            request,
            statement: 0,
        }
    }

    pub async fn query(&mut self, sql: &str) -> (ResultId, Vec<Vec<Value>>) {
        let result = self.execute(sql).await;
        self.rig
            .send(Command::FetchRows {
                result,
                start: 0,
                count: 1_000,
                whole: true,
            })
            .await;
        let mut events = self
            .rig
            .until(|event| matches!(event, Event::RowsWindow { .. }))
            .await;
        let Some(Event::RowsWindow { rows, .. }) = events.pop() else {
            panic!("no rows of {sql}");
        };
        (result, rows)
    }

    /// Copies the first `rows` rows of the given columns.
    pub async fn copy(
        &mut self,
        result: ResultId,
        columns: Vec<u32>,
        rows: usize,
        format: CopyFormat,
    ) -> CopiedText {
        let selection = CopySelection {
            rows: std::iter::once(0..rows as u64).collect(),
            columns,
            staged: Vec::new(),
        };
        let events = self
            .rig
            .ask(|request| Command::CopyRows {
                request,
                result,
                selection,
                format,
            })
            .await;
        match events.last() {
            Some(Event::RowsCopied {
                outcome: CopyOutcome::Ready(copied),
                ..
            }) => copied.clone(),
            other => panic!("nothing was copied: {other:?}"),
        }
    }

    /// Copies all of `table` as `INSERT`s, runs them into the empty `copy` and compares both.
    /// `named` and `copy_named` are the tables as the copied text writes them.
    pub async fn round_trip(&mut self, table: (&str, &str), copy: (&str, &str)) -> CopiedText {
        let (table, named) = table;
        let (copy, copy_named) = copy;
        let (result, original) = self
            .query(&format!("SELECT * FROM {table} ORDER BY id"))
            .await;
        let columns = (0..original[0].len() as u32).collect();
        let copied = self
            .copy(result, columns, original.len(), CopyFormat::SqlInsert)
            .await;
        assert!(
            !copied.notes.contains(&CopyNote::NoSingleTable),
            "{}",
            copied.text
        );
        let retargeted = copied.text.replace(
            &format!("INSERT INTO {named} "),
            &format!("INSERT INTO {copy_named} "),
        );
        assert_ne!(retargeted, copied.text, "{}", copied.text);
        self.execute(&retargeted).await;
        let (_, back) = self
            .query(&format!("SELECT * FROM {copy} ORDER BY id"))
            .await;
        assert_eq!(back, original, "{}", copied.text);
        copied
    }

    /// The `IN` list of each column of `keys` finds the rows it came from.
    pub async fn in_lists_find_their_rows(&mut self, table: &str, keys: &[&str]) {
        for key in keys {
            let select = format!("SELECT {key} FROM {table} WHERE {key} IS NOT NULL");
            let (result, rows) = self.query(&select).await;
            let list = self
                .copy(result, vec![0], rows.len(), CopyFormat::SqlInList)
                .await
                .text;
            let (_, found) = self
                .query(&format!("SELECT {key} FROM {table} WHERE {key} IN {list}"))
                .await;
            assert_eq!(found.len(), rows.len(), "{key} IN {list}");
        }
    }

    /// The first line of the `INSERT` of a query up to its values, comments left out.
    pub async fn insert_head(&mut self, result: ResultId, columns: u32, rows: usize) -> String {
        let columns = (0..columns).collect();
        let copied = self
            .copy(result, columns, rows, CopyFormat::SqlInsert)
            .await;
        let statement = copied
            .text
            .lines()
            .find(|line| line.starts_with("INSERT INTO "))
            .unwrap_or_else(|| panic!("no INSERT in {}", copied.text));
        let head = statement.split(" VALUES (").next().unwrap_or(statement);
        let unknown = head.starts_with("INSERT INTO <table> ");
        assert_eq!(
            copied.notes.contains(&CopyNote::NoSingleTable),
            unknown,
            "{head}"
        );
        head.to_owned()
    }

    /// Every case names the table it must, and never another.
    pub async fn check(&mut self, cases: &[Case], quote: char) {
        let mut wrong = Vec::new();
        for case in cases {
            let (result, rows) = self.query(case.query).await;
            let width = rows.first().map_or(0, Vec::len) as u32;
            let head = self.insert_head(result, width, rows.len()).await;
            let columns: Vec<String> = case
                .columns
                .iter()
                .map(|column| format!("{quote}{column}{quote}"))
                .collect();
            let expected = format!("INSERT INTO {} ({})", case.table, columns.join(", "));
            if head != expected {
                wrong.push(format!("{}: {head}, expected {expected}", case.query));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    pub async fn close(self) {
        self.rig.close().await;
    }
}

pub fn case(query: &'static str, table: &str, columns: &[&str]) -> Case {
    Case {
        query,
        table: table.to_owned(),
        columns: columns.iter().map(|column| (*column).to_owned()).collect(),
    }
}
