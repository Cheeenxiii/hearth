//! Pairing with a device that also adds one, over connections of [`Use::Pairing`]: who is
//! there, then the exchange that [`pairing`](crate::pairing) describes, with the answers of
//! both players.
//!
//! Each connection stays open while the player adds a device, and either end may ask the other
//! who it is, or to pair. One attempt goes on at a time. When both players choose each other
//! at once, the attempt of the device with the smaller transport key goes on.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hearth_save::Digest;
use quinn::{RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, Semaphore, oneshot, watch};
use tokio::time::{sleep, timeout};

use crate::devices::is_device_name;
use crate::hub::{Hub, lock, raised};
use crate::key::PublicKey;
use crate::node::{Candidate, CandidateId, Event, PairingFailure};
use crate::pairing::{Digits, Introduction, Random, Side};
use crate::transport::{Closing, Connection, TransportError, Use};
use crate::wire::{self, WireError};

/// Bytes of a message at most.
const LIMIT: usize = 4 << 10;

/// How long the other device may take where no player is asked.
const PATIENCE: Duration = Duration::from_secs(10);

/// How long a player may compare the digits.
const PATIENCE_WITH_THE_PLAYER: Duration = Duration::from_secs(120);

/// Between two looks at who else adds a device.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// Connections at once: anyone on the network can open some meanwhile.
const MAX_CONNECTIONS: usize = 32;

/// Requests of one connection answered at once.
const MAX_REQUESTS: usize = 4;

/// What one end asks of the other.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Opening {
    Introduce,
    Pair {
        introduction: Introduction,
        commitment: Digest,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Reply {
    No(Obstacle),
    Pair {
        introduction: Introduction,
        random: Random,
    },
}

/// Why an attempt does not go on.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Obstacle {
    /// The device pairs with another one.
    Busy,
    /// It asks the same of the other end, and its own attempt goes on.
    Crossed,
}

/// What a player said of the digits.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Verdict {
    Same,
    Different,
}

#[derive(Default)]
pub(crate) struct Meeting {
    state: Mutex<State>,
    look: Notify,
}

#[derive(Default)]
struct State {
    is_open: bool,
    /// The number of the last connection, attempt or opening of the page.
    count: u64,
    /// The number of this opening of the page.
    opening: u64,
    connections: BTreeMap<u64, Connection>,
    /// Those who said who they are, by the number of their connection.
    introduced: BTreeMap<u64, Introduction>,
    /// The announcements behind which there is a connection, or an attempt at one.
    called: BTreeSet<String>,
    attempt: Option<Attempt>,
}

/// The pairing under way.
struct Attempt {
    number: u64,
    with: PublicKey,
    /// Whether this device asked, and shows no digits yet.
    is_asking: bool,
    answer: Option<oneshot::Sender<bool>>,
    halt: watch::Sender<bool>,
}

impl State {
    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    fn begin(&mut self, with: PublicKey, is_asking: bool) -> Course {
        let (sender, answer) = oneshot::channel();
        let (halt, halted) = watch::channel(false);
        let number = self.next();
        self.attempt = Some(Attempt {
            number,
            with,
            is_asking,
            answer: Some(sender),
            halt,
        });
        Course {
            number,
            answer,
            halted,
        }
    }

    /// Each device once, whatever the number of its connections.
    fn candidates(&self) -> Vec<Candidate> {
        let mut candidates: BTreeMap<PublicKey, Candidate> = BTreeMap::new();
        for (number, introduction) in &self.introduced {
            if let Some(connection) = self.connections.get(number) {
                candidates.insert(
                    connection.peer,
                    Candidate {
                        id: CandidateId(connection.peer),
                        name: introduction.name.clone(),
                        kind: introduction.kind,
                    },
                );
            }
        }
        let mut candidates: Vec<_> = candidates.into_values().collect();
        candidates.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
        candidates
    }
}

/// What an attempt follows while it goes on.
struct Course {
    number: u64,
    answer: oneshot::Receiver<bool>,
    halted: watch::Receiver<bool>,
}

impl Meeting {
    pub(crate) fn is_open(&self) -> bool {
        lock(&self.state).is_open
    }

