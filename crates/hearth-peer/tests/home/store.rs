//! What a device of the tests keeps.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use hearth_id::{GameId, ProfileId};
use hearth_peer::{
    CoverSize, DeviceList, GameKey, GameList, GameOffer, Item, Layout, ListedGame, Marks,
    MissingFile, Offer, Overview, Player, PublicKey, Reception, SaveHead, SaveKey, SaveOffer,
    Statements, Store, StoreError, StoreResult, Wanted,
};
use hearth_save::{Contents, Digest, Entry, Made, Record, SessionId};
use serde::Serialize;
use tempfile::TempDir;

use super::Error;

/// A call that says how a file came, for the tests to look at.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Called {
    /// A file was opened to go on from this byte.
    Sink(Digest, u64),
    Damaged(Digest),
    Abandoned(Item),
    /// The device from which a game was sent here.
    Taken(PublicKey, GameKey),
}

/// Takes in everything, and keeps the bytes of files in a directory of its own.
pub struct MemoryStore {
    files: TempDir,
    kept: Mutex<Kept>,
}

struct Kept {
    devices: DeviceList,
    players: Vec<Player>,
    marks: Vec<Marks>,
    layouts: Vec<Layout>,
    saves: BTreeMap<SaveKey, SaveOffer>,
    lists: BTreeMap<PublicKey, GameList>,
    games: BTreeMap<GameKey, GameOffer>,
    covers: BTreeMap<GameKey, Vec<u8>>,
    wanted: BTreeSet<Wanted>,
    arriving: BTreeMap<Item, Offer>,
    /// The bytes that this device still takes in.
    room: u64,
    /// Files that it gives with other bytes than theirs.
    corrupt: BTreeSet<Digest>,
    /// How many times something was given to it, but for files.
    learnt: usize,
    called: Vec<Called>,
}

