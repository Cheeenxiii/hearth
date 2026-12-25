//! A connection with a device of the home, from its beginning to its end.
//!
//! The first thing said each way is the list of devices, so that a removal acts before
//! anything else is given. Then each end asks for the overview of the other, now and whenever
//! the other says that something changed, and fetches the parts that differ from what it has
//! and from what it last saw. What it takes in, it tells the devices it is connected to
//! besides the one it came from. A device that learns nothing new tells nobody, so this ends.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use hearth_id::{GameId, ProfileId};
use hearth_save::Digest;
use tokio::sync::{Notify, watch};
use tokio::time::{sleep, sleep_until};

use crate::hub::{Hub, Peer, Role, digest_of};
use crate::key::PublicKey;
use crate::message::{Answer, COVER_LIMIT, Request};
use crate::node::{Event, Part, RequestError};
use crate::shared::{CoverSize, GameKey, SaveKey};
use crate::store::{Item, Overview, Store, StoreError, StoreResult};
use crate::transfer::{self, Failure};
use crate::transport::{Closing, Connection, TransportError};
use crate::{serve, wire};

/// When two devices call each other at once, both have two connections this close.
const CROSSING: Duration = Duration::from_secs(10);

/// Between two looks at what another device holds, however often it says that it changed.
const PAUSE: Duration = Duration::from_millis(200);

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LONGEST_RETRY: Duration = Duration::from_secs(60);

pub(crate) struct Session {
    pub(crate) connection: Connection,
    /// Who was at the other end when it began. What it may do now is asked of the [`Hub`].
    pub(crate) peer: Peer,
    /// The transport key of the end that opened the connection.
    opened_by: PublicKey,
    since: Instant,
    /// Whether the lists of devices were exchanged.
    met: watch::Sender<bool>,
    /// Whether everything but games was fetched once, as far as it could be.
    is_settled: AtomicBool,
    /// The other end may hold something new.
    look: Notify,
    /// What was seen says nothing any more of what this device lacks.
    is_outdated: AtomicBool,
    /// Something changed here, which the other end is not told yet.
    changed: Notify,
}

impl Session {
    pub(crate) fn is_met(&self) -> bool {
        *self.met.borrow()
    }

    /// Waits until the lists of devices were exchanged.
    pub(crate) async fn meeting(&self) {
        crate::hub::raised(&mut self.met.subscribe()).await;
    }

    pub(crate) fn is_settled(&self) -> bool {
        self.is_settled.load(Ordering::Relaxed)
    }

    pub(crate) fn look(&self) {
        self.look.notify_one();
    }

    /// Looks at everything again, also at what did not change there.
    pub(crate) fn look_again(&self) {
        self.is_outdated.store(true, Ordering::Relaxed);
        self.look();
    }

    /// Tells the other end that something changed here, if it may look at `part`: any, when
    /// it is not known.
    pub(crate) fn tell_changed(&self, part: Option<Part>) {
        let may_look = match self.peer.role {
            Role::Friend => false,
            role => role.is_keeper() || part.is_none_or(|part| part == Part::Devices),
        };
        if may_look {
            self.changed.notify_one();
        }
    }

    async fn ask(&self, request: &Request) -> Result<Answer, RequestError> {
        Ok(wire::ask(&self.connection, request).await?.0)
    }
}

/// Begins to exchange over a new connection, unless another stays in its place.
pub(crate) fn begin(hub: &Arc<Hub>, connection: Connection, opened_by: PublicKey) {
    let Some(peer) = hub.peer(&connection.peer) else {
        connection.close(Closing::Refused);
        return;
    };
    hub.routes.remember(connection.peer, connection.address());
    let session = Arc::new(Session {
        connection,
        peer,
        opened_by,
        since: Instant::now(),
        met: watch::Sender::new(false),
        is_settled: AtomicBool::new(false),
        look: Notify::new(),
        is_outdated: AtomicBool::new(false),
        changed: Notify::new(),
    });
    let entered = hub.enter(session.clone(), |present| {
        // Both ends must keep the same one of two that crossed. Otherwise the device came back
        // before its silence was noticed.
        present.opened_by < opened_by
            && present.since.elapsed() < CROSSING
            && !present.connection.is_closed()
    });
    match entered {
        Err(session) => session.connection.close(Closing::Done),
        Ok(replaced) => {
            if let Some(replaced) = replaced {
                replaced.connection.close(Closing::Done);
            }
            hub.spawn(serve::serve(hub.clone(), session.clone()));
            hub.spawn(tell(session.clone()));
            hub.spawn(run(hub.clone(), session));
        }
    }
}