    /// An announcement changed.
    pub(crate) fn look_around(&self) {
        self.look.notify_one();
    }

    pub(crate) fn open(&self, hub: &Arc<Hub>) {
        let opening = {
            let mut state = lock(&self.state);
            if state.is_open {
                return;
            }
            state.is_open = true;
            state.opening = state.next();
            state.opening
        };
        hub.guests.set_pairing(true);
        hub.routes.announce(true);
        hub.spawn(look(hub.clone(), opening));
    }

    /// Ends everything at once: the other ends see that this one refuses to go on.
    pub(crate) fn close(&self, hub: &Hub) {
        let connections = {
            let mut state = lock(&self.state);
            if !state.is_open {
                return;
            }
            if let Some(attempt) = state.attempt.take() {
                attempt.halt.send_replace(true);
            }
            let closed = State {
                count: state.count,
                ..State::default()
            };
            std::mem::replace(&mut *state, closed).connections
        };
        hub.guests.set_pairing(false);
        hub.routes.announce(false);
        for connection in connections.into_values() {
            connection.close(Closing::Refused);
        }
    }

    /// The player chose a candidate.
    pub(crate) fn pair(&self, hub: &Arc<Hub>, with: CandidateId) {
        let connection = {
            let state = lock(&self.state);
            if !state.is_open {
                return;
            }
            let connection = state
                .connections
                .values()
                .find(|connection| connection.peer == with.0 && !connection.is_closed());
            connection.cloned()
        };
        match connection {
            Some(connection) => self.ask(hub, connection),
            None => hub.tell(Event::PairingFailed(PairingFailure::NotFound)),
        }
    }

    /// The player typed the address of a device to pair with.
    pub(crate) fn pair_at(&self, hub: &Arc<Hub>, address: SocketAddr) {
        let host = hub.clone();
        hub.spawn(async move {
            let failure = match call(&host, address).await {
                Ok(connection) => {
                    if enter(&host, connection.clone(), None) {
                        host.meeting.ask(&host, connection);
                    }
                    return;
                }
                Err(TransportError::Refused) => PairingFailure::Refused,
                Err(TransportError::SameKey) => PairingFailure::SameKey,
                Err(error) => {
                    tracing::debug!(%error, "no device to pair with at an address");
                    PairingFailure::NotFound
                }
            };
            if host.meeting.is_open() {
                host.tell(Event::PairingFailed(failure));
            }
        });
    }

    /// The player compared the digits.
    pub(crate) fn answer(&self, are_the_same: bool) {
        let answer = lock(&self.state)
            .attempt
            .as_mut()
            .filter(|attempt| !attempt.is_asking)
            .and_then(|attempt| attempt.answer.take());
        if let Some(answer) = answer {
            // Nobody waits for it if the other end just left.
            let _is_heard = answer.send(are_the_same);
        }
    }

    /// Begins an attempt with the device of `connection`, unless there is one already.
    fn ask(&self, hub: &Arc<Hub>, connection: Connection) {
        let course = {
            let mut state = lock(&self.state);
            if !state.is_open || state.attempt.is_some() {
                return;
            }
            state.begin(connection.peer, true)
        };
        let host = hub.clone();
        hub.spawn(async move {
            let agreeing = asking(&host, &connection);
            attempt(&host, &connection, course, agreeing).await;
        });
    }

    /// Whether an attempt that the device `with` asks for goes on here.
    fn accept(&self, own: &PublicKey, with: PublicKey) -> Result<Course, Obstacle> {
        let mut state = lock(&self.state);
        if !state.is_open {
            return Err(Obstacle::Busy);
        }
        if let Some(present) = &state.attempt {
            if present.with != with || !present.is_asking {
                return Err(Obstacle::Busy);
            }
            if *own < with {
                return Err(Obstacle::Crossed);
            }
            present.halt.send_replace(true);
        }
        Ok(state.begin(with, false))
    }

    /// The attempt of this number shows its digits, if it still goes on.
    fn shows(&self, number: u64) -> bool {
        let mut state = lock(&self.state);
        let attempt = state.attempt.as_mut();
        attempt
            .filter(|attempt| attempt.number == number)
            .map(|attempt| attempt.is_asking = false)
            .is_some()
    }

