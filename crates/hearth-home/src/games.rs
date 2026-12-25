//! The games that the service keeps in its own directory
//! ([ADR 0085](../../../docs/adr/0085-the-home-service.md)).
//!
//! ```text
//! <data>/games/<system>/<title>/              a game, its files as they came
//! <data>/games/<system>/<title>/hearth.json   all that is known of it
//! <data>/games/<system>/<title>/hearth.png    its cover, or hearth.jpg
//! <data>/incoming/games/<id>-<version>/       the same, while its files come
//! <data>/incoming/games/<id>-<version>.removed/  a game being deleted
//! ```
//!
//! `hearth.json` is the only record. A game with a file of one of these names beside it is
//! refused, so that its own files keep the paths they came with. Its links, and the files
//! that an overlay hides, are written in the record alone: nothing here is ever a link.
//! Whether a file can be run is there too, not in its permissions.
//!
//! # A game that comes
//! 1. Its directory is made in `incoming/games/`, with its folders, and links to the files
//!    that another version of the game has already.
//! 2. `hearth.json` is put there, synced. *Cut before this*, the directory cannot go on, and
//!    the next start deletes it.
//! 3. Its files are received, each under its own name. *Cut here*, each goes on from its
//!    length. Its digest is not known, nor is it certain that all its bytes reached the disk,
//!    so it is read again whole at step 4.
//! 4. Every file is read for its digest and synced, when it is whole or at the end. One that
//!    has another digest, or could not be written, is deleted, to be sent again.
//! 5. The file system is synced, then `hearth.json` is replaced by one with the date of each
//!    file. *Cut here*, the next transfer finds every file there and does step 4 again.
//! 6. The directory is renamed into `games/`, and that is synced. *Cut here*, it is in one
//!    place or the other, whole in both. The console is told of a success after this only,
//!    and told that a game is already here only once this is synced too.
//!
//! # A game that leaves
//! 1. Its directory is renamed into `incoming/games/`, as `.removed`, and that is synced.
//!    *Cut here*, the game is still there or is gone, never half of it.
//! 2. It is deleted. *Cut here*, the next start does it.
//!
//! # A change of a record
//! A new `hearth.json` is written aside, synced, and renamed over the old one: one of the two
//! is there. A new cover comes before the record that names it.
//!
//! # Several threads
//! One at a time changes a version of a game: a transfer, a removal, a new record. It holds
//! a [`Claim`], not the lock on the state, which nobody holds while a file is read, written
//! or synced.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use hearth_save::{Contents, Digest};
use serde::Serialize;
use serde_json::{Map, Value};
use tracing::{error, info, warn};

use crate::disk;

mod names;
mod read;
mod record;
#[cfg(test)]
mod tests;
mod transfer;
mod tree;

pub use read::GameFile;
pub use record::{Description, GameKey, Offer, Refusal, is_picture};
pub use transfer::{Commit, Missing, Transfer};

use record::{Cover, GameRecord, RECORD};
use transfer::Owed;

/// Ends the name of a game being deleted.
const REMOVED: &str = ".removed";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("files of the games: {0}")]
    Io(#[from] io::Error),
    #[error("the game is not in the store")]
    NotHere,
    #[error("the game has no such file")]
    NoSuchFile,
    #[error("the file goes on from {0}")]
    Offset(u64),
    #[error("the file does not have the digest announced")]
    WrongDigest,
    #[error("the picture is too large, or neither a PNG nor a JPEG one")]
    Cover,
    #[error("the game is being changed already")]
    Busy,
    #[error("the transfer has ended")]
    Ended,
    #[error("the file changed on the disk")]
    Changed,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What a game is sent for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Purpose {
    /// A player sends it, to stay.
    Kept,
    /// Another console asked for it: it leaves once it is delivered.
    Passing,
}

#[derive(Debug)]
pub enum Answer {
    /// This version is in the store. One that was passing through stays, if a player now
    /// sends it.
    AlreadyHere,
    /// Another console is sending it.
    UnderWay,
    /// To be received, but for what is there already.
    Accepted(Box<Transfer>),
    /// It takes `needed` bytes of the disk, which has `room` for it.
    NoRoom {
        needed: u64,
        room: u64,
    },
    Refused(Refusal),
}

/// A game in the store, as the consoles are told of it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Game {
    pub version: Digest,
    pub description: Description,
    /// Size of its files, in bytes.
    pub size: u64,
    /// When it came, in seconds since 1970.
    pub added: u64,
    /// The digest of its cover.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<Digest>,
    /// Whether it leaves once it is delivered.
    pub is_passing: bool,
}