/// Tells the other end of what changed here, once for all that changed meanwhile.
async fn tell(session: Arc<Session>) {
    session.meeting().await;
    loop {
        session.changed.notified().await;
        if session.ask(&Request::Changed).await.is_err() && session.connection.is_closed() {
            return;
        }
    }
}

async fn run(hub: Arc<Hub>, session: Arc<Session>) {
    match meet(&hub, &session).await {
        Ok(()) => {
            session.met.send_replace(true);
            hub.routes.has_answered(&session.connection.peer);
            hub.met(&session);
            follow(&hub, &session).await;
        }
        Err(error) => {
            tracing::debug!(%error, "a device does not say which ones it knows");
            // One that this device refuses meanwhile is told so first.
            session.connection.close(Closing::Done);
        }
    }
    if let TransportError::Removed = session.connection.closed().await {
        hub.removed_by(&session.peer);
    }
    if hub.left(&session) {
        hub.routes.has_left(&session.connection.peer);
        hub.jobs.moved();
    }
}

/// Exchanges the lists of devices. A friend, which has none to give, only has to answer.
async fn meet(hub: &Arc<Hub>, session: &Session) -> Result<(), Pause> {
    if session.peer.role == Role::Friend {
        session.ask(&Request::Changed).await?;
    } else {
        exchange_devices(hub, session).await?;
    }
    Ok(())
}

async fn exchange_devices(hub: &Arc<Hub>, session: &Session) -> Result<bool, Pause> {
    let own = hub.statements_for(session.peer.role);
    let Some(theirs) = get(session, Request::Devices(own), |answer| match answer {
        Answer::Devices(statements) => Some(statements),
        _ => None,
    })
    .await?
    else {
        return Err(Pause::Refused);
    };
    learn(hub, session, Part::Devices, move |store| {
        store.learn_devices(theirs)
    })
    .await
}

/// Fetches what the other end has and this one lacks, again each time that it changed.
async fn follow(hub: &Arc<Hub>, session: &Session) {
    let mut seen = Seen::default();
    let mut retry = FIRST_RETRY;
    loop {
        if session.is_outdated.swap(false, Ordering::Relaxed) {
            seen = Seen::default();
        }
        let is_whole = match look(hub, session, &mut seen).await {
            Ok(is_whole) => is_whole,
            Err(pause) => {
                tracing::debug!(%pause, "cannot fetch what a device holds");
                false
            }
        };
        if session.connection.is_closed() {
            return;
        }
        let soonest = tokio::time::Instant::now() + PAUSE;
        if is_whole {
            retry = FIRST_RETRY;
        }
        // One save that cannot be fetched does not hold up the games.
        session.is_settled.store(true, Ordering::Relaxed);
        hub.jobs.moved();
        let wait = async {
            if is_whole {
                session.look.notified().await;
            } else {
                tokio::select! {
                    () = session.look.notified() => {}
                    () = sleep(retry) => {}
                }
            }
            sleep_until(soonest).await;
        };
        tokio::select! {
            () = wait => {}
            _ = session.connection.closed() => return,
        }
        if !is_whole {
            retry = (2 * retry).min(LONGEST_RETRY);
        }
    }
}