    /// Ends the attempt of this number. False when it no longer went on.
    fn finish(&self, number: u64) -> bool {
        let mut state = lock(&self.state);
        let goes_on = state
            .attempt
            .as_ref()
            .is_some_and(|attempt| attempt.number == number);
        if goes_on {
            state.attempt = None;
        }
        goes_on
    }
}

/// Connects to each device that announces that it also adds one.
async fn look(hub: Arc<Hub>, opening: u64) {
    loop {
        for (name, addresses) in hub.routes.pairing() {
            {
                let mut state = lock(&hub.meeting.state);
                if state.opening != opening {
                    return;
                }
                if state.called.len() >= MAX_CONNECTIONS || !state.called.insert(name.clone()) {
                    continue;
                }
            }
            let caller = hub.clone();
            hub.spawn(async move { reach(&caller, name, addresses).await });
        }
        tokio::select! {
            () = hub.meeting.look.notified() => {}
            () = sleep(LOOK_EVERY) => {}
        }
        if lock(&hub.meeting.state).opening != opening {
            return;
        }
    }
}

async fn reach(hub: &Arc<Hub>, name: String, addresses: Vec<SocketAddr>) {
    for address in addresses {
        match call(hub, address).await {
            Ok(connection) => {
                if enter(hub, connection, Some(name.clone())) {
                    return;
                }
            }
            Err(TransportError::SameKey) => {
                // It stays called, so that the player is told once.
                hub.tell(Event::PairingFailed(PairingFailure::SameKey));
                return;
            }
            Err(error) => tracing::debug!(%error, "a device to pair with is not there"),
        }
    }
    lock(&hub.meeting.state).called.remove(&name);
}

async fn call(hub: &Hub, address: SocketAddr) -> Result<Connection, TransportError> {
    timeout(PATIENCE, hub.transport.connect(address, Use::Pairing))
        .await
        .map_err(|_| TransportError::Unreachable("it takes too long".to_owned()))?
}

/// Takes in a connection that another device opened.
pub(crate) fn receive(hub: &Arc<Hub>, connection: Connection) {
    enter(hub, connection, None);
}

/// Follows a connection until it ends, if there is still room for it. `name` is that of the
/// announcement that led to it.
fn enter(hub: &Arc<Hub>, connection: Connection, name: Option<String>) -> bool {
    let number = {
        let mut state = lock(&hub.meeting.state);
        if !state.is_open || state.connections.len() >= MAX_CONNECTIONS {
            connection.close(Closing::Refused);
            return false;
        }
        let number = state.next();
        state.connections.insert(number, connection.clone());
        number
    };
    hub.spawn(respond(hub.clone(), connection.clone()));
    let host = hub.clone();
    hub.spawn(async move {
        let candidates = match introduce(&host, &connection).await {
            Some(introduction) => {
                let mut state = lock(&host.meeting.state);
                state.introduced.insert(number, introduction);
                Some(state.candidates())
            }
            None => None,
        };
        if let Some(candidates) = candidates {
            host.tell(Event::Candidates(candidates));
        }
        connection.closed().await;
        let candidates = {
            let mut state = lock(&host.meeting.state);
            state.connections.remove(&number);
            if let Some(name) = name {
                state.called.remove(&name);
            }
            let was_introduced = state.introduced.remove(&number).is_some();
            was_introduced.then(|| state.candidates())
        };
        if let Some(candidates) = candidates {
            host.tell(Event::Candidates(candidates));
        }
    });
    true
}

/// Asks the device at the other end who it is.
async fn introduce(hub: &Hub, connection: &Connection) -> Option<Introduction> {
    let asking = async {
        let (mut sending, mut receiving) = connection.streams().open_bi().await.ok()?;
        wire::send(&mut sending, &Opening::Introduce, LIMIT)
            .await
            .ok()?;
        wire::receive(&mut receiving, LIMIT).await.ok()
    };
    timeout(PATIENCE, asking)
        .await
        .ok()?
        .filter(|introduction| is_sound(hub, connection, introduction).is_ok())
}

