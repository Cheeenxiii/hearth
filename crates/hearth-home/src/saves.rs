//! The saves of every player, the current ones and the earlier ones.
//!
//! ```text
//! <data>/home.db                     the saves, their records, and which files each one names
//! <data>/files/<ab>/<sha256>         the files, each once
//! <data>/incoming/saves/<sha256>     a file being received, from its first byte on
//! ```
//!
//! A console [offers](Saves::offer) a save, sends the files that are missing, each to the end
//! of its [sink](Arrival::sink), and [commits](Arrival::commit). What a power cut leaves after each step:
//!
//! 1. **The bytes of a file are added in `incoming/`.** No save names it: the next offer goes
//!    on from the bytes there.
//! 2. **The whole file is [read for its digest](Arrival::received), then synced.** The same.
//! 3. **All the files of the save are moved to `files/`, then the directories synced.** The
//!    database knows nothing of them yet, so the next start deletes them, and they are sent
//!    again.
//! 4. **One transaction** adds the save and the rows of its files, makes earlier saves of
//!    those it takes the place of, and drops the saves and the files that nothing keeps any
//!    more. SQLite syncs it: a cut leaves all of it or nothing. Either way each file named
//!    is in its place, since steps 2 and 3 are over and step 5 has not begun.
//! 5. **The files dropped are deleted.** Those that a cut leaves have no row, and the next
//!    start deletes them.
//!
//! The console is answered after step 4. If the answer is lost, it offers the save again and
//! hears that it is here.
//!
//! An offer *claims* every file of its save, those here and those missing, until its
//! [`Arrival`] is dropped. A file claimed keeps its row and is not deleted. Claims, rows and
//! deletions change under one lock, and a file is deleted only if it then has neither a
//! claim nor a row. That lock is never held while a file is read, written or synced.

mod database;
mod history;
mod incoming;