/// Why nothing more is fetched now.
#[derive(Debug, thiserror::Error)]
enum Pause {
    #[error(transparent)]
    Request(#[from] RequestError),
    #[error("the store fails: {0}")]
    Store(#[from] StoreError),
    #[error("the other device failed to answer")]
    Failed,
    #[error("the other device refused to answer")]
    Refused,
}

/// What a device held when it was last looked at.
#[derive(Default)]
struct Seen {
    digests: BTreeMap<Part, Digest>,
    games: BTreeMap<PublicKey, u64>,
}

/// Asks for something, that `pick` finds in the answer. `None` when the other end gives none
/// to this device, or knows nothing of it.
async fn get<T>(
    session: &Session,
    request: Request,
    pick: impl FnOnce(Answer) -> Option<T>,
) -> Result<Option<T>, Pause> {
    match session.ask(&request).await? {
        Answer::Refused | Answer::Unsupported | Answer::Gone => Ok(None),
        Answer::Failed => Err(Pause::Failed),
        answer => pick(answer)
            .map(Some)
            .ok_or(Pause::Request(RequestError::Misunderstood)),
    }
}

/// Gives something to the store, and tells the others if it was new. True if it was.
async fn learn(
    hub: &Arc<Hub>,
    session: &Session,
    part: Part,
    write: impl FnOnce(&dyn Store) -> StoreResult<()> + Send + 'static,
) -> Result<bool, Pause> {
    let is_new = hub.give(part, write).await?;
    if is_new {
        hub.took_in(part, &session.connection.peer).await;
    }
    Ok(is_new)
}

/// Fetches each part that differs, in the order that matters. False when something is to be
/// tried again though nothing changes there.
async fn look(hub: &Arc<Hub>, session: &Session, seen: &mut Seen) -> Result<bool, Pause> {
    let peer = &session.connection.peer;
    let are_keepers = |hub: &Hub| {
        hub.introduction.kind.is_keeper()
            && hub.peer(peer).is_some_and(|peer| peer.role.is_keeper())
    };
    if !are_keepers(hub) {
        // An application has no overview: it says that something changed when its list did.
        if session.is_settled() && session.peer.role != Role::Friend {
            exchange_devices(hub, session).await?;
        }
        return Ok(true);
    }
    let Some(theirs) = get(session, Request::Overview, |answer| match answer {
        Answer::Overview(overview) => Some(overview),
        _ => None,
    })
    .await?
    else {
        return Ok(true);
    };
    let mut own = hub.store(Store::overview).await?;
    if differs(&own, &theirs, seen, Part::Devices) {
        if exchange_devices(hub, session).await? {
            own = hub.store(Store::overview).await?;
        }
        saw(&theirs, seen, Part::Devices);
        if !are_keepers(hub) {
            return Ok(true);
        }
    }

    macro_rules! exchange {
        ($part:ident, $learn:ident) => {{
            let mut is_new = false;
            if differs(&own, &theirs, seen, Part::$part) {
                let got = get(session, Request::$part, |answer| match answer {
                    Answer::$part(all) => Some(all),
                    _ => None,
                });
                if let Some(all) = got.await? {
                    is_new =
                        learn(hub, session, Part::$part, move |store| store.$learn(all)).await?;
                }
                saw(&theirs, seen, Part::$part);
            }
            is_new
        }};
    }
    if exchange!(Players, learn_players) {
        // The saves that this device gives follow from the players it knows.
        own = hub.store(Store::overview).await?;
    }
    exchange!(Marks, learn_marks);
    exchange!(Layouts, learn_layouts);
    let mut is_whole = true;
    if differs(&own, &theirs, seen, Part::Saves) {
        is_whole = fetch_saves(hub, session).await?;
        if is_whole {
            saw(&theirs, seen, Part::Saves);
        }
    }
    fetch_game_lists(hub, session, (&own, &theirs), seen).await?;
    exchange!(Wanted, learn_wanted);
    Ok(is_whole)
}

/// Whether a part is neither the one that this device holds nor the one it last saw.
fn differs(own: &Overview, theirs: &Overview, seen: &Seen, part: Part) -> bool {
    let digest = digest_of(theirs, part);
    digest != digest_of(own, part) && digest.as_ref() != seen.digests.get(&part)
}

fn saw(theirs: &Overview, seen: &mut Seen, part: Part) {
    if let Some(digest) = digest_of(theirs, part) {
        seen.digests.insert(part, digest);
    }
}

/// Fetches the saves that this device lacks. False when one is to be tried again.
async fn fetch_saves(hub: &Arc<Hub>, session: &Session) -> Result<bool, Pause> {
    let heads = get(session, Request::Saves, |answer| match answer {
        Answer::Saves(heads) => Some(heads),
        _ => None,
    });
    let Some(heads) = heads.await? else {
        return Ok(true);
    };
    let lacking = hub.store(move |store| store.lacking(heads)).await?;
    let mut arriving = Arriving::new(hub, &lacking);
    let mut is_whole = true;
    for key in lacking {
        let item = Item::Save(key);
        let (mut stop, mut report) = (hub.until_over(), |_| {});
        match transfer::bring(hub, session, &item, &mut stop, &mut report).await {
            Ok(true) => hub.took_in(Part::Saves, &session.connection.peer).await,
            // Until something changes, here or there, it would be the same again.
            Ok(false)
            | Err(Failure::Gone | Failure::NoRoom | Failure::Refused | Failure::Damaged) => {}
            Err(Failure::Cut) if session.connection.is_closed() => {
                return Err(RequestError::Lost.into());
            }
            Err(Failure::Cut | Failure::Stopped) => is_whole = false,
            Err(Failure::Store(error)) => {
                tracing::warn!(%error, "cannot take in a save");
                is_whole = false;
            }
        }
        if let Item::Save(key) = &item {
            arriving.has_ended(key);
        }
    }
    Ok(is_whole)
}

/// The games whose saves are being received, which the user of the node is told, whatever ends
/// it.
struct Arriving<'a> {
    hub: &'a Hub,
    left: BTreeMap<(ProfileId, GameId), usize>,
}

impl<'a> Arriving<'a> {
    fn new(hub: &'a Hub, saves: &[SaveKey]) -> Self {
        let mut left = BTreeMap::new();
        for key in saves {
            *left.entry((key.player, key.game)).or_default() += 1;
        }
        let arriving = Self { hub, left };
        for of in arriving.left.keys() {
            arriving.tell(of, false);
        }
        arriving
    }

