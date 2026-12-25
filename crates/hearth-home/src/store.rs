//! What the service answers to the other devices of the home: [`hearth_peer::Store`] over its
//! stores of saves and of games, and what the devices share beside these.
//!
//! The service has no player and plays nothing, so it never adds to what the devices tell
//! each other: it merges what each says with what it knows, by the rules that they all
//! follow, and gives the result to the next one. Two consoles that are never on together so
//! hear of each other.
//!
//! Every call blocks, and several can run at once. The locks here are held to look something
//! up or for a transaction of `home.db`, never while another file is read, written or synced.
//! They are taken in this order: the devices, the claims of the saves, the database.

mod covers;
mod games;
mod saves;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use hearth_library::Interrupt;
use hearth_peer::{
    CoverSize, DeviceList, GameKey, GameList, GameOffer, Item, Layout, Marks, MissingFile, Offer,
    Overview, Player, PublicKey, Reception, SaveHead, SaveKey, SaveOffer, Statements, Store,
    StoreError, StoreResult, Wanted,
};
use hearth_save::Digest;
use rusqlite::Connection;
use serde::Serialize;
use tracing::{error, info, warn};

use self::covers::{Covers, SMALL};
use crate::database::{self, Database};
use crate::games::{Answer, Commit, Games, Purpose, Transfer, is_picture};
use crate::saves::{Arrival, Outcome, Saves};
use crate::shared::{devices, layouts, lists, marks, players};
use crate::shelf::Shelf;

/// How long nothing comes of an item before its reception gives up its place to another one,
/// when the disk has no room for both. The bytes that came stay as long as there is room.
const IDLE: Duration = Duration::from_secs(10 * 60);

/// The store of the home service.
pub struct HomeStore {
    own: PublicKey,
    database: Database,
    saves: Saves,
    games: Games,
    shelf: Option<Shelf>,
    /// Whether the list of the service's own games can be told: not before the first look at
    /// the directory that its owner names, whose games would seem gone.
    is_listed: AtomicBool,
    covers: Covers,
    devices: Mutex<DeviceList>,
    receiving: Mutex<HashMap<Item, Reserved>>,
    /// The digests of an overview, with the count of changes of `home.db` that they were made
    /// at.
    digests: Mutex<Option<(u64, Digests)>>,
}

/// An item being received.
struct Reserved {
    /// When a device last asked something about it.
    used: Instant,
    incoming: Arc<Incoming>,
}

struct Incoming {
    what: What,
    /// The bytes of each missing file that the device was told are here: it goes on from there.
    held: HashMap<Digest, u64>,
}

enum What {
    Save(Box<Arrival>),
    Game(Box<Transfer>),
}

/// What an overview says of the parts that `home.db` holds, but for the devices.
#[derive(Clone, Copy)]
struct Digests {
    players: Digest,
    marks: Digest,
    layouts: Digest,
    saves: Digest,
    wanted: Digest,
}

impl HomeStore {
    /// Opens every store in the directory `data`. `own` is the key of the service, `shelf` the
    /// directory of games that its owner names, and the files that only earlier saves have
    /// take at most `earlier_limit` bytes.
    pub fn open(
        data: &Path,
        own: PublicKey,
        shelf: Option<Shelf>,
        earlier_limit: u64,
    ) -> StoreResult<Self> {
        let database = Database::open(data)?;
        let saves = Saves::open(data, database.clone(), earlier_limit)?;
        let list = {
            let db = database.lock();
            DeviceList::restore(own, devices::anchor(&db)?, devices::statements(&db)?)
        };
        let store = Self {
            own,
            saves,
            games: Games::open(data)?,
            is_listed: AtomicBool::new(shelf.is_none()),
            shelf,
            covers: Covers::open(data).map_err(from_io)?,
            devices: Mutex::new(list),
            receiving: Mutex::default(),
            digests: Mutex::default(),
            database,
        };
        // What a stop kept from being done after a game came or left.
        let mut covers = lists::own_covers(&store.database.lock())?;
        covers.retain(|_, cover| cover.is_some_and(|cover| store.covers.has(&cover)));
        for game in store.games.list()?.games {
            let key = games::peer_key(&game.key());
            if !covers.contains_key(&key) {
                store.adopt_cover(&key)?;
            }
        }
        store.release_passing()?;
        if store.shelf.is_none() {
            store.forget_covers()?;
        }
        store.drop_covers()?;
        Ok(store)
    }

