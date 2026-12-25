//! What the parts of a [`Node`](crate::Node) share: who is of the home, who is connected, the
//! store, and the tasks that end with the node.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hearth_save::Digest;
use tokio::sync::{Notify, Semaphore, mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::devices::{DeviceKind, DeviceList, Statements};
use crate::dial::Routes;
use crate::games::Jobs;
use crate::key::PublicKey;
use crate::meeting::Meeting;
use crate::node::{Event, Friend, Part, Services};
use crate::pairing::{Introduction, Side};
use crate::session::Session;
use crate::shared::GameKey;
use crate::store::{Item, Overview, Store, StoreError, StoreResult};
use crate::transport::{Closing, Guests, Transport};

/// Requests of one device answered at once, over all its connections.
const ANSWERS_AT_ONCE: usize = 16;

/// How long this device waits to tell the others that it leaves.
const FAREWELL: Duration = Duration::from_millis(500);

/// Nothing behind these locks can be left half changed.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a device may ask, which follows from what it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Role {
    Member(DeviceKind),
    Friend,
}

impl Role {
    /// Whether it exchanges players, saves and games.
    pub(crate) fn is_keeper(self) -> bool {
        matches!(self, Self::Member(kind) if kind.is_keeper())
    }
}

/// A device that this one speaks to at present.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Peer {
    pub(crate) key: PublicKey,
    pub(crate) role: Role,
}

struct People {
    list: DeviceList,
    friends: Vec<Friend>,
    /// The games that a friend was offered here, whose files it may get.
    offered: BTreeSet<(PublicKey, GameKey)>,
    /// The sessions, by the transport key of the other device.
    sessions: BTreeMap<PublicKey, Arc<Session>>,
    /// The devices that the user of the node was told are there.
    online: BTreeSet<PublicKey>,
    /// Those that said that this one was removed.
    removed_by: BTreeSet<PublicKey>,
    answering: BTreeMap<PublicKey, Arc<Semaphore>>,
}

impl People {
    fn peer(&self, transport: &PublicKey) -> Option<Peer> {
        let member = self.list.by_transport(transport).map(|device| Peer {
            key: device.key,
            role: Role::Member(device.kind),
        });
        member.or_else(|| {
            self.friends
                .iter()
                .find(|friend| friend.transport == *transport)
                .map(|friend| Peer {
                    key: friend.key,
                    role: Role::Friend,
                })
        })
    }
}

pub(crate) struct Hub {
    pub(crate) introduction: Introduction,
    pub(crate) transport: Transport,
    pub(crate) own_transport: PublicKey,
    pub(crate) guests: Arc<Guests>,
    pub(crate) services: Arc<dyn Services>,
    pub(crate) routes: Routes,
    pub(crate) meeting: Meeting,
    pub(crate) jobs: Jobs,
    store: Arc<dyn Store>,
    events: mpsc::UnboundedSender<Event>,
    people: Mutex<People>,
    /// One device at a time gives something to the store, so that what changed it is known.
    intake: tokio::sync::Mutex<()>,
    refreshing: tokio::sync::Mutex<()>,
    items: Turns,
    is_over: watch::Sender<bool>,
    /// Held by each task and each call to the store, until it ends.
    running: Mutex<Option<mpsc::Sender<()>>>,
    ended: tokio::sync::Mutex<mpsc::Receiver<()>>,
}

impl Hub {
    pub(crate) fn new(
        introduction: Introduction,
        (transport, own_transport, guests): (Transport, PublicKey, Arc<Guests>),
        store: Arc<dyn Store>,
        services: Arc<dyn Services>,
        events: mpsc::UnboundedSender<Event>,
    ) -> Self {
        let (running, ended) = mpsc::channel(1);
        let people = People {
            list: DeviceList::new(introduction.key),
            friends: Vec::new(),
            offered: BTreeSet::new(),
            sessions: BTreeMap::new(),
            online: BTreeSet::new(),
            removed_by: BTreeSet::new(),
            answering: BTreeMap::new(),
        };
        Self {
            introduction,
            transport,
            own_transport,
            guests,
            services,
            routes: Routes::default(),
            meeting: Meeting::default(),
            jobs: Jobs::default(),
            store,
            events,
            people: Mutex::new(people),
            intake: tokio::sync::Mutex::default(),
            refreshing: tokio::sync::Mutex::default(),
            items: Turns::default(),
            is_over: watch::Sender::new(false),
            running: Mutex::new(Some(running)),
            ended: tokio::sync::Mutex::new(ended),
        }
    }

