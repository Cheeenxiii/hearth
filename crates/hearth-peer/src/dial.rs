//! Reaching the devices of the home: where each may be, and when to try again.
//!
//! An address comes from what a device announces, from the last connection with it, for the
//! networks that block multicast, or from the player. Each device that is known and not
//! connected is tried at once, then less and less often, and at once again when it is seen.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::{Instant, sleep_until, timeout};

use crate::discovery::{Discovery, Found, Sighting, Sightings};
use crate::hub::{Hub, lock};
use crate::key::PublicKey;
use crate::session;
use crate::transport::{TransportError, Use};

/// How long an address may take to answer.
const PATIENCE: Duration = Duration::from_secs(4);

const FIRST_WAIT: Duration = Duration::from_millis(250);
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// Addresses typed by the player that are kept.
const MAX_TYPED: usize = 4;

/// Announcements kept, far more than a network of a home has. Anyone there can make some.
const MAX_FOUND: usize = 128;

/// Addresses of one device tried in a row.
const MAX_TRIED: usize = 12;

/// Handshakes with devices that connect, at once.
const MAX_ARRIVING: usize = 32;

#[derive(Default)]
pub(crate) struct Routes {
    state: Mutex<State>,
    /// Something may be tried sooner than thought.
    wake: Notify,
}

#[derive(Default)]
struct State {
    routes: BTreeMap<Target, Route>,
    /// Where each device that was connected or paired last answered.
    proven: BTreeMap<PublicKey, SocketAddr>,
    /// The devices that announce themselves, by their random names.
    found: BTreeMap<String, Found>,
    discovery: Option<Discovery>,
}

/// What is tried until it answers.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Target {
    /// The device of this transport key, wherever it may be.
    Device(PublicKey),
    /// Whichever device of the home is at an address that the player typed.
    Address(SocketAddr),
}

/// When to try a target.
struct Route {
    wait: Duration,
    next: Instant,
    is_tried: bool,
}

impl Default for Route {
    fn default() -> Self {
        Self {
            wait: FIRST_WAIT,
            next: Instant::now(),
            is_tried: false,
        }
    }
}

impl Routes {
    pub(crate) fn set_discovery(&self, discovery: Discovery) {
        lock(&self.state).discovery = Some(discovery);
    }

    pub(crate) fn stop_discovery(&self) {
        if let Some(discovery) = lock(&self.state).discovery.take() {
            discovery.stop();
        }
    }

    /// Announces whether the player adds a device.
    pub(crate) fn announce(&self, is_pairing: bool) {
        if let Some(discovery) = &lock(&self.state).discovery
            && let Err(error) = discovery.announce(is_pairing)
        {
            tracing::warn!(%error, "cannot announce this device");
        }
    }

    /// The transport keys of the devices to reach.
    pub(crate) fn set_known(&self, known: BTreeSet<PublicKey>) {
        let mut state = lock(&self.state);
        state.routes.retain(|target, _| match target {
            Target::Device(key) => known.contains(key),
            Target::Address(_) => true,
        });
        for key in known {
            state.routes.entry(Target::Device(key)).or_default();
        }
        drop(state);
        self.wake.notify_one();
    }

    /// The device of `transport` was at `address`.
    pub(crate) fn remember(&self, transport: PublicKey, address: SocketAddr) {
        let mut state = lock(&self.state);
        state.proven.insert(transport, address);
        state.routes.remove(&Target::Address(address));
    }

    /// The player typed the address of one of the devices that are not connected.
    pub(crate) fn try_at(&self, address: SocketAddr) {
        let mut state = lock(&self.state);
        let known = state
            .proven
            .iter()
            .find(|(_, proven)| **proven == address)
            .map(|(transport, _)| Target::Device(*transport))
            .filter(|target| state.routes.contains_key(target));
        let typed = state
            .routes
            .keys()
            .filter(|target| matches!(target, Target::Address(_)));
        if known.is_none() && typed.count() >= MAX_TYPED {
            // None of the others answered: the last one typed counts.
            state
                .routes
                .retain(|target, _| matches!(target, Target::Device(_)));
        }
        let target = known.unwrap_or(Target::Address(address));
        state.routes.entry(target).or_default().hurry();
        drop(state);
        self.wake.notify_one();
    }

    /// The device of `transport` answered as one of the home: it is tried soon once it leaves.
    pub(crate) fn has_answered(&self, transport: &PublicKey) {
        if let Some(route) = lock(&self.state)
            .routes
            .get_mut(&Target::Device(*transport))
        {
            route.hurry();
        }
    }

    /// The device of `transport` is no longer connected.
    pub(crate) fn has_left(&self, transport: &PublicKey) {
        if let Some(route) = lock(&self.state)
            .routes
            .get_mut(&Target::Device(*transport))
        {
            route.postpone();
        }
        self.wake.notify_one();
    }

    /// The addresses at which devices that also add one are.
    pub(crate) fn pairing(&self) -> Vec<(String, Vec<SocketAddr>)> {
        lock(&self.state)
            .found
            .iter()
            .filter(|(_, found)| found.is_pairing)
            .map(|(name, found)| (name.clone(), found.addresses.clone()))
            .collect()
    }

