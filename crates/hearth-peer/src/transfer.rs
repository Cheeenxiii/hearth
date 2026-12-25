//! Receiving a save or a game: what the store lacks of it, file by file, from one device.
//!
//! The store says from where each file goes on, so what a cut left is taken up again at the
//! next connection, with whichever device has the same item. The store alone says that a file
//! is whole, and puts the item in place once all are.

use std::fs::File;
use std::io::{self, Write as _};
use std::sync::Arc;

use quinn::RecvStream;
use tokio::sync::watch;
use tokio::time::{Instant, timeout_at};

use crate::hub::{Hub, raised};
use crate::message::{Answer, Request};
use crate::node::RequestError;
use crate::session::Session;
use crate::store::{Item, MissingFile, Offer, Reception, StoreError};
use crate::wire::{self, CHUNK, time_for};

#[derive(Debug, thiserror::Error)]
pub(crate) enum Failure {
    /// The connection, or the other device, stopped in the middle.
    #[error("the transfer was cut")]
    Cut,
    #[error("the transfer was stopped here")]
    Stopped,
    #[error("the other device has it no more")]
    Gone,
    #[error("no room left")]
    NoRoom,
    #[error("this device does not take it")]
    Refused,
    /// Twice, so it is so there.
    #[error("the other device gives damaged files")]
    Damaged,
    #[error(transparent)]
    Store(StoreError),
}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NoRoom => Self::NoRoom,
            StoreError::Damaged => Self::Damaged,
            StoreError::Io(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
                ) =>
            {
                Self::NoRoom
            }
            error => Self::Store(error),
        }
    }
}

impl From<RequestError> for Failure {
    fn from(error: RequestError) -> Self {
        tracing::debug!(%error, "a transfer ends");
        Self::Cut
    }
}

/// How far a transfer is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Step {
    /// Bytes that are here, of all those of the item.
    Copying {
        received: u64,
        size: u64,
    },
    Installing,
}

/// What a device gives of `item`; `None` when it has it no more.
pub(crate) async fn offer(session: &Session, item: &Item) -> Result<Option<Offer>, Failure> {
    match wire::ask(&session.connection, &Request::Offer(item.clone()))
        .await?
        .0
    {
        Answer::Offer(Some(offer)) if offer.item() == *item => Ok(Some(offer)),
        Answer::Offer(None) | Answer::Gone | Answer::Refused | Answer::Unsupported => Ok(None),
        _ => Err(Failure::Cut),
    }
}

/// Brings `item` from the device of `session`. False when it was here already. It stops soon
/// after `stop` is true, and never while the store is at work.
pub(crate) async fn bring(
    hub: &Arc<Hub>,
    session: &Session,
    item: &Item,
    stop: &mut watch::Receiver<bool>,
    report: &mut (dyn FnMut(Step) + Send),
) -> Result<bool, Failure> {
    let _turn = tokio::select! {
        turn = hub.turn(item) => turn,
        () = raised(stop) => return Err(Failure::Stopped),
    };
    let offered = tokio::select! {
        offered = offer(session, item) => offered?.ok_or(Failure::Gone)?,
        () = raised(stop) => return Err(Failure::Stopped),
    };
    let size = {
        let contents = match &offered {
            Offer::Save(offer) => &offer.contents,
            Offer::Game(offer) => &offer.contents,
        };
        let sizes = contents.files().into_iter().map(|(_, size)| size);
        sizes.fold(0, u64::saturating_add)
    };
    let from = session.peer.key;
    let missing = match hub
        .store(move |store| store.receive(&from, offered))
        .await?
    {
        Reception::Missing(missing) => missing,
        Reception::AlreadyHere => return Ok(false),
        Reception::NoRoom => return Err(Failure::NoRoom),
        Reception::Refused => return Err(Failure::Refused),
    };
    let lacking = missing
        .iter()
        .map(|file| file.size.saturating_sub(file.held))
        .fold(0, u64::saturating_add);
    let mut received = size.saturating_sub(lacking);
    report(Step::Copying { received, size });
    for file in missing {
        bring_file(hub, session, item, &file, stop, &mut |more| {
            received = received.saturating_add_signed(more);
            report(Step::Copying { received, size });
        })
        .await?;
    }
    report(Step::Installing);
    let of = item.clone();
    hub.store(move |store| store.commit(&of)).await?;
    Ok(true)
}

