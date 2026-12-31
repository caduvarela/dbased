//! Loading a result in portions (docs/PROJECT.md 26.1). The driver stops after a portion with
//! one more row in hand, and either ends the statement there or waits to be told what to do.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Mutex, mpsc};
use tokio_util::sync::CancellationToken;

/// How much of a result to read before stopping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Portion {
    pub rows: u64,
    /// Whether the statement may wait at the portion; otherwise it is ended there.
    pub keep_open: bool,
    /// The longest a caller keeps a statement open, for a server that has to be told.
    pub pause: Duration,
}

/// What ends a paused statement's wait.
#[derive(Debug)]
pub enum Resume {
    /// Read `rows` more of the same run. `token` cancels from here on.
    More { rows: u64, token: CancellationToken },
    /// Stop: cancel, or drain inside a transaction. `token` cancels that drain by hand.
    End { token: CancellationToken },
}

#[derive(Debug, Clone)]
pub(crate) struct PortionGate {
    pub(crate) portion: Portion,
    // @NOTE: shared only because the sink is `Clone`; one statement ever waits on it.
    resume: Arc<Mutex<mpsc::UnboundedReceiver<Resume>>>,
}

impl PortionGate {
    pub(crate) fn new(portion: Portion) -> (Self, mpsc::UnboundedSender<Resume>) {
        let (sender, receiver) = mpsc::unbounded_channel();
        let gate = Self {
            portion,
            resume: Arc::new(Mutex::new(receiver)),
        };
        (gate, sender)
    }

    /// A caller that went away ends the statement.
    pub(crate) async fn wait(&self) -> Resume {
        let resumed = self.resume.lock().await.recv().await;
        resumed.unwrap_or_else(|| Resume::End {
            token: CancellationToken::new(),
        })
    }
}
