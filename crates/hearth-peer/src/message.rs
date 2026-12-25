//! What two devices of a home say to each other once connected.
//!
//! Each request has a stream of its own: its size on four bytes, big-endian, then JSON; the
//! answer in the same form, then the end of the stream. The answer to [`Request::File`] and
//! to [`Request::Cover`] is followed by the bytes themselves. A device pulls what it lacks,
//! so what enters is always checked by the one that keeps it. Unknown fields are ignored; an
//! unknown request is answered by [`Answer::Unsupported`].

use hearth_save::Digest;
use serde::{Deserialize, Serialize};

use crate::devices::Statements;
use crate::key::PublicKey;
use crate::shared::{
    CoverSize, GameKey, GameList, Layout, Marks, Player, SaveHead, SaveKey, SaveOffer, Wanted,
};
use crate::store::{Item, Offer, Overview};

/// Bytes of a request at most, whose largest is a list of devices.
pub const REQUEST_LIMIT: usize = 4 << 20;

/// Bytes of the JSON of an answer at most.
pub const ANSWER_LIMIT: usize = 32 << 20;

/// Bytes of what [`Request::Ask`] carries at most, each way.
pub const ASK_LIMIT: usize = 64 << 10;

/// Bytes of a cover at most.
pub const COVER_LIMIT: u64 = 16 << 20;

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Request {
    Overview,
    /// Something changed: the other end looks at the overview again when it can.
    Changed,
    /// Gives a list of devices, and asks for that of the other end.
    Devices(Statements),
    Players,
    Marks,
    Layouts,
    Saves,
    EarlierSaves(SaveKey),
    Games(PublicKey),
    Wanted,
    Offer(Item),
    File {
        item: Item,
        digest: Digest,
        offset: u64,
    },
    Cover {
        game: GameKey,
        size: CoverSize,
    },
    /// Sends a game: the other end fetches it from this one.
    TakeGame(GameKey),
    KeepsGame(GameKey),
    RemoveGame(GameKey),
    /// A request of another program of the console, for whichever serves `service` there.
    Ask {
        service: String,
        body: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    Overview(Overview),
    Done,
    Devices(Statements),
    Players(Vec<Player>),
    Marks(Vec<Marks>),
    Layouts(Vec<Layout>),
    Saves(Vec<SaveHead>),
    EarlierSaves(Vec<SaveOffer>),
    Games(Option<GameList>),
    Wanted(Vec<Wanted>),
    Offer(Option<Offer>),
    /// The bytes that follow, from the offset that was asked.
    Bytes(u64),
    Yes,
    No,
    /// What another program of the console answers.
    Told(String),
    /// Not here any more.
    Gone,
    /// The other end has no right to ask this.
    Refused,
    /// This version does not know the request.
    Unsupported,
    /// It failed here, whatever was asked.
    Failed,
}
