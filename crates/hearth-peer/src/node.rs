//! A device of the home on the network: it finds the others, pairs with new ones, and keeps
//! what they share up to date, by what its [`Store`] holds and takes in.

use std::net::SocketAddr;
use std::sync::Arc;

use hearth_id::{GameId, ProfileId};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::devices::DeviceKind;
use crate::key::{PublicKey, SecretKey};
use crate::message::{Answer, Request};
use crate::pairing::{Digits, Introduction};
use crate::shared::GameKey;
use crate::store::Store;
use crate::transport::{Guests, Transport, TransportError};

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
pub struct CandidateId(PublicKey);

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
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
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
    #[error("what the device gave cannot be kept: {0}")]
    NotKept(String),
}

/// A device of the home on the network. Cheap to clone; everything runs on tokio.
#[derive(Clone)]
pub struct Node {
    transport: Transport,
    port: u16,
}

impl Node {
    pub async fn start(
        settings: NodeSettings,
        _store: Arc<dyn Store>,
        _services: Arc<dyn Services>,
    ) -> Result<(Self, mpsc::UnboundedReceiver<Event>), TransportError> {
        let guests = Arc::new(Guests::default());
        let transport = Transport::open_at(&settings.transport, guests, settings.address)?;
        let port = transport.port()?;
        let (_, events) = mpsc::unbounded_channel();
        Ok((Self { transport, port }, events))
    }

    /// The port on which it listens.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The list of devices of the store changed on this device: who may connect follows at
    /// once.
    pub fn devices_changed(&self) {}

    /// Replaces the friends' consoles that may connect.
    pub fn set_friends(&self, _friends: Vec<Friend>) {}

    /// Something else changed in the store: those connected are told.
    pub fn changed(&self) {}

    /// The player adds a device: this one looks for those that do too, and shows itself.
    pub fn open_pairing(&self) {}

    pub fn close_pairing(&self) {}

    /// The player chose a device of [`Event::Candidates`].
    pub fn pair(&self, _with: CandidateId) {}

    /// The player typed an address.
    pub fn pair_at(&self, _address: SocketAddr) {}

    /// The player compared the digits of [`Event::Compare`].
    pub fn answer_pairing(&self, _digits_are_the_same: bool) {}

    /// Brings a game from whichever device has this version, now or when one appears.
    pub fn fetch(&self, _game: GameKey) {}

    /// Stops bringing it. What was received stays, unless `forget`.
    pub fn stop_fetching(&self, _game: &GameKey, _forget: bool) {}

    /// While true, games wait and saves go on: a game that uses the network is in front.
    pub fn hold_games(&self, _held: bool) {}

    /// One request to a device that is connected.
    pub async fn request(
        &self,
        _device: &PublicKey,
        _request: Request,
    ) -> Result<Answer, RequestError> {
        Err(RequestError::Offline)
    }

    /// Leaves the network, and returns once nothing reads or writes the store any more.
    pub async fn stop(&self) {
        self.transport.close().await;
    }
}
