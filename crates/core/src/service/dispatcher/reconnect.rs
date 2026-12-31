//! What the user asks for on a connection whose tunnel dropped: it connects once and is served
//! then (docs/PROJECT.md 28.6 and Part 31). Runs have their own way, `waiting_executes`.

use dbased_commands::{BrowseId, Command, ConnectionId, ConnectionState, CountTarget, RequestId};

use super::opening::Sources;
use super::{Dispatcher, abandoned_attempt};
use crate::CoreError;

impl Dispatcher {
    /// Gives the command back unless it has to wait for a reconnect. Nothing was sent for it,
    /// so it runs once.
    pub(super) async fn hold_for_reconnect(&mut self, command: Command) -> Option<Command> {
        let Some((_, connection)) = self.asked_by_the_user(&command) else {
            return Some(command);
        };
        let Some(entry) = self.connections.get_mut(&connection) else {
            return Some(command);
        };
        if !entry.dropped || entry.driver.is_some() {
            return Some(command);
        }
        entry.waiting_commands.push(command);
        if entry.state == ConnectionState::Disconnected {
            self.begin_connect(connection, None, Sources::saved()).await;
        }
        None
    }

    /// The request and connection of a command that is worth a connect. What the app asks for
    /// by itself, such as the names for the search, is not.
    fn asked_by_the_user(&self, command: &Command) -> Option<(RequestId, ConnectionId)> {
        let of_browse = |browse: &BrowseId| Some(self.browses.get(browse)?.connection);
        Some(match command {
            Command::LoadChildren {
                request,
                connection,
                ..
            }
            | Command::LoadDetails {
                request,
                connection,
                ..
            }
            | Command::OpenBrowse {
                request,
                connection,
                ..
            }
            | Command::Export {
                request,
                connection,
                ..
            }
            | Command::CountRows {
                request,
                target: CountTarget::Statement { connection, .. },
            } => (*request, *connection),
            Command::BrowseMore { request, browse }
            | Command::ExportBrowse {
                request, browse, ..
            }
            | Command::ApplyChanges {
                request, browse, ..
            }
            | Command::CountRows {
                request,
                target: CountTarget::Table { browse },
            } => (*request, of_browse(browse)?),
            Command::LoadMore { request, tab, .. } => (*request, self.tabs.get(tab)?.connection),
            _ => return None,
        })
    }

    pub(super) async fn fail_commands(&self, waiting: Vec<Command>, error: &CoreError) {
        for command in waiting {
            if let Some((request, _)) = self.asked_by_the_user(&command) {
                self.fail(request, error).await;
            }
        }
    }

    /// Ends a waiting command that the user no longer wants.
    pub(super) async fn drop_waiting(&mut self, unwanted: &Command) {
        let is_unwanted = |command: &Command| match unwanted {
            Command::CancelExport { request } | Command::CancelCount { request } => {
                matches!(command, Command::Export { request: waiting, .. }
                    | Command::ExportBrowse { request: waiting, .. }
                    | Command::CountRows { request: waiting, .. } if waiting == request)
            }
            Command::CancelBrowse { request } => {
                matches!(command, Command::OpenBrowse { request: waiting, .. }
                    | Command::BrowseMore { request: waiting, .. } if waiting == request)
            }
            Command::Cancel { request, .. } => {
                matches!(command, Command::LoadMore { request: waiting, .. } if waiting == request)
            }
            Command::CloseBrowse { browse } => {
                matches!(command, Command::OpenBrowse { browse: waiting, .. }
                    | Command::BrowseMore { browse: waiting, .. } if waiting == browse)
            }
            _ => false,
        };
        let mut dropped = Vec::new();
        for entry in self.connections.values_mut() {
            dropped.extend(
                entry
                    .waiting_commands
                    .extract_if(.., |held| is_unwanted(held)),
            );
        }
        let why = match unwanted {
            Command::CancelBrowse { .. } => CoreError::BrowseCancelled,
            _ => abandoned_attempt(),
        };
        self.fail_commands(dropped, &why).await;
    }
}