impl Game {
    pub fn key(&self) -> GameKey {
        GameKey {
            id: self.description.id,
            version: self.version,
        }
    }
}

/// The games of the store at one time.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct List {
    /// The digest of the list: another one says that the list changed, also after a restart.
    pub revision: Digest,
    pub games: Vec<Game>,
}

/// The store of games. Its clones are one store, whose methods block and may be called from
/// several threads. Only one can be open on a directory of data.
#[derive(Clone, Debug)]
pub struct Games(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    games: PathBuf,
    incoming: PathBuf,
    /// The unit in which the disk gives its room.
    block: u64,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    stored: BTreeMap<GameKey, Stored>,
    /// Games whose files are not as recorded: not offered, and left on the disk.
    doubtful: Vec<Stored>,
    /// The versions being changed, with what the transfer of each still needs of the disk.
    claims: HashMap<GameKey, Arc<Owed>>,
}

/// A game in its directory.
#[derive(Clone, Debug)]
struct Stored {
    root: PathBuf,
    record: Arc<GameRecord>,
}

/// The right to change a version of a game, held by one thread or transfer at a time.
#[derive(Debug)]
struct Claim {
    games: Games,
    key: GameKey,
    owed: Arc<Owed>,
}

impl Claim {
    /// Puts a new record in the place of that of the game at `root`; false when the game is
    /// no longer offered.
    fn update(&self, root: &Path, record: GameRecord) -> bool {
        let mut state = self.games.state();
        let stored = state.stored.get_mut(&self.key);
        let Some(stored) = stored.filter(|stored| stored.root == root) else {
            return false;
        };
        stored.record = Arc::new(record);
        true
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.games.state().claims.remove(&self.key);
    }
}

/// What an earlier transfer left.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Leftover {
    /// When it was last offered.
    since: SystemTime,
    key: GameKey,
    path: PathBuf,
    taken: u64,
}

impl Games {
    /// Opens the store in the directory `data`. Deletes what a stop left of a transfer that
    /// cannot go on, or of a removal.
    pub fn open(data: &Path) -> Result<Self> {
        let games = data.join("games");
        let incoming = data.join("incoming").join("games");
        fs::create_dir_all(&games)?;
        fs::create_dir_all(&incoming)?;
        disk::sync_dir(&data.join("incoming"))?;
        disk::sync_dir(data)?;
        clear(&incoming)?;
        let state = find(&games)?;
        info!(
            games = state.stored.len(),
            doubtful = state.doubtful.len(),
            "opened the store of games"
        );
        Ok(Self(Arc::new(Inner {
            block: rustix::fs::statvfs(&incoming)
                .map_err(io::Error::from)?
                .f_frsize
                .max(1),
            games,
            incoming,
            state: Mutex::new(state),
        })))
    }

    pub fn list(&self) -> Result<List> {
        let games: Vec<Game> = self
            .state()
            .stored
            .values()
            .map(|stored| {
                let record = &stored.record;
                Game {
                    version: record.version,
                    description: record.game.clone(),
                    size: record.contents.size(),
                    added: record.added,
                    cover: record.cover.as_ref().map(|cover| cover.digest),
                    is_passing: record.is_passing,
                }
            })
            .collect();
        let revision = Digest::of(&serde_json::to_vec(&games).map_err(io::Error::from)?);
        Ok(List { revision, games })
    }