pub(crate) use database::unite;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{self, Seek as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use hearth_id::{GameId, ProfileId, TITLE_LIMIT, is_bidi_format};
use hearth_save::{Contents, Digest, ReadError, Record};
use rusqlite::Connection;
use tracing::{error, info, warn};

use self::history::Verdict;
use self::incoming::Incoming;
use crate::database::{self as home, Database};
use crate::disk;

/// The bytes that earlier saves may take, unless the owner of the machine says otherwise.
pub const EARLIER_LIMIT: u64 = 20_000_000_000;

/// How long a partial file is kept that no console goes on sending.
const ABANDONED: Duration = Duration::from_secs(7 * 86_400);

/// The store of saves. Clones share it, and every call blocks.
#[derive(Clone)]
pub struct Saves(Arc<Store>);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Shared(#[from] home::Error),
    #[error("a record in home.db: {0}")]
    Record(#[from] ReadError),
    #[error("the file {0} is not awaited")]
    NotAwaited(Digest),
    #[error("the file {digest} goes on from byte {received}")]
    Gap { digest: Digest, received: u64 },
    #[error("the file {0} is not whole")]
    NotWhole(Digest),
    #[error("the file {0} is longer than was said")]
    TooLong(Digest),
    /// Nothing of it was kept: it starts again.
    #[error("what was received for the file {0} has another digest")]
    NotItsDigest(Digest),
    #[error("no save has the file {0}")]
    NotKept(Digest),
    #[error("the file {0} is damaged")]
    DamagedFile(Digest),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why a save is never taken.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum Refusal {
    #[error("it is of no player")]
    NoPlayer,
    #[error("its record cannot be read: {0}")]
    Record(String),
    #[error("its record is among its own ancestors")]
    OwnAncestor,
    #[error("its record describes another content")]
    OtherContents,
    #[error("the file {0} has two sizes")]
    TwoSizes(Digest),
    #[error("its revision is that of a save with another content")]
    ReusedRevision,
}

/// What becomes of a save offered.
pub enum Answer {
    /// The records are joined: there is nothing to send.
    AlreadyHere,
    /// A save here comes from it: there is nothing to send.
    Older,
    /// It is kept once its missing files are sent and it is committed.
    Wanted(Box<Arrival>),
    /// The disk has no room for it.
    NoRoom,
    Refused(Refusal),
}

/// What became of a save committed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// It is on the disk, with its files.
    Kept,
    /// As in [`Answer`], when another console was faster.
    AlreadyHere,
    Older,
    /// A file is missing, or was found damaged since: a new offer says which.
    Incomplete,
    Refused(Refusal),
}

/// A file that the console has to send.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Missing {
    pub digest: Digest,
    pub size: u64,
    /// The bytes here already, from the first one on.
    pub received: u64,
}

/// Which save this is, as long as it is kept.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct SaveId(i64);

/// A save that is kept.
#[derive(Clone, Debug)]
pub struct Kept {
    pub id: SaveId,
    pub record: Record,
    /// The record as it goes to other devices, with all that this version does not know.
    pub bytes: Vec<u8>,
    /// The size of what it holds, in bytes.
    pub size: u64,
    /// Whether one of its files was found damaged. A console that offers the save again
    /// repairs it.
    pub is_damaged: bool,
}

/// The current saves of a player's game: one, or several that wait for a choice.
#[derive(Clone, Debug)]
pub struct KeptGame {
    pub profiles: BTreeSet<ProfileId>,
    pub game: GameId,
    pub saves: Vec<Kept>,
}

/// A save on its way from a console. Dropped before it is committed, it leaves what was
/// received of its files for the next offer.
pub struct Arrival {
    store: Arc<Store>,
    profiles: BTreeSet<ProfileId>,
    game: GameId,
    title: String,
    record: Record,
    bytes: Vec<u8>,
    contents: Option<Contents>,
    files: BTreeMap<Digest, u64>,
    /// Those of `files` that were not here.
    awaited: BTreeMap<Digest, Arc<Incoming>>,
}

struct Store {
    files: PathBuf,
    incoming: PathBuf,
    earlier_limit: u64,
    claims: Mutex<Claims>,
    database: Database,
}

type Claims = HashMap<Digest, Claim>;

/// The lock on claims and rows together.
struct State<'a> {
    db: MutexGuard<'a, Connection>,
    claims: MutexGuard<'a, Claims>,
}

/// The arrivals that count on a file.
#[derive(Default)]
struct Claim {
    count: usize,
    /// Where it is received; `None` if it was here.
    incoming: Option<Arc<Incoming>>,
}

impl Saves {
    /// Opens the store in the directory `data`, creating it if needed, and deletes what a
    /// cut left. The files that only earlier saves name take at most `earlier_limit` bytes.
    ///
    /// `database` is the one in `data`, opened first: it puts aside the files that a lost one
    /// named.
    pub fn open(data: &Path, database: Database, earlier_limit: u64) -> Result<Self> {
        let files = data.join("files");
        let incoming = data.join("incoming/saves");
        fs::create_dir_all(&incoming)?;
        for first in 0..=u8::MAX {
            fs::create_dir_all(files.join(format!("{first:02x}")))?;
        }
        let above = data.canonicalize()?;
        let above = above.parent().unwrap_or(&above);
        for directory in [&files, &data.join("incoming"), data, above] {
            disk::sync_dir(directory)?;
        }
        let store = Store {
            files,
            incoming,
            earlier_limit,
            claims: Mutex::default(),
            database,
        };
        store.clean()?;
        Ok(Self(Arc::new(store)))
    }

    /// Makes one player of those that `profiles` are known as. Their current saves of a game
    /// are settled as if one had been offered after the other.
    pub fn join(&self, profiles: &BTreeSet<ProfileId>) -> Result<()> {
        if profiles.is_empty() {
            return Ok(());
        }
        self.change(|db| database::unite(db, profiles))?;
        Ok(())
    }