impl MemoryStore {
    pub fn new(own: PublicKey) -> io::Result<Self> {
        Ok(Self {
            files: tempfile::tempdir()?,
            kept: Mutex::new(Kept {
                devices: DeviceList::new(own),
                players: Vec::new(),
                marks: Vec::new(),
                layouts: Vec::new(),
                saves: BTreeMap::new(),
                lists: BTreeMap::new(),
                games: BTreeMap::new(),
                covers: BTreeMap::new(),
                wanted: BTreeSet::new(),
                arriving: BTreeMap::new(),
                room: u64::MAX,
                corrupt: BTreeSet::new(),
                learnt: 0,
                called: Vec::new(),
            }),
        })
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn whole(&self, digest: &Digest) -> PathBuf {
        self.files.path().join(digest.to_string())
    }

    fn partial(&self, digest: &Digest) -> PathBuf {
        self.files.path().join(format!("{digest}.partial"))
    }

    fn held(&self, digest: &Digest) -> u64 {
        fs::metadata(self.partial(digest)).map_or(0, |metadata| metadata.len())
    }

    pub fn with_devices<T>(&self, change: impl FnOnce(&mut DeviceList) -> T) -> T {
        change(&mut self.kept().devices)
    }

    pub fn set_room(&self, room: u64) {
        self.kept().room = room;
    }

    /// Gives this file with other bytes than its own, or no longer.
    pub fn set_corrupt(&self, digest: Digest, is_corrupt: bool) {
        let corrupt = &mut self.kept().corrupt;
        if is_corrupt {
            corrupt.insert(digest);
        } else {
            corrupt.remove(&digest);
        }
    }

    pub fn called(&self) -> Vec<Called> {
        self.kept().called.clone()
    }

    pub fn learnt(&self) -> usize {
        self.kept().learnt
    }

    pub fn has_save(&self, key: &SaveKey) -> bool {
        self.kept().saves.contains_key(key)
    }

    pub fn has_game(&self, key: &GameKey) -> bool {
        self.kept().games.contains_key(key)
    }

    pub fn set_players(&self, players: Vec<Player>) {
        self.kept().players = players;
    }

    /// The bytes that arrived of `digest` and wait for the others.
    pub fn arrived(&self, digest: &Digest) -> u64 {
        self.held(digest)
    }

    pub fn read(&self, digest: &Digest) -> io::Result<Vec<u8>> {
        fs::read(self.whole(digest))
    }

    fn write_files(&self, files: &[(&str, Vec<u8>)]) -> Result<Contents, Error> {
        let mut entries = BTreeMap::new();
        for (path, bytes) in files {
            let digest = Digest::of(bytes);
            fs::write(self.whole(&digest), bytes)?;
            let entry = serde_json::from_value::<Entry>(serde_json::json!({
                "file": { "digest": digest, "size": bytes.len() }
            }))?;
            entries.insert((*path).to_owned(), entry);
        }
        Ok(Contents::try_from(entries)?)
    }

    /// Plays: a new save, with these files.
    pub fn play(
        &self,
        player: ProfileId,
        game: GameId,
        files: &[(&str, Vec<u8>)],
    ) -> Result<SaveKey, Error> {
        let contents = self.write_files(files)?;
        let made = Made {
            session: SessionId::generate()?,
            console: "console".to_owned(),
            console_name: "Console".to_owned(),
            written: 0,
            play_time: 60,
        };
        let offer = SaveOffer {
            player,
            game,
            title: "A game".to_owned(),
            record: Record::first(contents.digest(), None, made)?,
            contents,
        };
        let key = offer.key();
        self.kept().saves.insert(key.clone(), offer);
        Ok(key)
    }

    /// Adds a game to this device, and to its list.
    pub fn install(&self, name: &str, files: &[(&str, Vec<u8>)]) -> Result<GameKey, Error> {
        let contents = self.write_files(files)?;
        let key = GameKey {
            game: super::game(name),
            version: contents.digest(),
        };
        let cover = name.as_bytes().to_vec();
        let listed = ListedGame {
            key: key.clone(),
            title: name.to_owned(),
            system: "gba".to_owned(),
            size: contents.size(),
            added: 0,
            cover: Some(Digest::of(&cover)),
            save_format: None,
        };
        let mut kept = self.kept();
        kept.covers.insert(key.clone(), cover);
        kept.games.insert(
            key.clone(),
            GameOffer {
                listed,
                contents,
                record: serde_json::Map::new(),
            },
        );
        kept.list_games();
        Ok(key)
    }

    pub fn uninstall(&self, game: &GameKey) {
        let mut kept = self.kept();
        kept.games.remove(game);
        kept.list_games();
    }
}

impl Kept {
    fn list_games(&mut self) {
        let list = GameList {
            revision: self
                .lists
                .get(&self.devices.own())
                .map_or(1, |list| list.revision + 1),
            games: self
                .games
                .values()
                .map(|offer| offer.listed.clone())
                .collect(),
        };
        self.lists.insert(self.devices.own(), list);
    }

    fn offer(&self, item: &Item) -> Option<Offer> {
        match item {
            Item::Save(key) => self.saves.get(key).cloned().map(Offer::Save),
            Item::Game(key) => self.games.get(key).cloned().map(Offer::Game),
        }
    }
}

fn digest_of(value: &impl Serialize) -> StoreResult<Digest> {
    let text = serde_json::to_vec(value).map_err(|error| StoreError::Other(error.to_string()))?;
    Ok(Digest::of(&text))
}

fn contents_of(offer: &Offer) -> &Contents {
    match offer {
        Offer::Save(offer) => &offer.contents,
        Offer::Game(offer) => &offer.contents,
    }
}

impl Store for MemoryStore {
    fn overview(&self) -> StoreResult<Overview> {
        let saves = self.saves()?;
        let kept = self.kept();
        Ok(Overview {
            devices: digest_of(&kept.devices.statements())?,
            players: digest_of(&kept.players)?,
            marks: digest_of(&kept.marks)?,
            layouts: digest_of(&kept.layouts)?,
            saves: digest_of(&saves)?,
            wanted: digest_of(&kept.wanted)?,
            games: kept
                .lists
                .iter()
                .map(|(device, list)| (*device, list.revision))
                .collect(),
        })
    }