    fn has_ended(&mut self, key: &SaveKey) {
        let of = (key.player, key.game);
        if let Some(left) = self.left.get_mut(&of) {
            *left -= 1;
            if *left == 0 {
                self.left.remove(&of);
                self.tell(&of, true);
            }
        }
    }

    fn tell(&self, (player, game): &(ProfileId, GameId), is_over: bool) {
        self.hub.tell(Event::SavesArriving {
            player: *player,
            game: *game,
            is_over,
        });
    }
}

impl Drop for Arriving<'_> {
    fn drop(&mut self) {
        for of in self.left.keys() {
            self.tell(of, true);
        }
    }
}

/// Fetches the lists of games that are newer there, each with its small covers.
async fn fetch_game_lists(
    hub: &Arc<Hub>,
    session: &Session,
    (own, theirs): (&Overview, &Overview),
    seen: &mut Seen,
) -> Result<(), Pause> {
    for (device, revision) in &theirs.games {
        if *device == hub.own()
            || !hub.is_of_the_home(device)
            || seen.games.get(device) == Some(revision)
        {
            continue;
        }
        let held = own.games.get(device);
        // A device knows best what it has, also once restored from an old disk.
        let is_newer = if *device == session.peer.key {
            held != Some(revision)
        } else {
            held.is_none_or(|held| held < revision)
        };
        let mut is_changed = false;
        if is_newer {
            let list = get(session, Request::Games(*device), |answer| match answer {
                Answer::Games(list) => Some(list),
                _ => None,
            });
            if let Some(list) = list.await?.flatten() {
                let of = *device;
                is_changed = hub
                    .give(Part::Games, move |store| store.learn_games(&of, list))
                    .await?;
            }
        }
        let covers = fetch_covers(hub, session, device).await;
        // The list first, but for its covers: those that hear of it ask for them at once.
        if is_changed || matches!(covers, Ok(true)) {
            hub.took_in(Part::Games, &session.connection.peer).await;
        }
        covers?;
        seen.games.insert(*device, *revision);
    }
    Ok(())
}

/// Fetches the small covers of the games of `device` that this one lacks. True when there was
/// one.
async fn fetch_covers(
    hub: &Arc<Hub>,
    session: &Session,
    device: &PublicKey,
) -> Result<bool, Pause> {
    let of = *device;
    let lacking = hub.store(move |store| store.lacking_covers(&of)).await?;
    let mut is_any = false;
    for game in lacking.into_iter().collect::<BTreeSet<_>>() {
        if let Answer::Bytes(_) = fetch_cover(hub, session, game, CoverSize::Small).await? {
            is_any = true;
        }
    }
    Ok(is_any)
}

/// Asks for a cover, and gives it to the store.
pub(crate) async fn fetch_cover(
    hub: &Arc<Hub>,
    session: &Session,
    game: GameKey,
    size: CoverSize,
) -> Result<Answer, RequestError> {
    let request = Request::Cover {
        game: game.clone(),
        size,
    };
    let (answer, mut following) = wire::ask(&session.connection, &request).await?;
    let Answer::Bytes(length) = answer else {
        return Ok(answer);
    };
    let length = usize::try_from(length)
        .ok()
        .filter(|length| *length as u64 <= COVER_LIMIT)
        .ok_or(RequestError::Misunderstood)?;
    let image = wire::receive_bytes(&mut following, length)
        .await
        .map_err(|_| RequestError::Lost)?;
    hub.store(move |store| store.learn_cover(&game, size, image))
        .await
        .map_err(|error| RequestError::NotKept(error.to_string()))?;
    Ok(answer)
}