    /// Makes `change` in one transaction, which may leave saves without a place and files
    /// without a save.
    pub(crate) fn change<T>(&self, change: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let (changed, dropped) = {
            let mut state = self.0.lock();
            let State { db, claims } = &mut state;
            let transaction = db.transaction()?;
            let changed = change(&transaction)?;
            let dropped = self.0.tidy(&transaction, claims)?;
            transaction.commit()?;
            (changed, dropped)
        };
        self.0.delete(&dropped);
        Ok(changed)
    }

    /// Asks whether a save of the player who answers to `profiles` is wanted. `record` is
    /// the record as the console sent it, and `contents` is `None` for a deletion. `title` is
    /// that of the game.
    pub fn offer(
        &self,
        profiles: &BTreeSet<ProfileId>,
        game: GameId,
        title: &str,
        record: &[u8],
        contents: Option<Contents>,
    ) -> Result<Answer> {
        let (parsed, files) = match checked(profiles, record, contents.as_ref()) {
            Ok(checked) => checked,
            Err(refusal) => return Ok(refused(&game, refusal)),
        };
        let title = plain(title);
        let offered = Offered {
            profiles,
            game: &game,
            title: &title,
            record: &parsed,
            bytes: record,
        };
        let (judged, dropped) = self.0.judge(&offered)?;
        self.0.delete(&dropped);
        if let Some(answer) = judged {
            return Ok(match answer {
                Outcome::Refused(refusal) => refused(&game, refusal),
                Outcome::Older => Answer::Older,
                _ => Answer::AlreadyHere,
            });
        }
        let awaited = match self.0.claim(&files)? {
            Ok(awaited) => awaited,
            Err(refusal) => return Ok(refused(&game, refusal)),
        };
        let arrival = Arrival {
            store: self.0.clone(),
            profiles: profiles.clone(),
            game,
            title,
            record: parsed,
            bytes: record.to_vec(),
            contents,
            files,
            awaited,
        };
        if self.0.has_room_for(&arrival)? {
            Ok(Answer::Wanted(Box::new(arrival)))
        } else {
            warn!(%game, "no room for a save");
            Ok(Answer::NoRoom)
        }
    }

    /// The saves of a player's game that none is newer than: several when the player has not
    /// chosen yet. One without a content says that the player deleted the save.
    pub fn current(&self, profile: &ProfileId, game: &GameId) -> Result<Vec<Kept>> {
        self.0.saves(profile, game, true)
    }

    /// The saves that others took the place of, in the order in which they came.
    pub fn earlier(&self, profile: &ProfileId, game: &GameId) -> Result<Vec<Kept>> {
        self.0.saves(profile, game, false)
    }

    /// The current saves of every player and game.
    pub fn all_current(&self) -> Result<Vec<KeptGame>> {
        database::all_current(&self.0.database.lock())
    }

    /// The title that the last save taken gave to a player's game.
    pub fn title(&self, profile: &ProfileId, game: &GameId) -> Result<Option<String>> {
        database::title(&self.0.database.lock(), profile, game)
    }

    /// What a save holds; `None` once it is no longer kept.
    pub fn contents(&self, save: SaveId) -> Result<Option<Contents>> {
        database::contents(&self.0.database.lock(), save)
    }

