//! What carries a driver's connections when they do not go to the server directly
//! (docs/PROJECT.md 28.5 and 28.6).

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;

use crate::CoreError;
use crate::ssh::{Endpoint, SshError, Tunnel};

#[async_trait]
pub trait Carrier: fmt::Debug + Send + Sync {
    /// Where the driver connects instead of to the server.
    fn endpoint(&self) -> &Endpoint;
    /// Why the last connection through here failed, which the driver could not see.
    fn failure(&self) -> Option<SshError>;
    /// Whether nothing will ever pass again.
    fn is_lost(&self) -> bool;
    /// Resolves when `is_lost` may have changed; closing does too.
    fn loss(&self) -> BoxFuture<'static, ()>;
    async fn close(&self);
}

#[async_trait]
impl Carrier for Tunnel {
    fn endpoint(&self) -> &Endpoint {
        Tunnel::endpoint(self)
    }

    fn failure(&self) -> Option<SshError> {
        Tunnel::failure(self)
    }

    fn is_lost(&self) -> bool {
        Tunnel::is_lost(self)
    }

    fn loss(&self) -> BoxFuture<'static, ()> {
        Tunnel::loss(self).boxed()
    }

    async fn close(&self) {
        Tunnel::close(self).await;
    }
}

/// The error to show for a failed connection: the tunnel's own, when it is what failed. What
/// the server itself answered is kept.
pub(crate) fn explain<T>(
    carrier: &Option<Arc<dyn Carrier>>,
    outcome: Result<T, CoreError>,
) -> Result<T, CoreError> {
    let Err(error) = outcome else {
        return outcome;
    };
    let may_be_the_way = matches!(
        error,
        CoreError::Connection(_)
            | CoreError::Protocol(_)
            | CoreError::Tls(_)
            | CoreError::Timeout(_)
            | CoreError::ConnectTimeout(_)
    );
    let failure = carrier
        .as_ref()
        .filter(|_| may_be_the_way)
        .and_then(|carrier| carrier.failure());
    Err(failure.map_or(error, CoreError::from))
}

/// What `Driver::lost` answers for a carried driver.
pub(super) fn lost(carrier: &Option<Arc<dyn Carrier>>) -> Option<CoreError> {
    let carrier = carrier.as_ref().filter(|carrier| carrier.is_lost())?;
    let failure = carrier
        .failure()
        .unwrap_or_else(|| SshError::Lost("the connection was closed".to_owned()));
    Some(failure.into())
}

pub(super) async fn close(carrier: &Option<Arc<dyn Carrier>>) {
    if let Some(carrier) = carrier {
        carrier.close().await;
    }
}
