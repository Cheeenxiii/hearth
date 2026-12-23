//! The system bus, as the shell's D-Bus clients reach it.

use std::io;
use std::pin::pin;
use std::time::Duration;

use async_io::Timer;
use futures_util::future::{self, Either};
use zbus::Connection;
use zbus::connection::Builder;

/// The longest wait for the bus, and for the answer to a call.
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// Between two attempts to follow a service.
pub(crate) const RECONNECT_AFTER: Duration = Duration::from_secs(1);

/// A connection whose calls wait at most [`CALL_TIMEOUT`] for their answer.
pub(crate) async fn system() -> zbus::Result<Connection> {
    system_waiting(Some(CALL_TIMEOUT)).await
}

/// A connection whose calls wait at most `answer_timeout` for their answer, or
/// as long as it takes.
pub(crate) async fn system_waiting(answer_timeout: Option<Duration>) -> zbus::Result<Connection> {
    let builder = Builder::system();
    let builder = match answer_timeout {
        Some(timeout) => builder.method_timeout(timeout),
        None => builder,
    };
    within(CALL_TIMEOUT, builder.build()).await
}

/// Gives up `work` after `limit`.
pub(crate) async fn within<T>(
    limit: Duration,
    work: impl Future<Output = zbus::Result<T>>,
) -> zbus::Result<T> {
    match future::select(pin!(work), Timer::after(limit)).await {
        Either::Left((result, _)) => result,
        Either::Right(_) => Err(io::Error::from(io::ErrorKind::TimedOut).into()),
    }
}

#[cfg(test)]
mod tests {
    use async_io::block_on;

    use super::*;

    #[test]
    fn work_that_never_ends_is_given_up() {
        let work = future::pending::<zbus::Result<()>>();
        assert!(block_on(within(Duration::from_millis(1), work)).is_err());
    }
}