    /// Opens a file of a save, after reading all of it for its digest. It can be read to its
    /// end even if no save has it any more. A damaged one is logged, and awaited in the next
    /// offer of a save that has it.
    pub fn open_file(&self, digest: &Digest) -> Result<File> {
        if database::file(&self.0.database.lock(), digest)?.is_none() {
            return Err(Error::NotKept(*digest));
        }
        let fault = match File::open(self.0.path(digest)) {
            Ok(mut file) => match Digest::of_reader(&file) {
                Ok((found, _)) if found == *digest => {
                    file.rewind()?;
                    return Ok(file);
                }
                Ok(_) => "it has another digest".to_owned(),
                Err(error) => error.to_string(),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => "it is gone".to_owned(),
            Err(error) => return Err(error.into()),
        };
        if !database::set_damaged(&self.0.database.lock(), digest)? {
            return Err(Error::NotKept(*digest));
        }
        error!(%digest, fault, "damaged file of a save");
        Err(Error::DamagedFile(*digest))
    }
}

impl Arrival {
    /// The files still to send, or to go on sending.
    pub fn missing(&self) -> Vec<Missing> {
        self.awaited
            .iter()
            .map(|(digest, incoming)| Missing {
                digest: *digest,
                size: incoming.size,
                received: incoming.received(),
            })
            .filter(|missing| missing.received < missing.size)
            .collect()
    }

    /// A missing file, to write its bytes from `offset` on, no further than those received.
    /// Its size is not enforced here: one that is too long does not pass
    /// [`Arrival::received`].
    pub fn sink(&self, digest: &Digest, offset: u64) -> Result<File> {
        self.incoming(digest)?.sink(offset)
    }

    /// Reads a file that came whole, and syncs it. One with other bytes than announced is
    /// deleted: it is missing again.
    pub fn received(&self, digest: &Digest) -> Result<()> {
        if self.incoming(digest)?.finish()? {
            Ok(())
        } else {
            Err(Error::NotWhole(*digest))
        }
    }

    fn incoming(&self, digest: &Digest) -> Result<&Incoming> {
        let incoming = self.awaited.get(digest);
        Ok(incoming.ok_or(Error::NotAwaited(*digest))?)
    }

    /// When a missing file was last written; `None` when nothing came of them.
    pub fn written(&self) -> Option<SystemTime> {
        self.awaited
            .values()
            .filter_map(|file| file.written())
            .max()
    }

    /// Deletes what came of the files that no other arrival awaits.
    pub fn abandon(&self) -> Result<()> {
        let claims = lock(&self.store.claims);
        for (digest, incoming) in &self.awaited {
            if claims.get(digest).is_some_and(|claim| claim.count == 1) {
                incoming.abandon()?;
            }
        }
        Ok(())
    }

    /// Keeps the save, once all of its files are here. It is on the disk when this answers.
    pub fn commit(&self) -> Result<Outcome> {
        if !self.place()? {
            return Ok(Outcome::Incomplete);
        }
        let (outcome, dropped) = self.store.keep(self)?;
        self.store.delete(&dropped);
        if let Outcome::Refused(refusal) = &outcome {
            error!(game = %self.game, %refusal, "a save is refused");
        }
        Ok(outcome)
    }

    /// Gives the files received their names, durably; false if one is not whole.
    fn place(&self) -> Result<bool> {
        for incoming in self.awaited.values() {
            if !incoming.finish()? {
                return Ok(false);
            }
        }
        let mut directories = BTreeSet::new();
        for incoming in self.awaited.values() {
            incoming.place()?;
            directories.extend(incoming.to.parent());
        }
        for directory in directories {
            disk::sync_dir(directory)?;
        }
        Ok(true)
    }

    fn offered(&self) -> Offered<'_> {
        Offered {
            profiles: &self.profiles,
            game: &self.game,
            title: &self.title,
            record: &self.record,
            bytes: &self.bytes,
        }
    }
}

impl Drop for Arrival {
    fn drop(&mut self) {
        match self.store.release(&self.files) {
            Ok(mut unnamed) => {
                unnamed.extend(self.awaited.keys());
                self.store.delete(&unnamed);
            }
            Err(error) => error!(%error, "cannot forget the files that no save names"),
        }
    }
}

/// A save, but for what it holds.
struct Offered<'a> {
    profiles: &'a BTreeSet<ProfileId>,
    game: &'a GameId,
    title: &'a str,
    record: &'a Record,
    bytes: &'a [u8],
}