    fn devices(&self) -> StoreResult<Statements> {
        Ok(self.kept().devices.statements())
    }

    fn learn_devices(&self, statements: Statements) -> StoreResult<()> {
        let mut kept = self.kept();
        kept.learnt += 1;
        kept.devices.merge(&statements);
        Ok(())
    }

    fn players(&self) -> StoreResult<Vec<Player>> {
        Ok(self.kept().players.clone())
    }

    fn learn_players(&self, players: Vec<Player>) -> StoreResult<()> {
        let mut kept = self.kept();
        kept.learnt += 1;
        for player in players {
            if !kept.players.contains(&player) {
                kept.players.push(player);
            }
        }
        kept.players
            .sort_by(|one, other| one.ids.iter().cmp(other.ids.iter()));
        Ok(())
    }

    fn marks(&self) -> StoreResult<Vec<Marks>> {
        Ok(self.kept().marks.clone())
    }

    fn learn_marks(&self, marks: Vec<Marks>) -> StoreResult<()> {
        let mut kept = self.kept();
        kept.learnt += 1;
        kept.marks = marks;
        Ok(())
    }

    fn layouts(&self) -> StoreResult<Vec<Layout>> {
        Ok(self.kept().layouts.clone())
    }

    fn learn_layouts(&self, layouts: Vec<Layout>) -> StoreResult<()> {
        let mut kept = self.kept();
        kept.learnt += 1;
        kept.layouts = layouts;
        Ok(())
    }

    fn saves(&self) -> StoreResult<Vec<SaveHead>> {
        Ok(self
            .kept()
            .saves
            .iter()
            .map(|(key, offer)| SaveHead {
                key: key.clone(),
                content: offer.record.content,
                size: offer.contents.size(),
            })
            .collect())
    }

    fn lacking(&self, heads: Vec<SaveHead>) -> StoreResult<Vec<SaveKey>> {
        let kept = self.kept();
        Ok(heads
            .into_iter()
            .map(|head| head.key)
            .filter(|key| !kept.saves.contains_key(key))
            .collect())
    }

    fn earlier_saves(&self, of: &SaveKey) -> StoreResult<Vec<SaveOffer>> {
        Ok(self.kept().saves.get(of).cloned().into_iter().collect())
    }

    fn games(&self, device: &PublicKey) -> StoreResult<Option<GameList>> {
        Ok(self.kept().lists.get(device).cloned())
    }

    fn learn_games(&self, device: &PublicKey, list: GameList) -> StoreResult<()> {
        let mut kept = self.kept();
        kept.learnt += 1;
        kept.lists.insert(*device, list);
        Ok(())
    }

    fn lacking_covers(&self, device: &PublicKey) -> StoreResult<Vec<GameKey>> {
        let kept = self.kept();
        let Some(list) = kept.lists.get(device) else {
            return Ok(Vec::new());
        };
        Ok(list
            .games
            .iter()
            .map(|listed| listed.key.clone())
            .filter(|key| !kept.covers.contains_key(key))
            .collect())
    }

    fn cover(&self, game: &GameKey, _size: CoverSize) -> StoreResult<Option<Vec<u8>>> {
        Ok(self.kept().covers.get(game).cloned())
    }

    fn learn_cover(&self, game: &GameKey, _size: CoverSize, image: Vec<u8>) -> StoreResult<()> {
        self.kept().covers.insert(game.clone(), image);
        Ok(())
    }

    fn wanted(&self) -> StoreResult<Vec<Wanted>> {
        Ok(self.kept().wanted.iter().cloned().collect())
    }

    fn learn_wanted(&self, wanted: Vec<Wanted>) -> StoreResult<()> {
        let mut kept = self.kept();
        kept.learnt += 1;
        kept.wanted.extend(wanted);
        Ok(())
    }

