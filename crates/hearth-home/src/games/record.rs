//! What `hearth.json` says of a game.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::Path;

use hearth_id::{GameId, TITLE_LIMIT};
use hearth_save::{Contents, Digest, Entry};
use rustix::fs::OFlags;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{names, tree};

pub(super) const RECORD: &str = "hearth.json";

const FORMAT: u32 = 1;

/// Largest cover, in bytes: that of the consoles.
const COVER_LIMIT: usize = 8 << 20;

/// Names that the service gives, in the directory of a game.
const OURS: [&str; 4] = [
    RECORD,
    tree::NEW,
    CoverFormat::Png.name(),
    CoverFormat::Jpeg.name(),
];

/// What tells a version of a game from any other.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct GameKey {
    pub id: GameId,
    pub version: Digest,
}

/// What a console says of a game.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Description {
    pub id: GameId,
    pub title: String,
    /// The id of its system. The service need not know it.
    pub system: String,
    /// What this version of the service does not know, kept and passed on.
    #[serde(flatten)]
    other: Map<String, Value>,
}

impl Description {
    pub fn new(id: GameId, title: String, system: String) -> Self {
        Self {
            id,
            title,
            system,
            other: Map::new(),
        }
    }
}

/// A game that a console wants to send.
#[derive(Clone, Debug)]
pub struct Offer {
    pub game: Description,
    pub contents: Contents,
    /// The console's record of what was added to the game, passed on as it is.
    pub additions: Option<String>,
    /// A PNG or JPEG picture.
    pub cover: Option<Vec<u8>>,
}

impl Offer {
    pub fn key(&self) -> GameKey {
        GameKey {
            id: self.game.id,
            version: version_of(&self.contents, self.additions.as_deref()),
        }
    }

    pub(super) fn check(&self) -> Result<(), Refusal> {
        let title = &self.game.title;
        if title.trim().is_empty()
            || title.chars().count() > TITLE_LIMIT
            || title.contains(char::is_control)
        {
            return Err(Refusal::Title);
        }
        if !names::is_system(&self.game.system) {
            return Err(Refusal::System);
        }
        if tree::files(&self.contents).next().is_none() {
            return Err(Refusal::Empty);
        }
        if let Some(cover) = &self.cover
            && (cover.len() > COVER_LIMIT || CoverFormat::of(cover).is_none())
        {
            return Err(Refusal::Cover);
        }
        let mut on_disk = HashMap::new();
        for (path, entry) in self.contents.entries() {
            let is_file = match entry {
                Entry::File {
                    meaning: Some(_), ..
                } => return Err(Refusal::Meaning(path.to_owned())),
                Entry::File { .. } => true,
                Entry::Directory { .. } => false,
                Entry::Link { .. } | Entry::Hidden => continue,
            };
            let name = path.to_lowercase();
            if OURS.contains(&name.as_str()) {
                return Err(Refusal::Ours(path.to_owned()));
            }
            // Two directories can be one on such a disk, with the files of both.
            let twin = on_disk.insert(name, is_file);
            if twin.is_some_and(|twin| twin || is_file) {
                return Err(Refusal::Twice(path.to_owned()));
            }
        }
        Ok(())
    }
}

/// Why a game cannot be kept.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum Refusal {
    #[error("the title is empty, too long or not plain text")]
    Title,
    #[error("the system is not a short word of lowercase letters, digits and hyphens")]
    System,
    #[error("the game has no file")]
    Empty,
    #[error("the cover is too large, or neither a PNG nor a JPEG picture")]
    Cover,
    #[error("{0:?} is the name of a file of the service")]
    Ours(String),
    /// A disk that ignores case would keep one of the two.
    #[error("another file or directory differs from {0:?} by its case alone")]
    Twice(String),
    /// The digest of the contents would not tell its bytes.
    #[error("{0:?} is described by its meaning, as only a save can be")]
    Meaning(String),
}