impl Store {
    fn lock(&self) -> State<'_> {
        let claims = lock(&self.claims);
        State {
            db: self.database.lock(),
            claims,
        }
    }

    fn path(&self, digest: &Digest) -> PathBuf {
        let name = digest.to_string();
        self.files.join(&name[..2]).join(name)
    }

    /// Compares a save with those here. `None` if its files are wanted; one whose content is
    /// here is joined. Gives the files to delete too.
    fn judge(&self, offered: &Offered<'_>) -> Result<(Option<Outcome>, Vec<Digest>)> {
        let mut state = self.lock();
        let State { db, claims } = &mut state;
        let transaction = db.transaction()?;
        let changes = transaction.total_changes();
        let player = database::unite(&transaction, offered.profiles)?;
        let mut history = database::history(&transaction, player, offered.game)?;
        let judged = match history.judge(offered.record) {
            Verdict::Reused => Some(Outcome::Refused(Refusal::ReusedRevision)),
            Verdict::Older => Some(Outcome::Older),
            Verdict::Same(index) if !history.saves[index].is_damaged => {
                history.join(index, offered.record, offered.bytes)?;
                database::write_history(&transaction, &history)?;
                database::set_title(&transaction, player, offered.game, offered.title)?;
                Some(Outcome::AlreadyHere)
            }
            Verdict::Same(_) | Verdict::New => None,
        };
        // Most offers change nothing, and this reads the rows of every file.
        let dropped = if transaction.total_changes() == changes {
            Vec::new()
        } else {
            self.tidy(&transaction, claims)?
        };
        transaction.commit()?;
        Ok((judged, dropped))
    }

    /// Claims `files` for an arrival, and gives those that are not here.
    fn claim(
        &self,
        files: &BTreeMap<Digest, u64>,
    ) -> Result<Result<BTreeMap<Digest, Arc<Incoming>>, Refusal>> {
        let mut state = self.lock();
        let State { db, claims } = &mut state;
        let mut awaited = BTreeMap::new();
        for (digest, size) in files {
            let row = database::file(db, digest)?;
            let known = claims.get(digest).and_then(|claim| claim.incoming.as_ref());
            let known_size = row
                .as_ref()
                .map(|row| row.size)
                .or(known.map(|incoming| incoming.size));
            if known_size.is_some_and(|known| known != *size) {
                return Ok(Err(Refusal::TwoSizes(*digest)));
            }
            if row.as_ref().is_some_and(|row| !row.is_damaged) {
                continue;
            }
            // One in its place that has a row was found damaged there since.
            let known = known.filter(|incoming| row.is_none() || !incoming.is_placed());
            let incoming = match known {
                Some(incoming) => incoming.clone(),
                None => Arc::new(Incoming::new(
                    *digest,
                    *size,
                    self.incoming.join(digest.to_string()),
                    self.path(digest),
                )),
            };
            awaited.insert(*digest, incoming);
        }
        for digest in files.keys() {
            let claim = claims.entry(*digest).or_default();
            claim.count += 1;
            if let Some(incoming) = awaited.get(digest) {
                claim.incoming = Some(incoming.clone());
            }
        }
        Ok(Ok(awaited))
    }

    /// Whether all that is still to come for every arrival fits on the disk, if need be
    /// without the partial files that nobody goes on sending.
    fn has_room_for(&self, arrival: &Arrival) -> Result<bool> {
        if arrival.awaited.values().all(|file| file.awaited() == 0) {
            return Ok(true);
        }
        let state = self.lock();
        let needed = state
            .claims
            .values()
            .filter_map(|claim| claim.incoming.as_ref())
            .map(|incoming| incoming.awaited())
            .fold(0, u64::saturating_add);
        if needed <= disk::room(&self.incoming)? {
            return Ok(true);
        }
        self.clear_abandoned(&state.claims, Duration::ZERO)?;
        Ok(needed <= disk::room(&self.incoming)?)
    }

    /// The transaction that keeps a save whose files are in their places. Gives the files to
    /// delete too.
    fn keep(&self, arrival: &Arrival) -> Result<(Outcome, Vec<Digest>)> {
        let offered = arrival.offered();
        let mut state = self.lock();
        let State { db, claims } = &mut state;
        let transaction = db.transaction()?;
        let player = database::unite(&transaction, offered.profiles)?;
        let mut history = database::history(&transaction, player, offered.game)?;
        let verdict = history.judge(offered.record);
        let outcome = match verdict {
            Verdict::Reused => Outcome::Refused(Refusal::ReusedRevision),
            Verdict::Older => Outcome::Older,
            Verdict::Same(index) if !history.saves[index].is_damaged => {
                history.join(index, offered.record, offered.bytes)?;
                Outcome::AlreadyHere
            }
            Verdict::Same(_) | Verdict::New => {
                for (digest, size) in &arrival.files {
                    if arrival.awaited.contains_key(digest) {
                        database::add_file(&transaction, digest, *size)?;
                    } else if database::file(&transaction, digest)?.is_none_or(|row| row.is_damaged)
                    {
                        return Ok((Outcome::Incomplete, Vec::new()));
                    }
                }
                let contents = arrival.contents.as_ref();
                if let Verdict::Same(index) = verdict {
                    database::set_contents(&transaction, history.saves[index].id, contents)?;
                    history.join(index, offered.record, offered.bytes)?;
                } else {
                    let (game, session) = (offered.game, &offered.record.made.session);
                    let is_new = database::add_session(&transaction, player, game, session)?;
                    database::add_save(&transaction, player, game, offered.bytes, contents)?;
                    history = database::history(&transaction, player, game)?;
                    history.add(offered.record, is_new)?;
                }
                Outcome::Kept
            }
        };
        database::write_history(&transaction, &history)?;
        if matches!(outcome, Outcome::Kept | Outcome::AlreadyHere) {
            database::set_title(&transaction, player, offered.game, offered.title)?;
        }
        let dropped = self.tidy(&transaction, claims)?;
        transaction.commit()?;
        if let Err(error) = self.clear_abandoned(claims, ABANDONED) {
            error!(%error, "cannot delete the files cut short");
        }
        Ok((outcome, dropped))
    }

    /// Gives up the claims of an arrival, and forgets the files that no save names.
    fn release(&self, files: &BTreeMap<Digest, u64>) -> Result<Vec<Digest>> {
        let mut state = self.lock();
        let State { db, claims } = &mut state;
        for digest in files.keys() {
            if let Some(claim) = claims.get_mut(digest) {
                claim.count -= 1;
                if claim.count == 0 {
                    claims.remove(digest);
                }
            }
        }
        let transaction = db.transaction()?;
        let forgotten = database::forget_unnamed(&transaction, |file| claims.contains_key(file))?;
        transaction.commit()?;
        Ok(forgotten)
    }

    /// Applies the limit of the earlier saves, and forgets the files that no save names any
    /// more, which are to be deleted once the transaction is over.
    fn tidy(&self, db: &Connection, claims: &Claims) -> Result<Vec<Digest>> {
        database::apply_limit(db, self.earlier_limit)?;
        database::forget_unnamed(db, |file| claims.contains_key(file))
    }

    /// Deletes those of `files` that have neither a row nor a claim by now. The next start
    /// deletes what cannot be deleted here.
    fn delete(&self, files: &[Digest]) {
        for digest in files {
            let state = self.lock();
            if state.claims.contains_key(digest) {
                continue;
            }
            let deleted = database::file(&state.db, digest).and_then(|row| match row {
                Some(_) => Ok(()),
                None => Ok(remove_if_exists(&self.path(digest))?),
            });
            if let Err(error) = deleted {
                error!(%digest, %error, "cannot delete a file that no save has");
            }
        }
    }

    fn saves(&self, profile: &ProfileId, game: &GameId, is_current: bool) -> Result<Vec<Kept>> {
        let db = self.database.lock();
        match database::player(&db, profile)? {
            Some(player) => database::saves(&db, player, game, is_current),
            None => Ok(Vec::new()),
        }
    }

    /// Deletes what no save names and what cannot go on, and notes which files are gone.
    fn clean(&self) -> Result<()> {
        let mut state = self.lock();
        let State { db, claims } = &mut state;
        let transaction = db.transaction()?;
        self.tidy(&transaction, claims)?;
        transaction.commit()?;
        let mut absent = database::all_files(db)?;
        for directory in fs::read_dir(&self.files)? {
            let directory = directory?;
            if !directory.file_type()?.is_dir() {
                continue;
            }
            for entry in fs::read_dir(directory.path())? {
                let path = entry?.path();
                let Some(digest) = digest_of(&path).filter(|digest| self.path(digest) == path)
                else {
                    continue;
                };
                if !absent.remove(&digest) {
                    info!(%digest, "deleting a file that no save has");
                    if let Err(error) = fs::remove_file(&path) {
                        error!(%digest, %error, "cannot delete a file that no save has");
                    }
                }
            }
        }
        for digest in absent {
            error!(%digest, "a file of a save is gone");
            database::set_damaged(db, &digest)?;
        }
        self.clear_abandoned(claims, ABANDONED)
    }

    /// Deletes the partial files that no arrival awaits and that nobody has written to for
    /// `age`, and what is not one.
    fn clear_abandoned(&self, claims: &Claims, age: Duration) -> Result<()> {
        for entry in fs::read_dir(&self.incoming)? {
            let entry = entry?;
            let path = entry.path();
            if let Some(digest) = digest_of(&path) {
                let is_awaited = claims
                    .get(&digest)
                    .is_some_and(|claim| claim.incoming.is_some());
                let written = match entry.metadata() {
                    Ok(metadata) => metadata.modified()?,
                    // An arrival has just put it in place.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error.into()),
                };
                // A date to come is of a clock set back since, and tells no age.
                let is_recent = written.elapsed().map_or(true, |elapsed| elapsed < age);
                if is_awaited || (is_recent && age > Duration::ZERO) {
                    continue;
                }
            }
            info!(path = %path.display(), "deleting a file cut short");
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(&path)?;
            } else {
                fs::remove_file(&path)?;
            }
        }
        Ok(())
    }
}