    /// Whether a version is here to stay.
    pub fn keeps(&self, key: &GameKey) -> bool {
        let state = self.state();
        let stored = state.stored.get(key);
        stored.is_some_and(|stored| !stored.record.is_passing)
    }

    /// Makes a game stay that only passed through. False when it is not here.
    pub fn keep(&self, key: &GameKey) -> Result<bool> {
        let claim = self.claim(&mut self.state(), key).ok_or(Error::Busy)?;
        let Ok(stored) = self.stored(key) else {
            return Ok(false);
        };
        if !stored.record.is_passing {
            return Ok(true);
        }
        let mut record = GameRecord::clone(&stored.record);
        record.is_passing = false;
        record.write(&stored.root)?;
        Ok(claim.update(&stored.root, record))
    }

    /// The games that only pass through, and what earlier transfers left of such ones.
    pub fn passing(&self) -> Result<Vec<GameKey>> {
        let mut passing: Vec<GameKey> = {
            let state = self.state();
            let stored = state.stored.iter();
            let passing = stored.filter(|(_, stored)| stored.record.is_passing);
            passing.map(|(key, _)| *key).collect()
        };
        for leftover in self.leftovers()? {
            if GameRecord::read(&leftover.path).is_ok_and(|record| record.is_passing) {
                passing.push(leftover.key);
            }
        }
        Ok(passing)
    }

    /// Bytes that a game to come may take: those that the disk has left and that no transfer
    /// needs, with what a transfer cut short would give up.
    pub fn room(&self) -> Result<u64> {
        let claims = self.state().claims.clone();
        let owed = claims.values().map(|owed| owed.bytes(self.0.block));
        let owed = owed.fold(0, u64::saturating_add);
        let leftovers = self.leftovers()?;
        let given_up = leftovers.iter().map(|leftover| leftover.taken).sum();
        let there = disk::room(&self.0.incoming)?.saturating_add(given_up);
        Ok(there.saturating_sub(owed))
    }

    /// What a game holds, with the console's record of what was added to it.
    pub fn contents(&self, key: &GameKey) -> Result<(Contents, Map<String, Value>)> {
        let record = self.stored(key)?.record;
        Ok((record.contents.clone(), record.additions.clone()))
    }

    /// The cover of a game, if it has one that is not damaged.
    pub fn cover(&self, key: &GameKey) -> Result<Option<Vec<u8>>> {
        let stored = self.stored(key)?;
        let Some(cover) = &stored.record.cover else {
            return Ok(None);
        };
        let bytes = cover.read(&stored.root)?;
        if bytes.is_none() {
            warn!(root = %stored.root.display(), "the cover does not have its digest");
        }
        Ok(bytes)
    }

    /// Gives a game its cover, unless it has one that is not damaged.
    pub fn set_cover(&self, key: &GameKey, bytes: &[u8]) -> Result<()> {
        let claim = self.claim(&mut self.state(), key).ok_or(Error::Busy)?;
        if self.cover(key).is_ok_and(|cover| cover.is_some()) {
            return Ok(());
        }
        let stored = self.stored(key)?;
        let mut record = GameRecord::clone(&stored.record);
        record.cover = Some(Cover::write(&stored.root, bytes)?.ok_or(Error::Cover)?);
        record.write(&stored.root)?;
        claim.update(&stored.root, record);
        Ok(())
    }