    /// Believes what `console` says of the devices of the home, as the one that the service
    /// was just paired with. Later ones are believed because it, or another, added them.
    pub fn pair_with(&self, console: PublicKey) -> StoreResult<()> {
        let mut list = lock(&self.devices);
        let db = self.database.lock();
        let anchor = devices::anchor(&db)?;
        if anchor.is_none_or(|anchor| list.is_removed(&anchor)) {
            devices::set_anchor(&db, &console)?;
            *list = DeviceList::restore(self.own, Some(console), list.statements());
        }
        Ok(())
    }

    /// Looks at the directory of games that the owner names, and gives the time to wait
    /// before the next look. `None` without such a directory, or once `interrupt` is set.
    pub fn look(&self, interrupt: &Interrupt) -> StoreResult<Option<Duration>> {
        let Some(shelf) = &self.shelf else {
            return Ok(None);
        };
        let looked = shelf.look(interrupt);
        if !matches!(looked, Ok(None)) {
            // A directory that cannot be read has no games to give either.
            self.is_listed.store(true, Ordering::Relaxed);
        }
        let Some(look) = looked? else {
            return Ok(None);
        };
        let known = lists::own_covers(&self.database.lock())?;
        for game in look.list.games() {
            let key = GameKey {
                game: game.id(),
                version: game.version(),
            };
            if game.has_cover() && !known.contains_key(&key) {
                if interrupt.get().is_some() {
                    return Ok(None);
                }
                let cover = games::cover(&self.games, Some(shelf), &key)?;
                self.keep_if_small(&key, cover.as_deref())?;
            }
        }
        self.forget_covers()?;
        self.drop_covers()?;
        Ok(Some(look.next))
    }

    /// Forgets the small covers of own games that are here no more.
    fn forget_covers(&self) -> StoreResult<()> {
        let known = lists::own_covers(&self.database.lock())?;
        let listed = games::list(&self.games, self.shelf.as_ref(), &|_| None)?;
        let own: HashSet<GameKey> = listed.into_iter().map(|game| game.key).collect();
        self.change(|db| {
            for key in known.keys().filter(|key| !own.contains(key)) {
                lists::forget_own_cover(db, key)?;
            }
            Ok(())
        })
    }

    /// Runs `change` in one transaction of `home.db`.
    fn change<T>(&self, change: impl FnOnce(&Connection) -> StoreResult<T>) -> StoreResult<T> {
        let mut db = self.database.lock();
        let transaction = db.transaction().map_err(from_sql)?;
        let changed = change(&transaction)?;
        transaction.commit().map_err(from_sql)?;
        Ok(changed)
    }

    /// The list of the games of the service itself, with a revision that grows each time that
    /// the list is another one.
    fn own_list(&self) -> StoreResult<Option<GameList>> {
        if !self.is_listed.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let covers = lists::own_covers(&self.database.lock())?;
        let cover = |key: &GameKey| covers.get(key).copied().flatten();
        let games = games::list(&self.games, self.shelf.as_ref(), &cover)?;
        let digest = digest_of(&games)?;
        let revision = lists::own_revision(&self.database.lock(), &digest)?;
        Ok(Some(GameList { revision, games }))
    }

