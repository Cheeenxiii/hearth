//! The devices of a home, and what they exchange over the local network
//! ([ADR 0070](../../../docs/adr/0070-one-home-of-paired-devices.md),
//! [ADR 0093](../../../docs/adr/0093-the-protocol-between-devices.md)).

mod address;
mod devices;
mod dial;
mod discovery;
mod games;
mod hub;
mod key;
mod meeting;
mod message;
mod node;
mod pairing;
mod serve;
mod session;
mod shared;
mod store;
mod transfer;
mod transport;
mod wire;

#[cfg(test)]
extern crate self as hearth_peer;
#[cfg(test)]
mod tests;

pub use devices::{
    Changes, Device, DeviceKind, DeviceList, ListError, MAX_DEVICE_NAME, MAX_ENTRIES, Statement,
    Statements, is_device_name,
};
pub use key::{InvalidHex, KeyError, PublicKey, SecretKey, Signature};
pub use message::{ANSWER_LIMIT, ASK_LIMIT, Answer, COVER_LIMIT, REQUEST_LIMIT, Request};
pub use node::{
    Candidate, CandidateId, Event, Friend, Node, NodeSettings, PairingFailure, Part, RequestError,
    Services, TransferFailure, TransferState,
};
pub use pairing::{Digits, Introduction, Random, Side};
pub use shared::{
    CoverSize, GameKey, GameList, GameOffer, Layout, ListedGame, Marks, PlayTime, Player,
    PlayerLook, SaveHead, SaveKey, SaveOffer, Wanted,
};
pub use store::{Item, MissingFile, Offer, Overview, Reception, Store, StoreError, StoreResult};
pub use transport::{
    Access, Arrival, Closing, Connection, Guests, PORT, Standing, Transport, TransportError, Use,
};