/// Whether the other end is who it says, under a name that can be shown.
fn is_sound(
    hub: &Hub,
    connection: &Connection,
    introduction: &Introduction,
) -> Result<(), PairingFailure> {
    if introduction.key == hub.own() {
        return Err(PairingFailure::SameKey);
    }
    if introduction.is_proven(&connection.peer) && is_device_name(&introduction.name) {
        Ok(())
    } else {
        Err(PairingFailure::Different)
    }
}

/// Answers what the other end asks.
async fn respond(hub: Arc<Hub>, connection: Connection) {
    let places = Arc::new(Semaphore::new(MAX_REQUESTS));
    loop {
        let Ok(place) = places.clone().acquire_owned().await else {
            return;
        };
        let Ok((sending, receiving)) = connection.streams().accept_bi().await else {
            return;
        };
        let (host, connection) = (hub.clone(), connection.clone());
        hub.spawn(async move {
            if let Err(error) = reply(&host, &connection, sending, receiving).await {
                tracing::debug!(%error, "a device that pairs was not answered");
            }
            drop(place);
        });
    }
}

async fn reply(
    hub: &Arc<Hub>,
    connection: &Connection,
    mut sending: SendStream,
    mut receiving: RecvStream,
) -> Result<(), WireError> {
    let opening = timeout(PATIENCE, wire::receive(&mut receiving, LIMIT))
        .await
        .map_err(WireError::lost)??;
    match opening {
        Opening::Introduce => wire::send(&mut sending, &hub.introduction, LIMIT).await,
        Opening::Pair {
            introduction,
            commitment,
        } => match hub.meeting.accept(&hub.own_transport, connection.peer) {
            Err(obstacle) => wire::send(&mut sending, &Reply::No(obstacle), LIMIT).await,
            Ok(course) => {
                let streams = (sending, receiving);
                let agreeing = asked(hub, connection, introduction, commitment, streams);
                attempt(hub, connection, course, agreeing).await;
                Ok(())
            }
        },
    }
}

/// What both ends came to, before the players compare it.
struct Agreed {
    digits: Digits,
    with: Introduction,
    streams: (SendStream, RecvStream),
}

/// Follows an attempt to its end, and tells the user of the node, unless the page was closed or
/// the attempt of the other end goes on in its place.
async fn attempt(
    hub: &Hub,
    connection: &Connection,
    course: Course,
    agreeing: impl Future<Output = Result<Agreed, PairingFailure>>,
) {
    let Course {
        number,
        answer,
        mut halted,
    } = course;
    let pairing = async {
        let Agreed {
            digits,
            with,
            streams,
        } = agreeing.await?;
        if !hub.meeting.shows(number) {
            return Err(PairingFailure::Lost);
        }
        hub.tell(Event::Compare {
            digits,
            with: with.clone(),
        });
        compare(&Link(connection), answer, streams).await?;
        Ok(with)
    };
    let ended = tokio::select! {
        ended = pairing => ended,
        () = raised(&mut halted) => return,
    };
    if !hub.meeting.finish(number) {
        return;
    }
    hub.tell(match ended {
        Ok(with) => {
            let (transport, address) = (connection.peer, connection.address());
            hub.routes.remember(transport, address);
            Event::Paired {
                with,
                transport,
                address,
            }
        }
        Err(failure) => Event::PairingFailed(failure),
    });
}