    fn digests(&self) -> StoreResult<Digests> {
        // Read first: a change that comes meanwhile makes these digests too old, never too new.
        let changes = self.database.lock().total_changes();
        if let Some((at, digests)) = *lock(&self.digests)
            && at == changes
        {
            return Ok(digests);
        }
        let digests = Digests {
            players: digest_of(&self.players()?)?,
            marks: digest_of(&self.marks()?)?,
            layouts: digest_of(&self.layouts()?)?,
            saves: digest_of(&self.saves()?)?,
            wanted: digest_of(&self.wanted()?)?,
        };
        *lock(&self.digests) = Some((changes, digests));
        Ok(digests)
    }

    /// Takes a small cover that is here for the service's own copy of a game, so that it
    /// stays when the console that gave it no longer has the game.
    fn adopt_cover(&self, key: &GameKey) -> StoreResult<()> {
        if !self.games.keeps(&games::own_key(key)) {
            return Ok(());
        }
        self.change(|db| {
            let cover = lists::covers_of_game(db, key)?
                .into_iter()
                .find(|cover| self.covers.has(cover));
            match cover {
                Some(cover) => Ok(lists::set_own_cover(db, key, Some(&cover))?),
                None => Ok(()),
            }
        })
    }

    /// Uses the full cover of an own game as its small one, if it is small enough. This
    /// program reads no picture, so it cannot make a smaller one of it.
    fn keep_if_small(&self, key: &GameKey, cover: Option<&[u8]>) -> StoreResult<()> {
        let small = cover.filter(|image| image.len() <= SMALL && is_picture(image));
        let kept = match small {
            Some(image) => {
                let digest = Digest::of(image);
                let is_kept = self.covers.keep(digest, image).map_err(from_io)?;
                is_kept.then_some(digest)
            }
            None => None,
        };
        Ok(lists::set_own_cover(
            &self.database.lock(),
            key,
            kept.as_ref(),
        )?)
    }

    /// Deletes the small covers of games that no list has any more.
    fn drop_covers(&self) -> StoreResult<()> {
        let named = lists::named_covers(&self.database.lock())?;
        self.covers.retain(&named);
        Ok(())
    }

    /// Deletes the games that only pass through and that nobody waits for any more: each
    /// console that asked for one has it, or left the home.
    fn release_passing(&self) -> StoreResult<()> {
        for key in self.games.passing()? {
            let peer_key = games::peer_key(&key);
            self.keep_sent(&peer_key)?;
            let is_awaited = {
                let db = self.database.lock();
                lists::is_wanted(&db, &peer_key)? || lists::is_sent(&db, &peer_key)?
            };
            if !is_awaited && self.games.forget_passing(&key)? {
                info!(game = %key.id, "a game that passed through leaves");
            }
        }
        Ok(())
    }

    fn receive_once(&self, offer: &Offer) -> StoreResult<Result<Incoming, Reception>> {
        match offer {
            Offer::Save(offer) => self.receive_save(offer),
            Offer::Game(offer) => self.receive_game(offer),
        }
    }

    fn receive_save(&self, offer: &SaveOffer) -> StoreResult<Result<Incoming, Reception>> {
        use crate::saves::Answer;
        Ok(match saves::receive(&self.saves, offer)? {
            Answer::Wanted(arrival) => {
                let missing = arrival.missing().into_iter();
                let held = missing.map(|file| (file.digest, file.received)).collect();
                let what = What::Save(arrival);
                Ok(Incoming { what, held })
            }
            Answer::AlreadyHere | Answer::Older => Err(Reception::AlreadyHere),
            Answer::NoRoom => Err(Reception::NoRoom),
            Answer::Refused(_) => Err(Reception::Refused),
        })
    }