/// Brings one file, again from its beginning if it is damaged. `more` hears of the bytes
/// received, and of those that are lost.
async fn bring_file(
    hub: &Arc<Hub>,
    session: &Session,
    item: &Item,
    file: &MissingFile,
    stop: &mut watch::Receiver<bool>,
    more: &mut (dyn FnMut(i64) + Send),
) -> Result<(), Failure> {
    let mut held = file.held.min(file.size);
    for _ in 0..2 {
        // One that was cut after its last byte only waits for its check. An empty one is made.
        if held < file.size || held == 0 {
            fill(hub, session, item, file, held, stop, more).await?;
        }
        let (of, digest) = (item.clone(), file.digest);
        match hub.store(move |store| store.received(&of, &digest)).await {
            Err(StoreError::Damaged) => {
                more(i64::try_from(file.size).map_or(i64::MIN, |size| -size));
                held = 0;
            }
            received => return Ok(received?),
        }
    }
    Err(Failure::Damaged)
}

/// Writes the bytes of a file from `held` to its end.
async fn fill(
    hub: &Arc<Hub>,
    session: &Session,
    item: &Item,
    file: &MissingFile,
    held: u64,
    stop: &mut watch::Receiver<bool>,
    more: &mut (dyn FnMut(i64) + Send),
) -> Result<(), Failure> {
    let request = Request::File {
        item: item.clone(),
        digest: file.digest,
        offset: held,
    };
    let mut left = file.size - held;
    let (of, digest) = (item.clone(), file.digest);
    if left == 0 {
        hub.store(move |store| store.sink(&of, &digest)).await?;
        return Ok(());
    }
    // It only ends the waits for the other device: whoever receives this file next must not
    // find a write that goes on.
    let end = Instant::now() + time_for(left);
    let (answer, mut stream) = tokio::select! {
        asked = wire::ask(&session.connection, &request) => asked?,
        () = raised(stop) => return Err(Failure::Stopped),
    };
    match answer {
        Answer::Bytes(length) if length == left => {}
        Answer::Bytes(_) => return Err(Failure::Damaged),
        Answer::Gone | Answer::Refused => return Err(Failure::Gone),
        _ => return Err(Failure::Cut),
    }
    let mut sink = hub.store(move |store| store.sink(&of, &digest)).await?;
    while left > 0 {
        let wanted = usize::try_from(left).map_or(CHUNK, |left| left.min(CHUNK));
        let bytes = tokio::select! {
            bytes = timeout_at(end, read(&mut stream, wanted)) => {
                bytes.map_err(|_| Failure::Cut)?
            }
            () = raised(stop) => return Err(Failure::Stopped),
        };
        // What came before a cut is kept.
        let count = bytes.len();
        sink = write(hub, sink, bytes).await?;
        more(i64::try_from(count).unwrap_or(i64::MAX));
        left -= count as u64;
        if count < wanted {
            return Err(Failure::Cut);
        }
    }
    Ok(())
}

/// Reads `wanted` bytes, or those that come before the stream ends.
async fn read(stream: &mut RecvStream, wanted: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(wanted);
    while bytes.len() < wanted {
        match stream.read_chunk(wanted - bytes.len(), true).await {
            Ok(Some(chunk)) => bytes.extend_from_slice(&chunk.bytes),
            Ok(None) | Err(_) => break,
        }
    }
    bytes
}

async fn write(hub: &Hub, mut sink: File, bytes: Vec<u8>) -> Result<File, Failure> {
    let written = hub.blocking(move || {
        sink.write_all(&bytes)?;
        Ok(sink)
    });
    Ok(written.await?)
}
