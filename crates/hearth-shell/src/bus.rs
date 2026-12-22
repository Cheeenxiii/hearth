//! Connections to the system bus.

use std::io;
use std::pin::pin;
use std::time::Duration;

use async_io::Timer;
use futures_util::future::{self, Either};
use zbus::Connection;
use zbus::connection::Builder;

/// The longest wait for the bus, and for the answer to a call.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// Between two attempts to follow a service.
pub const RECONNECT_AFTER: Duration = Duration::from_secs(1);

pub async fn system() -> zbus::Result<Connection> {
    connect(Some(CALL_TIMEOUT)).await
}

/// The system bus, where the answer to a call takes `answer_timeout` at most.
pub async fn connect(answer_timeout: Option<Duration>) -> zbus::Result<Connection> {
    let builder = Builder::system();
    let builder = match answer_timeout {
        Some(timeout) => builder.method_timeout(timeout),
        None => builder,
    };
    within(CALL_TIMEOUT, builder.build()).await
}

/// Gives up `work` after `limit`.
pub async fn within<T>(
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
