//! Messages on a stream: the size of each on four bytes, big-endian, then its JSON.

use std::time::Duration;

use quinn::{RecvStream, SendStream};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::message::{ANSWER_LIMIT, Answer, Request};
use crate::node::RequestError;
use crate::transport::Connection;

/// Bytes read or written at once.
pub(crate) const CHUNK: usize = 256 << 10;

/// Bytes a second that a device sends at the least, on average.
const SLOWEST: u64 = 8 << 10;

/// How long a device may take to begin to answer, but for what waits for a program.
const PATIENCE: Duration = Duration::from_secs(30);

/// How long another program may take, which can ask its player first.
const PATIENCE_WITH_A_PROGRAM: Duration = Duration::from_secs(150);

#[derive(Debug, thiserror::Error)]
pub(crate) enum WireError {
    #[error("the stream ended: {0}")]
    Lost(String),
    #[error("a message of {0} bytes is too large")]
    TooLarge(usize),
    #[error("not a message: {0}")]
    Malformed(#[from] serde_json::Error),
}

impl WireError {
    pub(crate) fn lost(error: impl std::fmt::Display) -> Self {
        Self::Lost(error.to_string())
    }
}

/// How long `size` bytes may take: a device that sends them one by one holds nothing up for
/// ever.
pub(crate) fn time_for(size: u64) -> Duration {
    PATIENCE + Duration::from_secs(size / SLOWEST)
}

pub(crate) async fn send(
    stream: &mut SendStream,
    message: &impl Serialize,
    limit: usize,
) -> Result<(), WireError> {
    let text = serde_json::to_vec(message)?;
    let size = u32::try_from(text.len())
        .ok()
        .filter(|_| text.len() <= limit)
        .ok_or(WireError::TooLarge(text.len()))?;
    let sending = async {
        stream.write_all(&size.to_be_bytes()).await?;
        stream.write_all(&text).await
    };
    timeout(time_for(size.into()), sending)
        .await
        .map_err(WireError::lost)?
        .map_err(WireError::lost)
}

/// Reads the size of a message, and refuses one of more than `limit` bytes.
pub(crate) async fn receive_size(
    stream: &mut RecvStream,
    limit: usize,
) -> Result<usize, WireError> {
    let mut size = [0; 4];
    stream
        .read_exact(&mut size)
        .await
        .map_err(WireError::lost)?;
    let size = usize::try_from(u32::from_be_bytes(size)).unwrap_or(usize::MAX);
    if size <= limit {
        Ok(size)
    } else {
        Err(WireError::TooLarge(size))
    }
}

/// Reads `size` bytes. The memory for them is taken as they come, not as they are announced.
pub(crate) async fn receive_bytes(
    stream: &mut RecvStream,
    size: usize,
) -> Result<Vec<u8>, WireError> {
    let receiving = async {
        let mut bytes = Vec::new();
        while bytes.len() < size {
            let chunk = stream
                .read_chunk(size - bytes.len(), true)
                .await
                .map_err(WireError::lost)?
                .ok_or_else(|| WireError::lost("it is cut"))?;
            bytes.extend_from_slice(&chunk.bytes);
        }
        Ok(bytes)
    };
    timeout(time_for(size as u64), receiving)
        .await
        .map_err(WireError::lost)?
}

pub(crate) async fn receive<T: DeserializeOwned>(
    stream: &mut RecvStream,
    limit: usize,
) -> Result<T, WireError> {
    let size = receive_size(stream, limit).await?;
    Ok(serde_json::from_slice(&receive_bytes(stream, size).await?)?)
}

/// The text of a request. Only one at a time of those larger than `limit_at_once` is held for
/// each device.
pub(crate) async fn receive_request(
    stream: &mut RecvStream,
    limit: usize,
    limit_at_once: usize,
    large: &Semaphore,
) -> Result<Vec<u8>, WireError> {
    let size = timeout(PATIENCE, receive_size(stream, limit))
        .await
        .map_err(WireError::lost)??;
    let _turn = if size > limit_at_once {
        Some(large.acquire().await.map_err(WireError::lost)?)
    } else {
        None
    };
    receive_bytes(stream, size).await
}

/// Asks something of the device at the other end. What follows the answer is left in the
/// stream.
pub(crate) async fn ask(
    connection: &Connection,
    request: &Request,
) -> Result<(Answer, RecvStream), RequestError> {
    let patience = match request {
        Request::Ask { .. } => PATIENCE_WITH_A_PROGRAM,
        _ => PATIENCE,
    };
    let lost = |error: WireError| match error {
        WireError::Malformed(_) | WireError::TooLarge(_) => RequestError::Misunderstood,
        WireError::Lost(reason) => {
            tracing::debug!(%reason, "no answer from a device");
            RequestError::Lost
        }
    };
    let (mut sending, mut receiving) = timeout(patience, connection.streams().open_bi())
        .await
        .map_err(|_| RequestError::Lost)?
        .map_err(|_| RequestError::Lost)?;
    match send(&mut sending, request, crate::message::REQUEST_LIMIT).await {
        Err(WireError::TooLarge(_)) => return Err(RequestError::TooLarge),
        sent => sent.map_err(lost)?,
    }
    sending.finish().map_err(|_| RequestError::Lost)?;
    let size = timeout(patience, receive_size(&mut receiving, ANSWER_LIMIT))
        .await
        .map_err(|_| RequestError::Lost)?
        .map_err(lost)?;
    let text = receive_bytes(&mut receiving, size).await.map_err(lost)?;
    let answer = serde_json::from_slice(&text).map_err(|_| RequestError::Misunderstood)?;
    Ok((answer, receiving))
}