    /// Answers a console that wants to send a game. A game that is here takes its new title
    /// and record. "Already here" says that its files have their sizes and
    /// dates; before the only other copy is deleted, [`Games::verify`] reads them.
    pub fn offer(&self, offer: &Offer, purpose: Purpose) -> Result<Answer> {
        if let Err(refusal) = offer.check() {
            return Ok(Answer::Refused(refusal));
        }
        let key = offer.key();
        let (claim, stored, versions) = {
            let mut state = self.state();
            let Some(claim) = self.claim(&mut state, &key) else {
                return Ok(Answer::UnderWay);
            };
            let versions: Vec<Stored> = state
                .stored
                .iter()
                .filter(|(other, _)| other.id == key.id && **other != key)
                .map(|(_, stored)| stored.clone())
                .collect();
            (claim, state.stored.get(&key).cloned(), versions)
        };
        if let Some(stored) = stored {
            if stored.record.is_unchanged(&stored.root) {
                let record = welcome(&stored, offer, purpose)?;
                if claim.update(&stored.root, record) {
                    return Ok(Answer::AlreadyHere);
                }
            }
            self.state().set_aside(&key);
        }
        let root = self.0.incoming.join(incoming_name(&key));
        let was_there = root.join(RECORD).try_exists()?;
        let transfer = match Transfer::prepare(claim, root, offer, purpose, &versions) {
            Err(error) if error.kind() == io::ErrorKind::StorageFull => {
                return Ok(Answer::NoRoom {
                    needed: offer.contents.size(),
                    room: 0,
                });
            }
            prepared => prepared?,
        };
        if let Some((needed, room)) = self.lacks_room(&key)? {
            if !was_there {
                transfer.forget()?;
            }
            return Ok(Answer::NoRoom { needed, room });
        }
        Ok(Answer::Accepted(Box::new(transfer)))
    }

    /// Reads every file of a game from the disk, and says whether each has its digest. If not, the game is
    /// no longer offered.
    pub fn verify(&self, key: &GameKey) -> Result<bool> {
        let stored = self.stored(key)?;
        let is_intact = tree::is_intact(&stored.root, &stored.record.contents);
        if !is_intact {
            self.withdraw(&stored, true);
        }
        Ok(is_intact)
    }

    /// Reads the games that are not offered because the dates of their files changed, as in a
    /// copy of the directory, and offers those whose files all have their digests. Takes
    /// minutes for large ones: it is for a thread of its own, once the store is open.
    pub fn check_doubtful(&self) -> Result<()> {
        let doubtful = std::mem::take(&mut self.state().doubtful);
        for mut stored in doubtful {
            let root = &stored.root;
            let checked = if stored.record.has_sizes(root)
                && tree::is_intact(root, &stored.record.contents)
            {
                trust(root, &stored.record).map(Some)
            } else {
                Ok(None)
            };
            let mut state = self.state();
            match checked {
                // A transfer of the same game may be about to end.
                Ok(Some(_)) if state.claims.contains_key(&stored.record.key()) => {
                    state.doubtful.push(stored);
                }
                Ok(Some(record)) => {
                    info!(root = %root.display(), "the files of a game have their digests");
                    stored.record = Arc::new(record);
                    state.add(stored);
                }
                Ok(None) => state.doubtful.push(stored),
                Err(error) => {
                    error!(root = %root.display(), %error, "cannot record that a game is whole");
                    state.doubtful.push(stored);
                }
            }
        }
        Ok(())
    }

    /// Deletes a version of a game.
    pub fn remove(&self, key: &GameKey) -> Result<()> {
        let (claim, stored) = {
            let mut state = self.state();
            if !state.stored.contains_key(key) {
                return Err(Error::NotHere);
            }
            let claim = self.claim(&mut state, key).ok_or(Error::Busy)?;
            (claim, state.stored.remove(key))
        };
        self.delete_stored(&claim, stored.ok_or(Error::NotHere)?)
    }

