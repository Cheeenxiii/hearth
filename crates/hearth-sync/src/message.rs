//! What the shell and the program say to each other, in JSON.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hearth_peer::{
    Answer, CandidateId, CoverSize, Friend, GameKey, GameList, Introduction, Item, KeyError,
    Layout, Marks, NodeSettings, Offer, Overview, Player, PublicKey, Reception, Request,
    RequestError, SaveHead, SaveKey, SaveOffer, SecretKey, Statements, StoreError, Wanted,
};
use hearth_save::Digest;
use serde::{Deserialize, Serialize};

/// How long the shell takes at most for a call that reads or writes little.
const PROMPT: Duration = Duration::from_secs(60);

/// How long another program of the console takes at most to answer.
pub(crate) const ASK_TIME: Duration = Duration::from_secs(30);

/// The settings of the node, with the one key that the program is given.
#[derive(Serialize, Deserialize)]
pub(crate) struct Start {
    /// In PKCS #8, in base64.
    transport: String,
    introduction: Introduction,
    address: SocketAddr,
    is_announced: bool,
}

impl Start {
    pub(crate) fn new(settings: &NodeSettings) -> Self {
        Self {
            transport: STANDARD.encode(settings.transport.to_pkcs8()),
            introduction: settings.introduction.clone(),
            address: settings.address,
            is_announced: settings.is_announced,
        }
    }

    pub(crate) fn settings(self) -> Result<NodeSettings, KeyError> {
        let key = STANDARD
            .decode(&self.transport)
            .map_err(|_| KeyError::Invalid)?;
        Ok(NodeSettings {
            transport: SecretKey::from_pkcs8(&key)?,
            introduction: self.introduction,
            address: self.address,
            is_announced: self.is_announced,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Started {
    /// The port on which the node listens.
    Port(u16),
    Failed(String),
}

/// What the shell tells the node, as the methods of [`Node`](hearth_peer::Node) that answer
/// nothing.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Command {
    DevicesChanged,
    SetFriends(Vec<Friend>),
    Changed,
    OpenPairing,
    ClosePairing,
    Pair(CandidateId),
    PairAt(SocketAddr),
    AnswerPairing(bool),
    Fetch(GameKey),
    StopFetching { game: GameKey, forget: bool },
    HoldGames(bool),
}

/// A call of [`Store`](hearth_peer::Store).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Call {
    Overview,
    Devices,
    LearnDevices(Statements),
    Players,
    LearnPlayers(Vec<Player>),
    Marks,
    LearnMarks(Vec<Marks>),
    Layouts,
    LearnLayouts(Vec<Layout>),
    Saves,
    Lacking(Vec<SaveHead>),
    EarlierSaves(SaveKey),
    Games(PublicKey),
    LearnGames {
        device: PublicKey,
        list: GameList,
    },
    LackingCovers(PublicKey),
    Cover {
        game: GameKey,
        size: CoverSize,
    },
    /// The image is in the bytes of the frame.
    LearnCover {
        game: GameKey,
        size: CoverSize,
    },
    Wanted,
    LearnWanted(Vec<Wanted>),
    Offer(Item),
    Source {
        item: Item,
        digest: Digest,
    },
    Receive {
        from: PublicKey,
        offer: Box<Offer>,
    },
    Sink {
        item: Item,
        digest: Digest,
    },
    Received {
        item: Item,
        digest: Digest,
    },
    Commit(Item),
    Abandon(Item),
    TakeGame {
        from: PublicKey,
        game: GameKey,
    },
    KeepsGame(GameKey),
    RemoveGame(GameKey),
}

impl Call {
    /// How long the answer may take. What reads, copies or deletes a whole game takes as long
    /// as the game is large.
    pub(crate) fn time_limit(&self) -> Option<Duration> {
        match self {
            Self::Receive { .. }
            | Self::Received { .. }
            | Self::Commit(_)
            | Self::Abandon(_)
            | Self::RemoveGame(_) => None,
            _ => Some(PROMPT),
        }
    }
}

/// A call of [`Services`](hearth_peer::Services).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub(crate) struct Ask {
    pub from: PublicKey,
    pub service: String,
    pub body: String,
}

/// What the shell answers to a [`Call`] or an [`Ask`].
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Reply {
    Done,
    Overview(Overview),
    Devices(Statements),
    Players(Vec<Player>),
    Marks(Vec<Marks>),
    Layouts(Vec<Layout>),
    Saves(Vec<SaveHead>),
    Lacking(Vec<SaveKey>),
    EarlierSaves(Vec<SaveOffer>),
    Games(Option<GameList>),
    LackingCovers(Vec<GameKey>),
    /// Whether there is one, in the bytes of the frame.
    Cover(bool),
    Wanted(Vec<Wanted>),
    Offer(Option<Offer>),
    /// The descriptor comes with the frame.
    File,
    Reception(Reception),
    Is(bool),
    Told(Option<String>),
    Failed(Fault),
}

/// A [`StoreError`], as it crosses the link.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Fault {
    NoRoom,
    Damaged,
    Gone,
    /// The number of an error of the system.
    Os(i32),
    Other(String),
}

impl From<StoreError> for Fault {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NoRoom => Self::NoRoom,
            StoreError::Damaged => Self::Damaged,
            StoreError::Gone => Self::Gone,
            StoreError::Io(error) => error
                .raw_os_error()
                .map_or_else(|| Self::Other(error.to_string()), Self::Os),
            StoreError::Other(text) => Self::Other(text),
        }
    }
}

impl From<Fault> for StoreError {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::NoRoom => Self::NoRoom,
            Fault::Damaged => Self::Damaged,
            Fault::Gone => Self::Gone,
            Fault::Os(number) => Self::Io(io::Error::from_raw_os_error(number)),
            Fault::Other(text) => Self::Other(text),
        }
    }
}

/// A request for another device.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub(crate) struct Asked {
    pub device: PublicKey,
    pub request: Request,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Answered {
    Answer(Box<Answer>),
    Offline,
    TooLarge,
    Lost,
    Misunderstood,
    NotKept(String),
    NotAlone,
}

impl From<Result<Answer, RequestError>> for Answered {
    fn from(result: Result<Answer, RequestError>) -> Self {
        match result {
            Ok(answer) => Self::Answer(Box::new(answer)),
            Err(RequestError::Offline) => Self::Offline,
            Err(RequestError::TooLarge) => Self::TooLarge,
            Err(RequestError::Lost) => Self::Lost,
            Err(RequestError::Misunderstood) => Self::Misunderstood,
            Err(RequestError::NotKept(why)) => Self::NotKept(why),
            Err(RequestError::NotAlone) => Self::NotAlone,
        }
    }
}

impl From<Answered> for Result<Answer, RequestError> {
    fn from(answered: Answered) -> Self {
        Err(match answered {
            Answered::Answer(answer) => return Ok(*answer),
            Answered::Offline => RequestError::Offline,
            Answered::TooLarge => RequestError::TooLarge,
            Answered::Lost => RequestError::Lost,
            Answered::Misunderstood => RequestError::Misunderstood,
            Answered::NotKept(why) => RequestError::NotKept(why),
            Answered::NotAlone => RequestError::NotAlone,
        })
    }
}
