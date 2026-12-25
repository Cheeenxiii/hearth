//! Answering the other devices, each by the rights that follow from what it is at that
//! moment.
//!
//! | | Console | Home service | Application | Friend's console |
//! |---|---|---|---|---|
//! | The list of devices | whole | whole | consoles and home services | |
//! | Players, saves, lists of games, files | yes | yes | | the games it was offered |
//! | Sending a game here | yes | yes | | yes |
//! | Removing a game | yes | | | |
//! | Asking a program | yes | yes | yes | yes |

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::sync::Arc;
use std::time::Duration;

use quinn::{RecvStream, SendStream, VarInt};
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::devices::{DeviceKind, Statements};
use crate::hub::{Hub, Peer, Role};
use crate::message::{
    ANSWER_LIMIT, ASK_LIMIT, Answer, COVER_LIMIT, REQUEST_LIMIT, Request, SERVICE_LIMIT,
};
use crate::node::Part;
use crate::session::Session;
use crate::store::{Item, StoreError, StoreResult};
use crate::transport::Closing;
use crate::wire::{self, CHUNK, WireError, time_for};

/// How long a request waits for the lists of devices to be exchanged.
const PATIENCE: Duration = Duration::from_secs(20);

/// Bytes of a request that many of may be read at once.
const SMALL: usize = 2 * ASK_LIMIT;

/// What follows an answer in its stream.
enum Body {
    Nothing,
    Bytes(Vec<u8>),
    /// The end of a file, of this length, for this item.
    File(File, u64, Item),
}

impl From<Answer> for (Answer, Body) {
    fn from(answer: Answer) -> Self {
        (answer, Body::Nothing)
    }
}

/// The stream of an answer. Left before its end, for any reason, it says so: otherwise what
/// was written would go on, and end as if it were whole.
struct Sending {
    stream: SendStream,
    is_whole: bool,
}

impl Sending {
    fn finish(mut self) -> Result<(), WireError> {
        self.is_whole = true;
        self.stream.finish().map_err(WireError::lost)
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        if !self.is_whole {
            // It fails once the connection has ended, which says the same.
            let _is_told = self.stream.reset(VarInt::from_u32(0));
        }
    }
}

/// Answers the requests of the other end until the connection ends.
pub(crate) async fn serve(hub: Arc<Hub>, session: Arc<Session>) {
    let places = hub.answering(&session.peer.key);
    let large = Arc::new(Semaphore::new(1));
    loop {
        let Ok(place) = places.clone().acquire_owned().await else {
            return;
        };
        let Ok((sending, receiving)) = session.connection.streams().accept_bi().await else {
            return;
        };
        let (host, session, large) = (hub.clone(), session.clone(), large.clone());
        hub.spawn(async move {
            let sending = Sending {
                stream: sending,
                is_whole: false,
            };
            match reply(&host, &session, &large, sending, receiving).await {
                Ok(()) => {}
                Err(WireError::Lost(error)) => tracing::debug!(%error, "an answer was cut"),
                Err(error) => {
                    tracing::warn!(%error, device = %session.peer.key, "a device misbehaves");
                    session.connection.close(Closing::Misbehaved);
                }
            }
            drop(place);
        });
    }
}

async fn reply(
    hub: &Arc<Hub>,
    session: &Session,
    large: &Semaphore,
    mut sending: Sending,
    mut receiving: RecvStream,
) -> Result<(), WireError> {
    let text = wire::receive_request(&mut receiving, REQUEST_LIMIT, SMALL, large).await?;
    let (answer, body) = match Request::read(&text)? {
        Some(request) => answer(hub, session, request).await.unwrap_or_else(|error| {
            tracing::warn!(%error, "cannot answer a device");
            Answer::Failed.into()
        }),
        None => Answer::Unsupported.into(),
    };
    match wire::send(&mut sending.stream, &answer, ANSWER_LIMIT).await {
        // Nothing of it was sent.
        Err(WireError::TooLarge(size)) => {
            tracing::warn!(size, "an answer is too large");
            wire::send(&mut sending.stream, &Answer::Failed, ANSWER_LIMIT).await?;
        }
        sent => sent?,
    }
    match body {
        Body::Nothing => {}
        Body::Bytes(bytes) => timeout(
            time_for(bytes.len() as u64),
            sending.stream.write_all(&bytes),
        )
        .await
        .map_err(WireError::lost)?
        .map_err(WireError::lost)?,
        Body::File(file, length, item) => {
            timeout(
                time_for(length),
                send_file(hub, &mut sending.stream, file, length, &item),
            )
            .await
            .map_err(WireError::lost)??;
        }
    }
    sending.finish()
}

async fn send_file(
    hub: &Hub,
    stream: &mut SendStream,
    mut file: File,
    mut left: u64,
    item: &Item,
) -> Result<(), WireError> {
    // Saves go before games, also those of the same moment.
    let priority = if matches!(item, Item::Save(_)) {
        -1
    } else {
        -2
    };
    stream.set_priority(priority).map_err(WireError::lost)?;
    while left > 0 {
        if matches!(item, Item::Game(_)) && hub.jobs.are_held() {
            return Err(WireError::lost("a game in front uses the network"));
        }
        let wanted = usize::try_from(left).map_or(CHUNK, |left| left.min(CHUNK));
        let read = hub.blocking(move || {
            let mut bytes = Vec::with_capacity(wanted);
            (&mut file).take(wanted as u64).read_to_end(&mut bytes)?;
            Ok((file, bytes))
        });
        let (back, bytes) = read.await.map_err(WireError::lost)?;
        if bytes.len() < wanted {
            return Err(WireError::lost("a file became shorter"));
        }
        file = back;
        left -= bytes.len() as u64;
        stream.write_all(&bytes).await.map_err(WireError::lost)?;
    }
    Ok(())
}