    pub(crate) fn own(&self) -> PublicKey {
        self.introduction.key
    }

    /// The two keys of this device.
    pub(crate) fn side(&self) -> Side {
        Side {
            key: self.own(),
            transport: self.own_transport,
        }
    }

    /// Tells the user of the node. Nobody listens any more while it stops.
    pub(crate) fn tell(&self, event: Event) {
        let _is_heard = self.events.send(event);
    }

    /// Runs `task` until it ends or the node stops.
    pub(crate) fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        let Some(running) = lock(&self.running).clone() else {
            return;
        };
        let mut is_over = self.is_over.subscribe();
        tokio::spawn(async move {
            tokio::select! {
                () = raised(&mut is_over) => {}
                () = task => {}
            }
            drop(running);
        });
    }

    /// Runs what blocks on a thread for it. It goes on to its end when nobody waits for it any
    /// more, and the node waits for that to stop.
    pub(crate) async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> StoreResult<T> + Send + 'static,
    ) -> StoreResult<T> {
        let stopping = || StoreError::Other("the node stops".to_owned());
        let running = lock(&self.running).clone().ok_or_else(stopping)?;
        tokio::task::spawn_blocking(move || {
            let done = work();
            drop(running);
            done
        })
        .await
        .map_err(|error| StoreError::Other(error.to_string()))?
    }

    pub(crate) async fn store<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn Store) -> StoreResult<T> + Send + 'static,
    ) -> StoreResult<T> {
        let store = self.store.clone();
        self.blocking(move || work(&*store)).await
    }

    /// Ends every task.
    pub(crate) fn end(&self) {
        self.is_over.send_replace(true);
        lock(&self.running).take();
    }

    /// Waits until every task has ended, after [`Self::end`], then leaves the network.
    pub(crate) async fn leave(&self) {
        while self.ended.lock().await.recv().await.is_some() {}
        let mut leaving = JoinSet::new();
        for session in self.sessions() {
            leaving.spawn(async move { session.connection.drain().await });
        }
        let left = timeout(FAREWELL, async {
            while leaving.join_next().await.is_some() {}
        });
        if left.await.is_err() {
            tracing::debug!("a device is not told that this one leaves");
        }
        self.transport.close().await;
    }

    /// What a transfer that nobody can stop alone follows.
    pub(crate) fn until_over(&self) -> watch::Receiver<bool> {
        self.is_over.subscribe()
    }

    /// The device that proves itself with `transport`, if this one speaks to it.
    pub(crate) fn peer(&self, transport: &PublicKey) -> Option<Peer> {
        lock(&self.people).peer(transport)
    }

    pub(crate) fn is_of_the_home(&self, device: &PublicKey) -> bool {
        lock(&self.people).list.device(device).is_some()
    }

    /// The other devices that hold games.
    pub(crate) fn keepers(&self) -> Vec<PublicKey> {
        lock(&self.people)
            .list
            .devices()
            .filter(|device| device.kind.is_keeper())
            .map(|device| device.key)
            .collect()
    }

    /// The list of devices, as one of `role` may know it.
    pub(crate) fn statements_for(&self, role: Role) -> Statements {
        let people = lock(&self.people);
        match role {
            Role::Member(kind) if kind.is_keeper() => people.list.statements(),
            Role::Member(_) => people.list.statements_for_applications(),
            Role::Friend => Statements::default(),
        }
    }

    pub(crate) fn set_friends(&self, friends: Vec<Friend>) {
        {
            let mut people = lock(&self.people);
            people
                .offered
                .retain(|(to, _)| friends.iter().any(|friend| friend.key == *to));
            people.friends = friends;
        }
        self.follow_the_list();
    }

    pub(crate) fn offer_to_friend(&self, friend: PublicKey, game: GameKey) {
        lock(&self.people).offered.insert((friend, game));
    }

    pub(crate) fn was_offered(&self, friend: PublicKey, item: &Item) -> bool {
        match item {
            Item::Game(game) => lock(&self.people).offered.contains(&(friend, game.clone())),
            Item::Save(_) => false,
        }
    }

    /// Reads the list of devices of the store again.
    pub(crate) async fn refresh(&self) {
        let _turn = self.refreshing.lock().await;
        let own = self.own();
        let read = self.store(move |store| Ok(DeviceList::restore(own, store.devices()?)));
        match read.await {
            Ok(list) => lock(&self.people).list = list,
            Err(error) => {
                tracing::warn!(%error, "cannot read the devices of the home");
                return;
            }
        }
        self.follow_the_list();
    }

    /// Speaks to the devices of the home and to the friends, and to no other.
    fn follow_the_list(&self) {
        let (known, refused) = {
            let people = lock(&self.people);
            let known: BTreeSet<PublicKey> = people
                .list
                .devices()
                .map(|device| device.transport)
                .chain(people.friends.iter().map(|friend| friend.transport))
                .collect();
            let removed: BTreeSet<PublicKey> = people
                .list
                .removed_transports()
                .filter(|transport| !known.contains(transport))
                .collect();
            let refused: Vec<_> = people
                .sessions
                .iter()
                .filter_map(|(transport, session)| {
                    let closing = match people.peer(transport) {
                        Some(peer) if peer == session.peer => return None,
                        // It connects again, with the rights that it now has.
                        Some(_) => Closing::Done,
                        None if removed.contains(transport) => Closing::Removed,
                        None => Closing::Refused,
                    };
                    Some((session.clone(), closing))
                })
                .collect();
            self.guests.set(known.iter().copied(), removed);
            (known, refused)
        };
        for (session, closing) in refused {
            session.connection.close(closing);
        }
        self.routes.set_known(known);
        self.jobs.moved();
    }

    /// Gives something to the store. True when it changed what the store holds of `part`.
    pub(crate) async fn give(
        &self,
        part: Part,
        write: impl FnOnce(&dyn Store) -> StoreResult<()> + Send + 'static,
    ) -> StoreResult<bool> {
        let _turn = self.intake.lock().await;
        self.store(move |store| {
            let before = store.overview()?;
            write(store)?;
            Ok(is_changed(&before, &store.overview()?, part))
        })
        .await
    }

    /// The store took something in, that came from the device of `from`.
    pub(crate) async fn took_in(&self, part: Part, from: &PublicKey) {
        if part == Part::Devices {
            self.refresh().await;
        }
        self.tell(Event::Learnt(part));
        for session in self.sessions() {
            // What this device lacks follows from the players and from the devices it knows.
            if matches!(part, Part::Devices | Part::Players) {
                session.look_again();
            }
            if session.connection.peer != *from {
                session.tell_changed(Some(part));
            }
        }
    }

    pub(crate) fn sessions(&self) -> Vec<Arc<Session>> {
        lock(&self.people).sessions.values().cloned().collect()
    }

    /// The session with a device that has been met, by its key.
    pub(crate) fn session_with(&self, device: &PublicKey) -> Option<Arc<Session>> {
        let people = lock(&self.people);
        people
            .sessions
            .values()
            .find(|session| session.peer.key == *device && session.is_met())
            .cloned()
    }

    pub(crate) fn is_connected(&self, transport: &PublicKey) -> bool {
        lock(&self.people).sessions.contains_key(transport)
    }

    /// Changes the session with one device: `choose` gets the present one, and says which one
    /// stays.
    pub(crate) fn enter(
        &self,
        session: Arc<Session>,
        stays: impl FnOnce(&Session) -> bool,
    ) -> Result<Option<Arc<Session>>, Arc<Session>> {
        let mut people = lock(&self.people);
        let transport = session.connection.peer;
        if people
            .sessions
            .get(&transport)
            .is_some_and(|present| stays(present))
        {
            return Err(session);
        }
        Ok(people.sessions.insert(transport, session))
    }

    /// The other end of `session` answered as a device of the home does.
    pub(crate) fn met(&self, session: &Session) {
        let is_new = {
            let mut people = lock(&self.people);
            people.removed_by.remove(&session.peer.key);
            people.online.insert(session.peer.key)
        };
        if is_new {
            self.tell(Event::Online {
                device: session.peer.key,
                address: session.connection.address(),
            });
        }
    }

    /// `peer` refuses this device because it was removed, which is told once.
    pub(crate) fn removed_by(&self, peer: &Peer) {
        let is_of_the_home = matches!(peer.role, Role::Member(_));
        if is_of_the_home && lock(&self.people).removed_by.insert(peer.key) {
            self.tell(Event::RemovedFromHome { by: peer.key });
        }
    }

    /// `session` is over. False when another had taken its place.
    pub(crate) fn left(&self, session: &Session) -> bool {
        let was_online = {
            let mut people = lock(&self.people);
            let transport = session.connection.peer;
            if !people
                .sessions
                .get(&transport)
                .is_some_and(|present| std::ptr::eq(&raw const **present, session))
            {
                return false;
            }
            people.sessions.remove(&transport);
            people.online.remove(&session.peer.key)
        };
        if was_online {
            self.tell(Event::Offline {
                device: session.peer.key,
            });
        }
        true
    }

    /// What bounds the answers under way to one device, however often it connects.
    pub(crate) fn answering(&self, device: &PublicKey) -> Arc<Semaphore> {
        lock(&self.people)
            .answering
            .entry(*device)
            .or_insert_with(|| Arc::new(Semaphore::new(ANSWERS_AT_ONCE)))
            .clone()
    }

    /// Waits until nobody else receives `item`.
    pub(crate) async fn turn(&self, item: &Item) -> Turn<'_> {
        self.items.take(item).await
    }
}