/// The version of a game that holds `contents`, with the console's record of what was added
/// to it. Without additions it is the digest of the contents.
pub fn version_of(contents: &Contents, additions: Option<&str>) -> Digest {
    let tree = contents.digest();
    match additions {
        None => tree,
        Some(additions) => {
            let mut bytes = b"hearth game version 1\n".to_vec();
            bytes.extend_from_slice(tree.as_bytes());
            bytes.extend_from_slice(additions.as_bytes());
            Digest::of(&bytes)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum CoverFormat {
    Png,
    Jpeg,
}

impl CoverFormat {
    fn of(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(b"\xff\xd8\xff") {
            Some(Self::Jpeg)
        } else {
            None
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Png => "hearth.png",
            Self::Jpeg => "hearth.jpg",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(super) struct Cover {
    format: CoverFormat,
    pub digest: Digest,
}

impl Cover {
    /// Puts the cover beside the files of the game. None when `bytes` are no picture.
    pub fn write(root: &Path, bytes: &[u8]) -> io::Result<Option<Self>> {
        let Some(format) = CoverFormat::of(bytes) else {
            return Ok(None);
        };
        tree::write(root, format.name(), bytes)?;
        Ok(Some(Self {
            format,
            digest: Digest::of(bytes),
        }))
    }

    /// The picture, unless its bytes changed.
    pub fn read(&self, root: &Path) -> io::Result<Option<Vec<u8>>> {
        let mut bytes = Vec::new();
        let file = tree::open(root, self.format.name(), OFlags::RDONLY)?;
        io::copy(&mut io::Read::take(file, COVER_LIMIT as u64), &mut bytes)?;
        Ok((Digest::of(&bytes) == self.digest).then_some(bytes))
    }
}

/// `hearth.json`: all that is known of a game, beside its files.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(super) struct GameRecord {
    pub format: u32,
    pub game: Description,
    pub version: Digest,
    /// When it came, in seconds since 1970.
    pub added: u64,
    /// Whether it leaves once it is delivered.
    pub is_passing: bool,
    /// Whether a file was found without its digest.
    #[serde(default)]
    pub is_damaged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<Cover>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additions: Option<String>,
    pub contents: Contents,
    /// When each file last changed, in nanoseconds since 1970: a file with another date is
    /// not trusted. Empty until the game is whole.
    pub dates: BTreeMap<String, u64>,
}

impl GameRecord {
    /// The record of a game that is to be received, without its cover.
    pub fn new(offer: &Offer, is_passing: bool) -> Self {
        Self {
            format: FORMAT,
            game: offer.game.clone(),
            version: offer.key().version,
            added: 0,
            is_passing,
            is_damaged: false,
            cover: None,
            additions: offer.additions.clone(),
            contents: offer.contents.clone(),
            dates: BTreeMap::new(),
        }
    }

    pub fn read(root: &Path) -> io::Result<Self> {
        let invalid = |reason: &str| io::Error::new(io::ErrorKind::InvalidData, reason.to_owned());
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let mut bytes = Vec::new();
        io::copy(&mut tree::open(root, RECORD, OFlags::RDONLY)?, &mut bytes)?;
        if serde_json::from_slice::<Format>(&bytes)?.format != FORMAT {
            return Err(invalid("written by another version of the service"));
        }
        let record: Self = serde_json::from_slice(&bytes)?;
        if record.version != version_of(&record.contents, record.additions.as_deref()) {
            return Err(invalid("the version is not that of the contents"));
        }
        Ok(record)
    }

    pub fn write(&self, root: &Path) -> io::Result<()> {
        tree::write(root, RECORD, &serde_json::to_vec_pretty(self)?)
    }

    pub fn key(&self) -> GameKey {
        GameKey {
            id: self.game.id,
            version: self.version,
        }
    }

    /// Whether every file is in `root` with the size and the date it had when its digest was
    /// last right.
    pub fn is_unchanged(&self, root: &Path) -> bool {
        !self.is_damaged
            && tree::has_directories(root, &self.contents)
            && tree::files(&self.contents).all(|(path, _, size)| {
                fs::symlink_metadata(root.join(path)).is_ok_and(|found| {
                    found.is_file()
                        && found.len() == size
                        && self.dates.get(path) == Some(&tree::date(&found))
                })
            })
    }

    /// Whether every file is in `root` with its size.
    pub fn has_sizes(&self, root: &Path) -> bool {
        tree::files(&self.contents).all(|(path, _, size)| {
            fs::symlink_metadata(root.join(path))
                .is_ok_and(|found| found.is_file() && found.len() == size)
        })
    }
}
