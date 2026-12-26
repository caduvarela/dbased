//! The session has its own task, so a slow sync never delays a query or a cancel in the
//! dispatcher. It takes one job at a time, in the order sent.

use std::sync::{Arc, Mutex};

use async_channel::Sender;
use dbased_commands::{Event, RequestId, SavedText, SessionLayout, StorageProblem};
use tokio::sync::mpsc::UnboundedReceiver;

use super::ConnectionStore;
use super::error_info::error_info;
use crate::CoreError;
use crate::session::SessionStore;

pub(super) enum SessionJob {
    Save {
        request: RequestId,
        layout: Box<SessionLayout>,
        texts: Vec<SavedText>,
    },
    SetSaving {
        request: RequestId,
        enabled: bool,
    },
}

type SharedSession = Arc<Mutex<Option<SessionStore>>>;

/// Ends when the dispatcher drops its sender, after every job it had sent.
pub(super) async fn run_session(
    mut jobs: UnboundedReceiver<SessionJob>,
    session: Option<SessionStore>,
    config: Arc<ConnectionStore>,
    events: Sender<Event>,
) {
    let session: SharedSession = Arc::new(Mutex::new(session));
    while let Some(job) = jobs.recv().await {
        let (request, outcome) = run_job(job, session.clone(), config.clone()).await;
        let event = match outcome {
            Ok(()) => Event::RequestCompleted { request },
            Err(error) => Event::RequestFailed {
                request,
                error: error_info(&error),
            },
        };
        events.send(event).await.ok();
    }
}

async fn run_job(
    job: SessionJob,
    session: SharedSession,
    config: Arc<ConnectionStore>,
) -> (RequestId, Result<(), CoreError>) {
    let request = match &job {
        SessionJob::Save { request, .. } | SessionJob::SetSaving { request, .. } => *request,
    };
    let work = tokio::task::spawn_blocking(move || {
        let mut session = session
            .lock()
            .map_err(|_| CoreError::Internal("the session store is poisoned".to_owned()))?;
        let without_store = || CoreError::SessionStorage {
            problem: StorageProblem::NoDirectory,
            context: "the session has no storage".to_owned(),
        };
        match job {
            SessionJob::Save { layout, texts, .. } => session
                .as_mut()
                .ok_or_else(without_store)?
                .save(&layout, &texts),
            // @NOTE: the setting is written first, so a failure there deletes nothing.
            SessionJob::SetSaving { enabled, .. } => {
                config.set_session_restore(enabled)?;
                session
                    .as_mut()
                    .ok_or_else(without_store)?
                    .set_saving(enabled)
            }
        }
    });
    let outcome = work.await.unwrap_or_else(|error| {
        Err(CoreError::Internal(format!(
            "saving the session failed: {error}"
        )))
    });
    (request, outcome)
}