async fn answer(
    hub: &Arc<Hub>,
    session: &Session,
    request: Request,
) -> StoreResult<(Answer, Body)> {
    let is_first = matches!(request, Request::Devices(_) | Request::Changed);
    if !is_first && timeout(PATIENCE, session.meeting()).await.is_err() {
        return Ok(Answer::Failed.into());
    }
    // Looked up after the wait: the device may just have been removed.
    let Some(peer) = hub.peer(&session.connection.peer) else {
        return Ok(Answer::Refused.into());
    };
    if !may_ask(hub, &peer, &request) {
        return Ok(Answer::Refused.into());
    }
    let answer = match request {
        Request::Changed => {
            session.look();
            Answer::Done
        }
        Request::Devices(statements) => learn_devices(hub, session, statements).await?,
        Request::Overview => Answer::Overview(hub.store(|store| store.overview()).await?),
        Request::Players => Answer::Players(hub.store(|store| store.players()).await?),
        Request::Marks => Answer::Marks(hub.store(|store| store.marks()).await?),
        Request::Layouts => Answer::Layouts(hub.store(|store| store.layouts()).await?),
        Request::Saves => Answer::Saves(hub.store(|store| store.saves()).await?),
        Request::EarlierSaves(of) => {
            Answer::EarlierSaves(hub.store(move |store| store.earlier_saves(&of)).await?)
        }
        Request::Games(device) => {
            Answer::Games(hub.store(move |store| store.games(&device)).await?)
        }
        Request::Wanted => Answer::Wanted(hub.store(|store| store.wanted()).await?),
        Request::Offer(Item::Game(_)) if hub.jobs.are_held() => Answer::Failed,
        Request::Offer(item) => Answer::Offer(hub.store(move |store| store.offer(&item)).await?),
        Request::File {
            item,
            digest,
            offset,
        } => {
            let of = item.clone();
            let opened = hub.store(move |store| {
                let mut file = store.source(&of, &digest)?;
                let length = file.metadata()?.len().checked_sub(offset);
                file.seek(SeekFrom::Start(offset))?;
                Ok(length.map(|length| (file, length)))
            });
            return Ok(match opened.await {
                Ok(Some((file, length))) => (Answer::Bytes(length), Body::File(file, length, item)),
                Ok(None) | Err(StoreError::Gone) => Answer::Gone.into(),
                Err(error) => return Err(error),
            });
        }
        Request::Cover { game, size } => {
            let cover = hub.store(move |store| store.cover(&game, size)).await?;
            return Ok(match cover {
                Some(image) if image.len() as u64 <= COVER_LIMIT => {
                    (Answer::Bytes(image.len() as u64), Body::Bytes(image))
                }
                _ => Answer::Gone.into(),
            });
        }
        Request::TakeGame(game) => {
            let of = game.clone();
            let is_taken = hub
                .store(move |store| store.take_game(&peer.key, &of))
                .await?;
            if is_taken {
                let only = (peer.role == Role::Friend).then_some(peer.key);
                hub.jobs.fetch(hub, game, only);
            }
            yes_or_no(is_taken)
        }
        Request::KeepsGame(game) => {
            yes_or_no(hub.store(move |store| store.keeps_game(&game)).await?)
        }
        Request::RemoveGame(game) => {
            yes_or_no(hub.store(move |store| store.remove_game(&game)).await?)
        }
        Request::Ask { service, body } => {
            if service.len() > SERVICE_LIMIT || body.len() > ASK_LIMIT {
                return Ok(Answer::Refused.into());
            }
            let services = hub.services.clone();
            let told = hub
                .blocking(move || Ok(services.answer(&peer.key, &service, &body)))
                .await?;
            match told {
                Some(text) if text.len() <= ASK_LIMIT => Answer::Told(text),
                Some(text) => {
                    tracing::warn!(size = text.len(), "the answer of a program is too large");
                    Answer::Failed
                }
                None => Answer::Unsupported,
            }
        }
    };
    Ok(answer.into())
}

fn may_ask(hub: &Hub, peer: &Peer, request: &Request) -> bool {
    match request {
        Request::Ask { .. } | Request::Changed => true,
        Request::Devices(_) => matches!(peer.role, Role::Member(_)),
        Request::TakeGame(_) => peer.role.is_keeper() || peer.role == Role::Friend,
        Request::RemoveGame(_) => peer.role == Role::Member(DeviceKind::Console),
        Request::Offer(item) | Request::File { item, .. } => {
            peer.role.is_keeper() || (peer.role == Role::Friend && hub.was_offered(peer.key, item))
        }
        Request::Overview
        | Request::Players
        | Request::Marks
        | Request::Layouts
        | Request::Saves
        | Request::EarlierSaves(_)
        | Request::Games(_)
        | Request::Wanted
        | Request::Cover { .. }
        | Request::KeepsGame(_) => peer.role.is_keeper(),
    }
}

/// Takes in the list of the other device before this one gives its own, which then holds a
/// removal that the other brought.
async fn learn_devices(
    hub: &Arc<Hub>,
    session: &Session,
    statements: Statements,
) -> StoreResult<Answer> {
    let learnt = hub
        .give(Part::Devices, move |store| store.learn_devices(statements))
        .await?;
    if learnt {
        hub.took_in(Part::Devices, &session.connection.peer).await;
    }
    Ok(match hub.peer(&session.connection.peer) {
        Some(peer) => Answer::Devices(hub.statements_for(peer.role)),
        None => Answer::Refused,
    })
}

fn yes_or_no(is_so: bool) -> Answer {
    if is_so { Answer::Yes } else { Answer::No }
}