    fn receive_game(&self, offer: &GameOffer) -> StoreResult<Result<Incoming, Reception>> {
        let key = &offer.listed.key;
        if offer.contents.digest() != key.version {
            error!(game = %key.game, "a game is refused: its version is not that of its files");
            return Ok(Err(Reception::Refused));
        }
        let (is_sent, is_wanted) = {
            let db = self.database.lock();
            (lists::is_sent(&db, key)?, lists::is_wanted(&db, key)?)
        };
        let purpose = match (is_sent, is_wanted) {
            (true, _) => Purpose::Kept,
            (false, true) => Purpose::Passing,
            (false, false) => return Ok(Err(Reception::Refused)),
        };
        Ok(
            match self.games.offer(&games::to_store(offer.clone()), purpose)? {
                Answer::Accepted(transfer) => {
                    let missing = transfer.missing().into_iter();
                    let held = missing.map(|file| (file.digest, file.offset)).collect();
                    let what = What::Game(transfer);
                    Ok(Incoming { what, held })
                }
                Answer::AlreadyHere => {
                    self.game_came(key)?;
                    Err(Reception::AlreadyHere)
                }
                Answer::UnderWay => return Err(crate::games::Error::Busy.into()),
                Answer::NoRoom { needed, room } => {
                    warn!(game = %key.game, needed, room, "no room for a game");
                    Err(Reception::NoRoom)
                }
                Answer::Refused(refusal) => {
                    error!(game = %key.game, %refusal, "a game is refused");
                    lists::forget_sent(&self.database.lock(), key)?;
                    Err(Reception::Refused)
                }
            },
        )
    }

    /// What is left to do once a game is in the store.
    fn game_came(&self, key: &GameKey) -> StoreResult<()> {
        self.keep_sent(key)?;
        // Its console may have found it elsewhere meanwhile.
        self.release_passing()
    }

    /// Makes a game stay that is here, if a player sends it. It may have come before that, to
    /// pass through.
    fn keep_sent(&self, key: &GameKey) -> StoreResult<()> {
        let is_sent = lists::is_sent(&self.database.lock(), key)?;
        if !is_sent {
            return Ok(());
        }
        let is_kept = match self.games.keep(&games::own_key(key)) {
            // It is looked at again once it came, and whenever a game leaves.
            Err(crate::games::Error::Busy) => false,
            kept => kept?,
        };
        if is_kept {
            self.adopt_cover(key)?;
            lists::forget_sent(&self.database.lock(), key)?;
        }
        Ok(())
    }

    /// Gives up the receptions of which nothing came for a while, but not the bytes that did.
    /// False when there is none.
    fn drop_idle(&self) -> bool {
        let now = SystemTime::now();
        let is_idle = |reserved: &Reserved| {
            let written = reserved.incoming.written();
            reserved.used.elapsed() >= IDLE
                && written.is_none_or(|at| now.duration_since(at).is_ok_and(|age| age >= IDLE))
        };
        let idle: Vec<Reserved> = lock(&self.receiving)
            .extract_if(|_, reserved| is_idle(reserved))
            .map(|(_, reserved)| reserved)
            .collect();
        !idle.is_empty()
    }

    fn incoming(&self, item: &Item) -> StoreResult<Arc<Incoming>> {
        let mut receiving = lock(&self.receiving);
        let reserved = receiving.get_mut(item).ok_or(StoreError::Gone)?;
        reserved.used = Instant::now();
        Ok(reserved.incoming.clone())
    }

    /// Ends the reception of an item. What it holds is given up when the caller drops it.
    fn end(&self, item: &Item) -> Option<Arc<Incoming>> {
        let ended = lock(&self.receiving).remove(item);
        ended.map(|reserved| reserved.incoming)
    }
}

impl Incoming {
    fn missing(&self) -> Vec<MissingFile> {
        let of = |digest, size| MissingFile {
            digest,
            size,
            held: self.held.get(&digest).copied().unwrap_or(0),
        };
        match &self.what {
            What::Save(arrival) => {
                let missing = arrival.missing().into_iter();
                missing.map(|file| of(file.digest, file.size)).collect()
            }
            What::Game(transfer) => {
                let missing = transfer.missing().into_iter();
                missing.map(|file| of(file.digest, file.size)).collect()
            }
        }
    }

