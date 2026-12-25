//! A device of the home on the network: it finds the others, pairs with new ones, and keeps
//! what they share up to date, by what its [`Store`] holds and takes in.

use std::net::SocketAddr;
use std::sync::Arc;

use hearth_id::{GameId, ProfileId};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::devices::DeviceKind;
use crate::discovery::Discovery;
use crate::hub::{Hub, Role};
use crate::key::{PublicKey, SecretKey};
use crate::message::{ASK_LIMIT, Answer, Request, SERVICE_LIMIT};
use crate::pairing::{Digits, Introduction};
use crate::shared::GameKey;
use crate::store::Store;
use crate::transport::{Guests, Transport, TransportError};
use crate::{dial, session, wire};

pub struct NodeSettings {
    /// The key by which this device proves itself on the network.
    pub transport: SecretKey,
    /// Who it says it is while it is being paired.
    pub introduction: Introduction,
    /// Where it listens. Another port is taken when this one is not free.
    pub address: SocketAddr,
    /// Whether it looks for the others with DNS-SD, and lets itself be found.
    pub is_announced: bool,
}

/// A device paired outside the home: a friend's console. It may ask ([`Request::Ask`]), offer
/// a game ([`Request::TakeGame`]) and get the files of a game it was offered; nothing else.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Friend {
    pub key: PublicKey,
    pub transport: PublicKey,
    pub name: String,
}

/// Answers what other devices ask of the programs of this console. Blocks.
pub trait Services: Send + Sync + 'static {
    /// `None` when nothing serves `service`.
    fn answer(&self, from: &PublicKey, service: &str, body: &str) -> Option<String>;
}

/// Names a [`Candidate`], as long as the player adds a device.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct CandidateId(pub(crate) PublicKey);

/// A device that is also adding one.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Candidate {
    pub id: CandidateId,
    pub name: String,
    pub kind: DeviceKind,
}

/// Why two devices were not paired.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PairingFailure {
    /// The digits are not the same, or something was altered on the way.
    Different,
    /// The other device adds none now, or is pairing with a third one.
    Refused,
    /// The other device is a copy of this one, key included.
    SameKey,
    /// The other device went away, or nobody answered in time.
    Lost,
    /// Nothing answers there.
    NotFound,
}

/// A part of what a device keeps of its home.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    Devices,
    Players,
    Marks,
    Layouts,
    Saves,
    Games,
    Wanted,
}

/// Why a game was not brought here.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TransferFailure {
    NoRoom,
    /// This device does not take it.
    Refused,
    /// No device gives whole files of it.
    Damaged,
    /// The devices that had it have it no more.
    Gone,
    /// It could not be written here.
    Failed,
}

/// Where a game that was asked for is.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TransferState {
    /// No device that has it answers.
    Waiting,
    Copying {
        from: PublicKey,
        received: u64,
        size: u64,
    },
    Installing,
    Done,
    Failed(TransferFailure),
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Event {
    /// The devices that also are adding one, by name; the whole list each time.
    Candidates(Vec<Candidate>),
    /// The digits to show and compare, and who the other end says it is.
    Compare {
        digits: Digits,
        with: Introduction,
    },
    /// Both players confirmed. The user of [`Node`] then signs the entry of the device and
    /// calls [`Node::devices_changed`].
    Paired {
        with: Introduction,
        transport: PublicKey,
        address: SocketAddr,
    },
    PairingFailed(PairingFailure),
    Online {
        device: PublicKey,
        address: SocketAddr,
    },
    Offline {
        device: PublicKey,
    },
    /// Another device refuses this one because it was removed from the home.
    RemovedFromHome {
        by: PublicKey,
    },
    /// The store took something in: the interface reads it again.
    Learnt(Part),
    /// Saves of a game are being received, or no longer are.
    SavesArriving {
        player: ProfileId,
        game: GameId,
        is_over: bool,
    },
    Transfer {
        game: GameKey,
        state: TransferState,
    },
}

/// Why a request to another device has no answer.
#[derive(Debug, thiserror::Error)]
pub enum RequestError {
    #[error("the device is not connected")]
    Offline,
    #[error("the request is too large")]
    TooLarge,
    #[error("the device went away, or did not answer in time")]
    Lost,
    #[error("the device answered nothing that this one understands")]
    Misunderstood,
    /// Files come with the save or the game that they belong to.
    #[error("not a request to send alone")]
    NotAlone,
    #[error("what the device gave cannot be kept: {0}")]
    NotKept(String),
}

/// A device of the home on the network. Cheap to clone; everything runs on tokio, and ends when
/// the last clone is dropped.
#[derive(Clone)]
pub struct Node(Arc<Running>);

struct Running {
    hub: Arc<Hub>,
    port: u16,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.hub.routes.stop_discovery();
        self.hub.end();
        self.hub.transport.hang_up();
    }
}