    fn see(&self, sighting: Sighting) {
        let mut state = lock(&self.state);
        match sighting {
            Sighting::Found(name, found) => {
                for (target, route) in &mut state.routes {
                    if matches!(target, Target::Device(key) if found.tag.is_of(key)) {
                        route.hurry();
                    }
                }
                if state.found.len() < MAX_FOUND || state.found.contains_key(&name) {
                    state.found.insert(name, found);
                }
            }
            Sighting::Gone(name) => {
                state.found.remove(&name);
            }
        }
        drop(state);
        self.wake.notify_one();
    }

    /// What to try now, each with its addresses, and when the next one is due.
    fn due(
        &self,
        is_connected: impl Fn(&PublicKey) -> bool,
    ) -> (Vec<(Target, Vec<SocketAddr>)>, Option<Instant>) {
        let mut state = lock(&self.state);
        let State {
            routes,
            proven,
            found,
            ..
        } = &mut *state;
        let is_one_away = routes
            .keys()
            .any(|target| matches!(target, Target::Device(key) if !is_connected(key)));
        let now = Instant::now();
        let mut due = Vec::new();
        let mut next: Option<Instant> = None;
        for (target, route) in routes {
            let addresses = match target {
                Target::Device(key) if !is_connected(key) => addresses_of(key, proven, found),
                Target::Address(address) if is_one_away => vec![*address],
                _ => continue,
            };
            if route.is_tried || addresses.is_empty() {
                continue;
            }
            if route.next > now {
                next = Some(next.map_or(route.next, |next| next.min(route.next)));
                continue;
            }
            route.is_tried = true;
            due.push((*target, addresses));
        }
        (due, next)
    }

    fn was_tried(&self, target: &Target) {
        if let Some(route) = lock(&self.state).routes.get_mut(target) {
            route.is_tried = false;
            route.postpone();
        }
        self.wake.notify_one();
    }
}

/// Where the device of `transport` may be, the likeliest first.
fn addresses_of(
    transport: &PublicKey,
    proven: &BTreeMap<PublicKey, SocketAddr>,
    found: &BTreeMap<String, Found>,
) -> Vec<SocketAddr> {
    let mut addresses: Vec<SocketAddr> = proven.get(transport).copied().into_iter().collect();
    for address in found
        .values()
        .filter(|found| found.tag.is_of(transport))
        .flat_map(|found| &found.addresses)
    {
        if !addresses.contains(address) && addresses.len() < MAX_TRIED {
            addresses.push(*address);
        }
    }
    addresses
}

impl Route {
    /// It is likely to answer now.
    fn hurry(&mut self) {
        self.wait = FIRST_WAIT;
        self.next = Instant::now();
    }

    fn postpone(&mut self) {
        self.next = Instant::now() + self.wait;
        self.wait = (2 * self.wait).min(LONGEST_WAIT);
    }
}

/// Follows what the devices around announce.
pub(crate) async fn watch(hub: Arc<Hub>, sightings: Sightings) {
    while let Some(sighting) = sightings.next().await {
        hub.routes.see(sighting);
        hub.meeting.look_around();
    }
}

/// Connects to each device of the home that is not there.
pub(crate) async fn dial(hub: Arc<Hub>) {
    loop {
        let (due, next) = hub.routes.due(|transport| hub.is_connected(transport));
        for (target, addresses) in due {
            let caller = hub.clone();
            hub.spawn(async move {
                reach(&caller, &target, addresses).await;
                caller.routes.was_tried(&target);
            });
        }
        tokio::select! {
            () = hub.routes.wake.notified() => {}
            () = async {
                match next {
                    Some(next) => sleep_until(next).await,
                    None => std::future::pending().await,
                }
            } => {}
        }
    }
}

async fn reach(hub: &Arc<Hub>, target: &Target, addresses: Vec<SocketAddr>) {
    for address in addresses {
        if matches!(target, Target::Device(key) if hub.is_connected(key)) {
            return;
        }
        match call(hub, address).await {
            Ok(()) => return,
            Err(TransportError::Removed) => {
                if let Target::Device(key) = target
                    && let Some(peer) = hub.peer(key)
                {
                    hub.removed_by(&peer);
                }
                return;
            }
            Err(error) => tracing::debug!(%error, "a device of the home is not there"),
        }
    }
}

/// Connects to whichever device of the home is at `address`.
async fn call(hub: &Arc<Hub>, address: SocketAddr) -> Result<(), TransportError> {
    let connection = timeout(PATIENCE, hub.transport.connect(address, Use::Exchange))
        .await
        .map_err(|_| TransportError::Unreachable("it takes too long".to_owned()))??;
    session::begin(hub, connection, hub.own_transport);
    Ok(())
}

/// Lets in the devices that connect.
pub(crate) async fn welcome(hub: Arc<Hub>) {
    let arriving = Arc::new(tokio::sync::Semaphore::new(MAX_ARRIVING));
    while let Some(arrival) = hub.transport.next().await {
        // One that is dropped is refused, and tries again.
        let Ok(place) = arriving.clone().try_acquire_owned() else {
            continue;
        };
        let host = hub.clone();
        hub.spawn(async move {
            let admitted = timeout(PATIENCE, host.transport.admit(arrival)).await;
            drop(place);
            match admitted {
                Ok(Ok(connection)) => {
                    let opened_by = connection.peer;
                    match connection.purpose {
                        Use::Exchange => session::begin(&host, connection, opened_by),
                        Use::Pairing => crate::meeting::receive(&host, connection),
                    }
                }
                Ok(Err(error)) => tracing::debug!(%error, "a device was not let in"),
                Err(_) => tracing::debug!("a device took too long to connect"),
            }
        });
    }
}