    fn written(&self) -> Option<SystemTime> {
        match &self.what {
            What::Save(arrival) => arrival.written(),
            What::Game(transfer) => transfer.written(),
        }
    }
}

impl Store for HomeStore {
    fn overview(&self) -> StoreResult<Overview> {
        let own = self.own_list()?;
        let digests = self.digests()?;
        let mut games = lists::revisions(&self.database.lock())?;
        games.extend(own.map(|list| (self.own, list.revision)));
        Ok(Overview {
            devices: digest_of(&self.devices()?)?,
            players: digests.players,
            marks: digests.marks,
            layouts: digests.layouts,
            saves: digests.saves,
            wanted: digests.wanted,
            games,
        })
    }

    fn devices(&self) -> StoreResult<Statements> {
        Ok(lock(&self.devices).statements())
    }

    fn learn_devices(&self, statements: Statements) -> StoreResult<()> {
        {
            let mut list = lock(&self.devices);
            let mut merged = list.clone();
            if !merged.merge(&statements).changed {
                return Ok(());
            }
            self.change(|db| {
                devices::set_statements(db, &merged.statements())?;
                Ok(lists::forget_devices(db, |key| merged.is_removed(key))?)
            })?;
            *list = merged;
        }
        self.release_passing()?;
        self.drop_covers()
    }

    fn players(&self) -> StoreResult<Vec<Player>> {
        Ok(players::all(&self.database.lock())?)
    }

    fn learn_players(&self, players: Vec<Player>) -> StoreResult<()> {
        Ok(self.saves.change(|db| players::learn(db, &players))?)
    }

    fn marks(&self) -> StoreResult<Vec<Marks>> {
        Ok(marks::all(&self.database.lock())?)
    }

    fn learn_marks(&self, marks: Vec<Marks>) -> StoreResult<()> {
        self.change(|db| Ok(marks::learn(db, &marks)?))
    }

    fn layouts(&self) -> StoreResult<Vec<Layout>> {
        Ok(layouts::all(&self.database.lock())?)
    }

    fn learn_layouts(&self, layouts: Vec<Layout>) -> StoreResult<()> {
        self.change(|db| Ok(layouts::learn(db, &layouts)?))
    }

    fn saves(&self) -> StoreResult<Vec<SaveHead>> {
        saves::heads(&self.saves)
    }

    fn lacking(&self, heads: Vec<SaveHead>) -> StoreResult<Vec<SaveKey>> {
        saves::lacking(&self.saves, heads)
    }

    fn earlier_saves(&self, of: &SaveKey) -> StoreResult<Vec<SaveOffer>> {
        saves::earlier(&self.saves, of)
    }

    fn games(&self, device: &PublicKey) -> StoreResult<Option<GameList>> {
        if *device == self.own {
            return self.own_list();
        }
        Ok(lists::list(&self.database.lock(), device)?)
    }

    fn learn_games(&self, device: &PublicKey, list: GameList) -> StoreResult<()> {
        if *device == self.own {
            return self.change(|db| Ok(lists::pass_own_revision(db, list.revision)?));
        }
        {
            let devices = lock(&self.devices);
            if devices.is_removed(device) {
                return Ok(());
            }
            self.change(|db| Ok(lists::learn(db, device, &list)?))?;
        }
        self.release_passing()?;
        self.drop_covers()
    }

    fn lacking_covers(&self, device: &PublicKey) -> StoreResult<Vec<GameKey>> {
        let named = lists::covers_of_device(&self.database.lock(), device)?;
        let lacking = named
            .into_iter()
            .filter(|(_, cover)| self.covers.lacks(cover));
        Ok(lacking.map(|(key, _)| key).collect())
    }