/// The part of the device that asks.
async fn asking(hub: &Hub, connection: &Connection) -> Result<Agreed, PairingFailure> {
    let link = Link(connection);
    let (own, own_random) = (hub.side(), random()?);
    let (mut sending, mut receiving) = link.within(connection.streams().open_bi()).await?;
    let opening = Opening::Pair {
        introduction: hub.introduction.clone(),
        commitment: own_random.commitment(&own),
    };
    link.within(wire::send(&mut sending, &opening, LIMIT))
        .await?;
    let (with, theirs) = match link.within(wire::receive(&mut receiving, LIMIT)).await? {
        Reply::Pair {
            introduction,
            random,
        } => (introduction, random),
        Reply::No(Obstacle::Busy) => return Err(PairingFailure::Refused),
        Reply::No(Obstacle::Crossed) => {
            // The other attempt takes the place of this one as soon as it arrives.
            sleep(PATIENCE).await;
            return Err(PairingFailure::Lost);
        }
    };
    is_sound(hub, connection, &with)?;
    link.within(wire::send(&mut sending, &own_random, LIMIT))
        .await?;
    let side = Side {
        key: with.key,
        transport: connection.peer,
    };
    Ok(Agreed {
        digits: Digits::new((&own, &own_random), (&side, &theirs)),
        with,
        streams: (sending, receiving),
    })
}

/// The part of the device that is asked.
async fn asked(
    hub: &Hub,
    connection: &Connection,
    with: Introduction,
    commitment: Digest,
    (mut sending, mut receiving): (SendStream, RecvStream),
) -> Result<Agreed, PairingFailure> {
    is_sound(hub, connection, &with)?;
    let link = Link(connection);
    let (own, own_random) = (hub.side(), random()?);
    let reply = Reply::Pair {
        introduction: hub.introduction.clone(),
        random: own_random,
    };
    link.within(wire::send(&mut sending, &reply, LIMIT)).await?;
    let theirs: Random = link.within(wire::receive(&mut receiving, LIMIT)).await?;
    let side = Side {
        key: with.key,
        transport: connection.peer,
    };
    if theirs.commitment(&side) != commitment {
        tracing::warn!("a device that pairs changed what it had committed to");
        link.say(&mut sending, Verdict::Different).await?;
        return Err(PairingFailure::Different);
    }
    Ok(Agreed {
        digits: Digits::new((&side, &theirs), (&own, &own_random)),
        with,
        streams: (sending, receiving),
    })
}

fn random() -> Result<Random, PairingFailure> {
    Random::generate().map_err(|error| {
        tracing::error!(%error, "cannot pair");
        PairingFailure::Lost
    })
}

/// Waits for both players. The first that says no ends it for both.
async fn compare(
    link: &Link<'_>,
    answer: oneshot::Receiver<bool>,
    (mut sending, mut receiving): (SendStream, RecvStream),
) -> Result<(), PairingFailure> {
    let own = async {
        match answer.await {
            Ok(true) => link.say(&mut sending, Verdict::Same).await,
            Ok(false) => {
                link.say(&mut sending, Verdict::Different).await?;
                Err(PairingFailure::Different)
            }
            Err(_) => Err(PairingFailure::Lost),
        }
    };
    let theirs = async {
        match wire::receive(&mut receiving, LIMIT).await {
            Ok(Verdict::Same) => Ok(()),
            Ok(Verdict::Different) => Err(PairingFailure::Different),
            Err(_) => Err(link.failure()),
        }
    };
    timeout(PATIENCE_WITH_THE_PLAYER, async {
        tokio::try_join!(own, theirs)
    })
    .await
    .map_err(|_| PairingFailure::Lost)??;
    Ok(())
}

/// The connection of an attempt.
struct Link<'a>(&'a Connection);

impl Link<'_> {
    /// Why nothing comes any more.
    fn failure(&self) -> PairingFailure {
        if self.0.is_refused() {
            PairingFailure::Refused
        } else {
            PairingFailure::Lost
        }
    }

    /// Waits for the device at the other end, not for its player.
    async fn within<T, E>(
        &self,
        work: impl Future<Output = Result<T, E>>,
    ) -> Result<T, PairingFailure> {
        match timeout(PATIENCE, work).await {
            Ok(done) => done.map_err(|_| self.failure()),
            Err(_) => Err(PairingFailure::Lost),
        }
    }

    /// Tells the verdict of the player, and waits until it has arrived: the connection may end
    /// just after.
    async fn say(&self, stream: &mut SendStream, verdict: Verdict) -> Result<(), PairingFailure> {
        self.within(wire::send(stream, &verdict, LIMIT)).await?;
        stream.finish().map_err(|_| self.failure())?;
        self.within(stream.stopped()).await?;
        Ok(())
    }
}