    /// Forgets a game that only passes through, once it is delivered or no longer asked for,
    /// and what an earlier transfer left of it. False when there is none, when it is being
    /// received, or when a player sent it meanwhile, which makes it stay.
    pub fn forget_passing(&self, key: &GameKey) -> Result<bool> {
        let (claim, stored) = {
            let mut state = self.state();
            let is_kept = |stored: &Stored| !stored.record.is_passing;
            if state.stored.get(key).is_some_and(is_kept) {
                return Ok(false);
            }
            let Some(claim) = self.claim(&mut state, key) else {
                return Ok(false);
            };
            (claim, state.stored.remove(key))
        };
        if let Some(stored) = stored {
            self.delete_stored(&claim, stored)?;
            return Ok(true);
        }
        let root = self.0.incoming.join(incoming_name(key));
        let is_passing = GameRecord::read(&root).is_ok_and(|record| record.is_passing);
        if is_passing {
            tree::remove(&self.move_away(&claim, &root)?)?;
        }
        Ok(is_passing)
    }

    /// Deletes what a transfer left of a game, when nobody goes on with it.
    pub fn discard(&self, key: &GameKey) -> Result<()> {
        let claim = self.claim(&mut self.state(), key).ok_or(Error::Busy)?;
        let root = self.0.incoming.join(incoming_name(key));
        if root.try_exists()? {
            tree::remove(&self.move_away(&claim, &root)?)?;
        }
        Ok(())
    }

    /// Deletes a game that was just taken out of the list.
    fn delete_stored(&self, claim: &Claim, stored: Stored) -> Result<()> {
        let removed = match self.move_away(claim, &stored.root) {
            Ok(removed) => removed,
            Err(error) => {
                if stored.root.exists() {
                    self.state().add(stored);
                }
                return Err(error.into());
            }
        };
        if let Err(error) = tree::remove(&removed) {
            error!(path = %removed.display(), %error, "cannot delete the files of a removed game");
        }
        Ok(())
    }

    /// Moves the directory of a game out of the way, durably, to be deleted where the next
    /// start does it too.
    fn move_away(&self, claim: &Claim, root: &Path) -> io::Result<PathBuf> {
        let mut name = incoming_name(&claim.key);
        name.push_str(REMOVED);
        let removed = self.0.incoming.join(name);
        tree::remove(&removed)?;
        fs::rename(root, &removed)?;
        if let Some(parent) = root.parent() {
            disk::sync_dir(parent)?;
        }
        disk::sync_dir(&self.0.incoming)?;
        Ok(removed)
    }