/// Reads the record of an offer, and gives the size of each file of the save.
fn checked(
    profiles: &BTreeSet<ProfileId>,
    record: &[u8],
    contents: Option<&Contents>,
) -> Result<(Record, BTreeMap<Digest, u64>), Refusal> {
    if profiles.is_empty() {
        return Err(Refusal::NoPlayer);
    }
    let record = Record::from_bytes(record).map_err(|error| Refusal::Record(error.to_string()))?;
    if record.revision.ancestors.contains(&record.revision.id) {
        return Err(Refusal::OwnAncestor);
    }
    if record.content != contents.map(Contents::digest) {
        return Err(Refusal::OtherContents);
    }
    let mut files = BTreeMap::new();
    for (digest, size) in contents.map(Contents::files).unwrap_or_default() {
        if files.insert(digest, size).is_some() {
            return Err(Refusal::TwoSizes(digest));
        }
    }
    Ok((record, files))
}

/// A title as any device can show it.
fn plain(title: &str) -> String {
    title
        .chars()
        .filter(|&c| !c.is_control() && !is_bidi_format(c))
        .take(TITLE_LIMIT)
        .collect()
}

fn refused(game: &GameId, refusal: Refusal) -> Answer {
    error!(%game, %refusal, "a save is refused");
    Answer::Refused(refusal)
}

/// The digest that a file is named by.
fn digest_of(path: &Path) -> Option<Digest> {
    path.file_name()?.to_str()?.parse().ok()
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

/// A panic elsewhere leaves nothing half done: a transaction is undone when it is dropped.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