    fn offer(&self, item: &Item) -> StoreResult<Option<Offer>> {
        Ok(self.kept().offer(item))
    }

    fn source(&self, item: &Item, digest: &Digest) -> StoreResult<File> {
        let kept = self.kept();
        let offer = kept.offer(item).ok_or(StoreError::Gone)?;
        let files = contents_of(&offer).files();
        let (_, size) = files
            .iter()
            .find(|(of, _)| of == digest)
            .ok_or(StoreError::Gone)?;
        if kept.corrupt.contains(digest) {
            let path = self.files.path().join("corrupt");
            fs::write(&path, vec![0; usize::try_from(*size).unwrap_or(0)])?;
            return Ok(File::open(path)?);
        }
        Ok(File::open(self.whole(digest))?)
    }

    fn receive(&self, _from: &PublicKey, offer: Offer) -> StoreResult<Reception> {
        let item = offer.item();
        let mut kept = self.kept();
        if kept.offer(&item).is_some() {
            return Ok(Reception::AlreadyHere);
        }
        let missing: Vec<_> = contents_of(&offer)
            .files()
            .into_iter()
            .filter(|(digest, _)| !self.whole(digest).exists())
            .map(|(digest, size)| MissingFile {
                digest,
                size,
                held: self.held(&digest),
            })
            .collect();
        if missing
            .iter()
            .map(|file| file.size - file.held)
            .sum::<u64>()
            > kept.room
        {
            return Ok(Reception::NoRoom);
        }
        kept.arriving.insert(item, offer);
        Ok(Reception::Missing(missing))
    }

    fn sink(&self, _item: &Item, digest: &Digest) -> StoreResult<File> {
        let held = self.held(digest);
        self.kept().called.push(Called::Sink(*digest, held));
        Ok(OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.partial(digest))?)
    }

    fn received(&self, _item: &Item, digest: &Digest) -> StoreResult<()> {
        let path = self.partial(digest);
        let (found, _) = Digest::of_reader(File::open(&path)?)?;
        if found != *digest {
            fs::remove_file(path)?;
            self.kept().called.push(Called::Damaged(*digest));
            return Err(StoreError::Damaged);
        }
        Ok(fs::rename(path, self.whole(digest))?)
    }

    fn commit(&self, item: &Item) -> StoreResult<()> {
        let mut kept = self.kept();
        let offer = kept.arriving.remove(item).ok_or(StoreError::Gone)?;
        for (digest, _) in contents_of(&offer).files() {
            if !self.whole(&digest).exists() {
                return Err(StoreError::Gone);
            }
        }
        match offer {
            Offer::Save(offer) => {
                kept.saves.insert(offer.key(), offer);
            }
            Offer::Game(offer) => {
                kept.games.insert(offer.listed.key.clone(), offer);
                kept.list_games();
            }
        }
        Ok(())
    }

    fn abandon(&self, item: &Item) -> StoreResult<()> {
        let mut kept = self.kept();
        if let Some(offer) = kept.arriving.remove(item) {
            for (digest, _) in contents_of(&offer).files() {
                if self.partial(&digest).exists() {
                    fs::remove_file(self.partial(&digest))?;
                }
            }
        }
        kept.called.push(Called::Abandoned(item.clone()));
        Ok(())
    }

    fn take_game(&self, from: &PublicKey, game: &GameKey) -> StoreResult<bool> {
        let mut kept = self.kept();
        kept.called.push(Called::Taken(*from, game.clone()));
        Ok(kept.room > 0)
    }

    fn keeps_game(&self, game: &GameKey) -> StoreResult<bool> {
        Ok(self.kept().games.contains_key(game))
    }

    fn remove_game(&self, game: &GameKey) -> StoreResult<bool> {
        let mut kept = self.kept();
        let is_removed = kept.games.remove(game).is_some();
        kept.list_games();
        Ok(is_removed)
    }
}