    /// Gives the whole and synced game at `from` its place among the others.
    fn put_in_place(&self, from: &Path, record: GameRecord) -> Result<()> {
        let system = self.0.games.join(&record.game.system);
        match fs::create_dir(&system) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error.into()),
            _ => {}
        }
        if !fs::symlink_metadata(&system)?.is_dir() {
            return Err(io::Error::from(io::ErrorKind::NotADirectory).into());
        }
        disk::sync_dir(&self.0.games)?;
        let root = loop {
            let there = fs::read_dir(&system)?
                .map(|entry| Ok(entry?.file_name().to_string_lossy().to_lowercase()))
                .collect::<io::Result<HashSet<_>>>()?;
            // The disk is asked too: it may hold for one two names that differ otherwise.
            let name = names::for_title(&record.game.title, |name| {
                there.contains(&name.to_lowercase())
                    || fs::symlink_metadata(system.join(name)).is_ok()
            });
            let root = system.join(name);
            match fs::rename(from, &root) {
                Ok(()) => break root,
                // Another game took the name meanwhile. Its directory holds its record, and
                // one that is not empty is never replaced.
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::AlreadyExists
                    ) => {}
                Err(error) => return Err(error.into()),
            }
        };
        info!(root = %root.display(), "a game came");
        // It is there even if the sync fails: the next offer finds it, and syncs again.
        let stored = Stored {
            root,
            record: Arc::new(record),
        };
        self.state().stored.insert(stored.record.key(), stored);
        disk::sync_dir(&system)?;
        Ok(())
    }

    /// What the transfer of `key` needs and the room there is for it, when that is less even
    /// without what earlier transfers left. Deletes of these as many as it takes, the oldest
    /// first.
    fn lacks_room(&self, key: &GameKey) -> Result<Option<(u64, u64)>> {
        loop {
            let claims = self.state().claims.clone();
            let owed = |is_own: bool| {
                claims
                    .iter()
                    .filter(|(claim, _)| (*claim == key) == is_own)
                    .map(|(_, owed)| owed.bytes(self.0.block))
                    .fold(0, u64::saturating_add)
            };
            let (needed, reserved) = (owed(true), owed(false));
            let there = disk::room(&self.0.incoming)?.saturating_sub(reserved);
            if needed <= there {
                return Ok(None);
            }
            let Some(given_up) = give_up(self.leftovers()?, needed - there) else {
                return Ok(Some((needed, there)));
            };
            for leftover in given_up {
                // Unless somebody goes on with it by now.
                let claim = self.claim(&mut self.state(), &leftover.key);
                if claim.is_some() {
                    info!(path = %leftover.path.display(), "deleting a transfer cut short, for its room");
                    tree::remove(&leftover.path)?;
                }
            }
        }
    }

    /// What earlier transfers left and no transfer goes on with.
    fn leftovers(&self) -> io::Result<Vec<Leftover>> {
        let mut leftovers = Vec::new();
        for entry in fs::read_dir(&self.0.incoming)? {
            let entry = entry?;
            let Some(key) = entry.file_name().to_str().and_then(incoming_key) else {
                continue;
            };
            if self.state().claims.contains_key(&key) {
                continue;
            }
            let path = entry.path();
            // It may have become a game, or be deleted, since the directory was read.
            let Ok(taken) = tree::taken(&path) else {
                continue;
            };
            leftovers.push(Leftover {
                since: fs::symlink_metadata(path.join(RECORD))
                    .and_then(|record| record.modified())
                    .unwrap_or(UNIX_EPOCH),
                key,
                taken,
                path,
            });
        }
        Ok(leftovers)
    }

    /// The right to change the game of `key`; `None` when another has it. It locks the state
    /// once dropped, so it is not to be dropped under that lock.
    fn claim(&self, state: &mut State, key: &GameKey) -> Option<Claim> {
        if state.claims.contains_key(key) {
            return None;
        }
        let owed = Arc::<Owed>::default();
        state.claims.insert(*key, owed.clone());
        Some(Claim {
            games: self.clone(),
            key: *key,
            owed,
        })
    }

    /// No longer offers a game whose files are not as recorded. It stays on the disk, where
    /// `is_damaged` is recorded for a change that neither a size nor a date shows.
    fn withdraw(&self, found: &Stored, is_damaged: bool) {
        let key = found.record.key();
        let stored = {
            let mut state = self.state();
            // Another copy may have come since.
            let Some(stored) = state.stored.get_mut(&key) else {
                return;
            };
            if stored.root != found.root {
                return;
            }
            if is_damaged {
                Arc::make_mut(&mut stored.record).is_damaged = true;
            }
            let stored = stored.clone();
            state.set_aside(&key);
            stored
        };
        if is_damaged && let Err(error) = stored.record.write(&stored.root) {
            error!(root = %stored.root.display(), %error, "cannot record that a game is damaged");
        }
    }

    fn stored(&self, key: &GameKey) -> Result<Stored> {
        let state = self.state();
        state.stored.get(key).cloned().ok_or(Error::NotHere)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.0.state)
    }
}

impl State {
    /// Offers a game, unless the same one is at another place already.
    fn add(&mut self, stored: Stored) {
        let key = stored.record.key();
        if let Some(there) = self.stored.get(&key) {
            warn!(
                root = %stored.root.display(),
                there = %there.root.display(),
                "a game is there twice: this one is left alone"
            );
        } else {
            self.stored.insert(key, stored);
        }
    }

    fn set_aside(&mut self, key: &GameKey) {
        if let Some(stored) = self.stored.remove(key) {
            warn!(root = %stored.root.display(), "a game changed on the disk: it is not offered");
            self.doubtful.push(stored);
        }
    }
}

