//! What the devices of a home tell each other: players, what each did with a game, the saves
//! and the games that each device holds.

use std::collections::{BTreeMap, BTreeSet};

use hearth_id::{GameId, ProfileId};
use hearth_save::{Contents, Digest, Record, RevisionId, Shared};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::key::PublicKey;

/// A player of the home, by the profiles that the player said are the same.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Player {
    pub ids: BTreeSet<ProfileId>,
    pub look: Shared<PlayerLook>,
}

/// What a profile shows. A console that never named one keeps its number, which it words in
/// its own language.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PlayerLook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
    pub avatar: String,
}

/// What a player did with a game, beside the saves.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Marks {
    /// Any of the ids of the player.
    pub player: ProfileId,
    pub game: GameId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favourite: Option<Shared<bool>>,
    /// The time played on each console, which that console alone counts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plays: BTreeMap<PublicKey, PlayTime>,
}

/// The buttons that a player gave to a game, which all the players of a console share.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Layout {
    pub game: GameId,
    /// As the shell stores them.
    pub buttons: Shared<Value>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PlayTime {
    pub seconds: u64,
    /// In seconds since 1970, by the clock of that console: it orders tiles, nothing else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_played: Option<i64>,
}

/// One state of the save of a player.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct SaveKey {
    /// Any of the ids of the player.
    pub player: ProfileId,
    pub game: GameId,
    pub revision: RevisionId,
}

/// What tells whether a device needs a save. There is one for each state that waits beside
/// others for the player's choice.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SaveHead {
    #[serde(flatten)]
    pub key: SaveKey,
    /// `None` for a save that the player deleted everywhere.
    pub content: Option<Digest>,
    pub size: u64,
}

/// A save, whole but for the bytes of its files.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SaveOffer {
    pub player: ProfileId,
    pub game: GameId,
    /// The title of the game, for a console that does not have it.
    pub title: String,
    pub record: Record,
    pub contents: Contents,
}

impl SaveOffer {
    pub fn key(&self) -> SaveKey {
        SaveKey {
            player: self.player,
            game: self.game,
            revision: self.record.revision.id,
        }
    }
}

/// A game as it is on a device: an update or a disc more makes another version.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct GameKey {
    pub game: GameId,
    /// The digest of its files.
    pub version: Digest,
}

/// The games of one device. Only that device changes its list; the others pass it on.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct GameList {
    /// Grows with each change.
    pub revision: u64,
    pub games: Vec<ListedGame>,
}

/// What the page of all the games shows of one, whether its device answers or not.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ListedGame {
    #[serde(flatten)]
    pub key: GameKey,
    pub title: String,
    pub system: String,
    pub size: u64,
    /// In seconds since 1970, by the clock of the device.
    pub added: i64,
    /// The digest of the small cover, to ask for once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<Digest>,
    /// The format of its saves; `None` for the first one of its system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_format: Option<String>,
}

/// A game, whole but for the bytes of its files.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GameOffer {
    #[serde(flatten)]
    pub listed: ListedGame,
    /// Its files, by their paths in the directory of the game.
    pub contents: Contents,
    /// What the files cannot tell: how the engine opens them, what an update hides, the
    /// record of additions. The library writes and checks it.
    pub record: Map<String, Value>,
}

/// A game that a player asked for while no device that has it answered.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct Wanted {
    #[serde(flatten)]
    pub key: GameKey,
    /// The console that asks.
    pub by: PublicKey,
}

/// A cover of a game.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CoverSize {
    /// The one that every device keeps of the games of the others.
    Small,
    Full,
}