    fn cover(&self, game: &GameKey, size: CoverSize) -> StoreResult<Option<Vec<u8>>> {
        if size == CoverSize::Full {
            return games::cover(&self.games, self.shelf.as_ref(), game);
        }
        let named = lists::covers_of_game(&self.database.lock(), game)?;
        for cover in named {
            if let Some(image) = self.covers.read(&cover).map_err(from_io)? {
                return Ok(Some(image));
            }
        }
        // A lost one is no longer told of; the next look makes that of a named game again.
        lists::forget_own_cover(&self.database.lock(), game)?;
        Ok(None)
    }

    fn learn_cover(&self, game: &GameKey, size: CoverSize, image: Vec<u8>) -> StoreResult<()> {
        if size == CoverSize::Full {
            self.games.set_cover(&games::own_key(game), &image)?;
            return if lists::covers_of_game(&self.database.lock(), game)?.is_empty() {
                self.keep_if_small(game, Some(&image))
            } else {
                Ok(())
            };
        }
        let digest = Digest::of(&image);
        if !lists::covers_of_game(&self.database.lock(), game)?.contains(&digest) {
            return Err(StoreError::Damaged);
        }
        if image.len() > SMALL || !is_picture(&image) {
            self.covers.refuse(digest);
            return Err(StoreError::Other("not a small cover".to_owned()));
        }
        if !self.covers.keep(digest, &image).map_err(from_io)? {
            return Err(StoreError::NoRoom);
        }
        self.adopt_cover(game)
    }

    fn wanted(&self) -> StoreResult<Vec<Wanted>> {
        Ok(lists::wanted(&self.database.lock())?)
    }

    fn learn_wanted(&self, wanted: Vec<Wanted>) -> StoreResult<()> {
        let devices = lock(&self.devices);
        let wanted = wanted
            .iter()
            .filter(|wanted| wanted.by != self.own && !devices.is_removed(&wanted.by));
        self.change(|db| Ok(lists::learn_wanted(db, wanted)?))
    }

    fn offer(&self, item: &Item) -> StoreResult<Option<Offer>> {
        match item {
            Item::Save(key) => {
                let Some(save) = saves::find(&self.saves, key)? else {
                    return Ok(None);
                };
                Ok(saves::offer(&self.saves, key, save)?.map(Offer::Save))
            }
            Item::Game(key) => {
                let covers = lists::own_covers(&self.database.lock())?;
                let cover = |key: &GameKey| covers.get(key).copied().flatten();
                let offer = games::offer(&self.games, self.shelf.as_ref(), key, &cover)?;
                Ok(offer.map(Offer::Game))
            }
        }
    }

    fn source(&self, item: &Item, digest: &Digest) -> StoreResult<File> {
        match item {
            Item::Save(key) => {
                let save = saves::find(&self.saves, key)?.ok_or(StoreError::Gone)?;
                let contents = self.saves.contents(save.id)?.ok_or(StoreError::Gone)?;
                if !contents.files().iter().any(|(file, _)| file == digest) {
                    return Err(StoreError::Gone);
                }
                Ok(self.saves.open_file(digest)?)
            }
            Item::Game(key) => games::source(&self.games, self.shelf.as_ref(), key, digest),
        }
    }

    fn receive(&self, _from: &PublicKey, offer: Offer) -> StoreResult<Reception> {
        let item = offer.item();
        // The device that sent it before was cut, or another one takes over from it.
        drop(self.end(&item));
        let mut answer = self.receive_once(&offer)?;
        if matches!(answer, Err(Reception::NoRoom)) && self.drop_idle() {
            answer = self.receive_once(&offer)?;
        }
        let incoming = match answer {
            Ok(incoming) => incoming,
            Err(reception) => return Ok(reception),
        };
        let missing = incoming.missing();
        let reserved = Reserved {
            used: Instant::now(),
            incoming: Arc::new(incoming),
        };
        let replaced = lock(&self.receiving).insert(item, reserved);
        drop(replaced);
        Ok(Reception::Missing(missing))
    }