impl Node {
    /// Opens the network, and speaks to the devices that `store` says are of the home.
    pub async fn start(
        settings: NodeSettings,
        store: Arc<dyn Store>,
        services: Arc<dyn Services>,
    ) -> Result<(Self, mpsc::UnboundedReceiver<Event>), TransportError> {
        let guests = Arc::new(Guests::default());
        let own_transport = settings.transport.public();
        let transport = Transport::open_at(&settings.transport, guests.clone(), settings.address)?;
        let port = transport.port()?;
        let (sender, events) = mpsc::unbounded_channel();
        let hub = Arc::new(Hub::new(
            settings.introduction,
            (transport, own_transport, guests),
            store,
            services,
            sender,
        ));
        let node = Self(Arc::new(Running {
            hub: hub.clone(),
            port,
        }));
        hub.refresh().await;
        if settings.is_announced {
            match Discovery::start(port, &own_transport) {
                Ok((discovery, sightings)) => {
                    hub.routes.set_discovery(discovery);
                    hub.spawn(dial::watch(hub.clone(), sightings));
                }
                // The addresses that are known still lead to the others.
                Err(error) => tracing::warn!(%error, "cannot look for devices on the network"),
            }
        }
        hub.spawn(dial::welcome(hub.clone()));
        hub.spawn(dial::dial(hub.clone()));
        Ok((node, events))
    }

    /// The port on which it listens.
    pub fn port(&self) -> u16 {
        self.0.port
    }

    /// The list of devices of the store changed on this device: who may connect follows at
    /// once.
    pub fn devices_changed(&self) {
        let hub = self.0.hub.clone();
        self.0.hub.spawn(async move {
            hub.refresh().await;
            for session in hub.sessions() {
                session.look_again();
                session.tell_changed(Some(Part::Devices));
            }
        });
    }

    /// Replaces the friends' consoles that may connect.
    pub fn set_friends(&self, friends: Vec<Friend>) {
        self.0.hub.set_friends(friends);
    }

    /// Something else changed in the store: those connected are told.
    pub fn changed(&self) {
        for session in self.0.hub.sessions() {
            // A player who was added here makes saves of the others wanted.
            session.look_again();
            session.tell_changed(None);
        }
    }

    /// The player adds a device: this one looks for those that do too, and shows itself.
    pub fn open_pairing(&self) {
        self.0.hub.meeting.open(&self.0.hub);
    }

    /// Ends the pairing under way too. No event follows here.
    pub fn close_pairing(&self) {
        self.0.hub.meeting.close(&self.0.hub);
    }

    /// The player chose a device of [`Event::Candidates`]. It is ignored while another is being
    /// paired.
    pub fn pair(&self, with: CandidateId) {
        self.0.hub.meeting.pair(&self.0.hub, with);
    }

    /// The player typed the address of a device, for a network where none finds the others:
    /// one to pair with while pairing is open, and otherwise one of the home.
    pub fn pair_at(&self, address: SocketAddr) {
        let hub = &self.0.hub;
        if hub.meeting.is_open() {
            hub.meeting.pair_at(hub, address);
        } else {
            hub.routes.try_at(address);
        }
    }

    /// The player compared the digits of [`Event::Compare`].
    pub fn answer_pairing(&self, digits_are_the_same: bool) {
        self.0.hub.meeting.answer(digits_are_the_same);
    }

    /// Brings a game from whichever device has this version, now or when one appears. The node
    /// forgets it when it stops: its user asks again at the next start.
    pub fn fetch(&self, game: GameKey) {
        self.0.hub.jobs.fetch(&self.0.hub, game, None);
    }

    /// Stops bringing it. What was received stays, unless `forget`.
    pub fn stop_fetching(&self, game: &GameKey, forget: bool) {
        self.0.hub.jobs.stop(&self.0.hub, game, forget);
    }

    /// While true, games wait and saves go on: a game that uses the network is in front. Those
    /// that others fetch from here wait too.
    pub fn hold_games(&self, held: bool) {
        let hub = &self.0.hub;
        hub.jobs.hold(held);
        if !held {
            // They try again once they are told of something.
            for session in hub.sessions() {
                session.tell_changed(None);
            }
        }
    }

    /// One request to a device that is connected. A cover goes to the store, and the answer
    /// only says its size. A friend may get the files of a game once it is sent to it.
    pub async fn request(
        &self,
        device: &PublicKey,
        request: Request,
    ) -> Result<Answer, RequestError> {
        let hub = &self.0.hub;
        let session = hub.session_with(device).ok_or(RequestError::Offline)?;
        match request {
            Request::File { .. } => Err(RequestError::NotAlone),
            Request::Cover { game, size } => session::fetch_cover(hub, &session, game, size).await,
            request => {
                match &request {
                    Request::Ask { service, body }
                        if service.len() > SERVICE_LIMIT || body.len() > ASK_LIMIT =>
                    {
                        return Err(RequestError::TooLarge);
                    }
                    Request::TakeGame(game) if session.peer.role == Role::Friend => {
                        hub.offer_to_friend(*device, game.clone());
                    }
                    _ => {}
                }
                Ok(wire::ask(&session.connection, &request).await?.0)
            }
        }
    }

    /// Leaves the network, and returns once nothing reads or writes the store any more. The port
    /// is free a moment after the last clone is dropped.
    pub async fn stop(&self) {
        let hub = &self.0.hub;
        hub.routes.stop_discovery();
        hub.end();
        hub.leave().await;
    }
}