/// Waits until `flag` is true, or nobody can raise it any more.
pub(crate) async fn raised(flag: &mut watch::Receiver<bool>) {
    let _is_raised = flag.wait_for(|is_raised| *is_raised).await.is_ok();
}

fn is_changed(before: &Overview, after: &Overview, part: Part) -> bool {
    match digest_of(before, part).zip(digest_of(after, part)) {
        Some((before, after)) => before != after,
        None => before.games != after.games,
    }
}

/// The digest of `part`; `None` for the lists of games, which have revisions.
pub(crate) fn digest_of(overview: &Overview, part: Part) -> Option<Digest> {
    match part {
        Part::Devices => Some(overview.devices),
        Part::Players => Some(overview.players),
        Part::Marks => Some(overview.marks),
        Part::Layouts => Some(overview.layouts),
        Part::Saves => Some(overview.saves),
        Part::Wanted => Some(overview.wanted),
        Part::Games => None,
    }
}

/// The items being received: two devices that give the same one do not write the same files.
#[derive(Default)]
struct Turns {
    taken: Mutex<BTreeSet<Item>>,
    freed: Notify,
}

impl Turns {
    async fn take(&self, item: &Item) -> Turn<'_> {
        loop {
            let freed = self.freed.notified();
            tokio::pin!(freed);
            // Before looking, so that an end just after is not missed.
            freed.as_mut().enable();
            if lock(&self.taken).insert(item.clone()) {
                return Turn {
                    turns: self,
                    item: item.clone(),
                };
            }
            freed.await;
        }
    }
}

pub(crate) struct Turn<'a> {
    turns: &'a Turns,
    item: Item,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        lock(&self.turns.taken).remove(&self.item);
        self.turns.freed.notify_waiters();
    }
}