    fn sink(&self, item: &Item, digest: &Digest) -> StoreResult<File> {
        let incoming = self.incoming(item)?;
        let held = *incoming.held.get(digest).ok_or(StoreError::Gone)?;
        Ok(match &incoming.what {
            What::Save(arrival) => arrival.sink(digest, held)?,
            What::Game(transfer) => transfer.sink(digest, held)?,
        })
    }

    fn received(&self, item: &Item, digest: &Digest) -> StoreResult<()> {
        match &self.incoming(item)?.what {
            What::Save(arrival) => arrival.received(digest)?,
            What::Game(transfer) => transfer.received(digest)?,
        }
        Ok(())
    }

    fn commit(&self, item: &Item) -> StoreResult<()> {
        let incoming = self.end(item).ok_or(StoreError::Gone)?;
        match (&incoming.what, item) {
            (What::Save(arrival), _) => match arrival.commit()? {
                Outcome::Kept | Outcome::AlreadyHere | Outcome::Older => Ok(()),
                Outcome::Incomplete => Err(StoreError::Other("a file is missing".to_owned())),
                Outcome::Refused(refusal) => Err(StoreError::Other(refusal.to_string())),
            },
            (What::Game(transfer), Item::Game(key)) => {
                if let Commit::Missing(missing) = transfer.commit()? {
                    warn!(game = %key.game, files = missing.len(), "a game lacks files");
                    return Err(StoreError::Damaged);
                }
                drop(incoming);
                self.game_came(key)
            }
            (What::Game(_), Item::Save(_)) => Err(StoreError::Gone),
        }
    }

    fn abandon(&self, item: &Item) -> StoreResult<()> {
        let incoming = self.end(item);
        if let Some(What::Save(arrival)) = incoming.as_deref().map(|incoming| &incoming.what) {
            arrival.abandon()?;
        }
        drop(incoming);
        if let Item::Game(key) = item {
            lists::forget_sent(&self.database.lock(), key)?;
            self.games.discard(&games::own_key(key))?;
        }
        Ok(())
    }

    fn take_game(&self, from: &PublicKey, game: &GameKey) -> StoreResult<bool> {
        if self.games.contents(&games::own_key(game)).is_err() {
            let room = self.games.room()?;
            // Without a list that has it, the offer tells its size.
            let listed = lists::listed(&self.database.lock(), from, game)?;
            if listed.is_some_and(|listed| listed.size > room) {
                return Ok(false);
            }
        }
        if !lists::expect_sent(&self.database.lock(), game)? {
            return Ok(false);
        }
        self.keep_sent(game)?;
        Ok(true)
    }

    fn keeps_game(&self, game: &GameKey) -> StoreResult<bool> {
        let key = games::own_key(game);
        Ok(self.games.keeps(&key) && self.games.verify(&key)? && self.games.keeps(&key))
    }

    fn remove_game(&self, game: &GameKey) -> StoreResult<bool> {
        let key = games::own_key(game);
        if !self.games.holds(&key) {
            return Ok(false);
        }
        self.games.remove(&key)?;
        lists::forget_own_cover(&self.database.lock(), game)?;
        self.drop_covers()?;
        Ok(true)
    }
}

fn digest_of(value: &impl Serialize) -> StoreResult<Digest> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::from)?;
    Ok(Digest::of(&bytes))
}

fn from_io(error: io::Error) -> StoreError {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => StoreError::NoRoom,
        _ => StoreError::Io(error),
    }
}

fn from_sql(error: rusqlite::Error) -> StoreError {
    match error.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DiskFull) => StoreError::NoRoom,
        _ => StoreError::Other(error.to_string()),
    }
}

impl From<database::Error> for StoreError {
    fn from(error: database::Error) -> Self {
        match error {
            database::Error::Io(error) => from_io(error),
            database::Error::Sql(error) => from_sql(error),
            error => Self::Other(error.to_string()),
        }
    }
}

/// A panic elsewhere leaves nothing half done here.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