/// Reads the record of every game below `games`.
fn find(games: &Path) -> io::Result<State> {
    let mut state = State::default();
    for system in directories(games)? {
        let roots = match directories(&system) {
            Ok(roots) => roots,
            Err(error) => {
                error!(path = %system.display(), %error, "cannot read a directory of games");
                continue;
            }
        };
        for root in roots {
            match GameRecord::read(&root) {
                Ok(record) => {
                    let is_unchanged = record.is_unchanged(&root);
                    let record = Arc::new(record);
                    let stored = Stored { root, record };
                    if is_unchanged {
                        state.add(stored);
                    } else {
                        warn!(
                            root = %stored.root.display(),
                            "files of a game are missing or changed: it is not offered"
                        );
                        state.doubtful.push(stored);
                    }
                }
                Err(error) => {
                    warn!(root = %root.display(), %error, "a directory without a record of its game");
                }
            }
        }
    }
    Ok(state)
}

/// The directories in `path`, in the order of their names. A link is none.
fn directories(path: &Path) -> io::Result<Vec<PathBuf>> {
    let mut directories = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            directories.push(entry.path());
        }
    }
    directories.sort();
    Ok(directories)
}

/// Deletes, of what a stop left in `incoming`, all but the transfers that can go on.
fn clear(incoming: &Path) -> io::Result<()> {
    for entry in fs::read_dir(incoming)? {
        let entry = entry?;
        let path = entry.path();
        let goes_on = GameRecord::read(&path)
            .is_ok_and(|record| entry.file_name() == incoming_name(&record.key()).as_str());
        if goes_on {
            continue;
        }
        info!(path = %path.display(), "deleting what a stop left");
        let deleted = if entry.file_type()?.is_dir() {
            tree::remove(&path)
        } else {
            tree::remove_file(&path)
        };
        if let Err(error) = deleted {
            error!(path = %path.display(), %error, "cannot delete what a stop left");
        }
    }
    Ok(())
}

/// Takes from an offer what is new of a game that is here, and syncs its place. Gives the
/// record that it has then.
fn welcome(stored: &Stored, offer: &Offer, purpose: Purpose) -> io::Result<GameRecord> {
    let mut record = GameRecord::clone(&stored.record);
    record.game = offer.game.clone();
    record.is_passing &= purpose == Purpose::Passing;
    if !offer.additions.is_empty() {
        record.additions = offer.additions.clone();
    }
    if record != *stored.record {
        record.write(&stored.root)?;
    }
    if let Some(system) = stored.root.parent() {
        disk::sync_dir(system)?;
    }
    Ok(record)
}

/// Records the dates of files whose digests were found right.
fn trust(root: &Path, record: &GameRecord) -> io::Result<GameRecord> {
    rustix::fs::syncfs(fs::File::open(root)?)?;
    let record = GameRecord {
        dates: tree::dates(root, &record.contents)?,
        is_damaged: false,
        ..record.clone()
    };
    record.write(root)?;
    Ok(record)
}

/// The leftovers to delete for `lacking` bytes, the oldest first. None when all of them
/// would not do.
fn give_up(mut leftovers: Vec<Leftover>, lacking: u64) -> Option<Vec<Leftover>> {
    leftovers.sort();
    let mut given = 0_u64;
    let enough = leftovers.iter().position(|leftover| {
        given = given.saturating_add(leftover.taken);
        given >= lacking
    })?;
    leftovers.truncate(enough + 1);
    Some(leftovers)
}

/// The directory of a game on its way.
fn incoming_name(key: &GameKey) -> String {
    format!("{}-{}", key.id, key.version)
}

/// The game whose [`incoming_name`] is `name`.
fn incoming_key(name: &str) -> Option<GameKey> {
    let (id, version) = name.split_once('-')?;
    Some(GameKey {
        id: id.parse().ok()?,
        version: version.parse().ok()?,
    })
}

/// Seconds since 1970.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Locks a mutex whose holders leave whole data at every step, even one that panicked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
