//! A store in memory, with its files in a directory of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek as _, SeekFrom};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use hearth_id::{GameId, ProfileId};
use hearth_peer::{
    CoverSize, DeviceList, GameKey, GameList, GameOffer, Item, Layout, ListedGame, Marks,
    MissingFile, Offer, Overview, Player, PublicKey, Reception, SaveHead, SaveKey, SaveOffer,
    SecretKey, Services, Statements, Store, StoreError, StoreResult, Wanted,
};
use hearth_save::{Contents, Digest, Made, Part, Record, SessionId};
use serde::Serialize;
use tempfile::TempDir;

pub type TestResult<T = ()> = Result<T, Box<dyn Error>>;

pub struct Memory {
    directory: TempDir,
    own: PublicKey,
    state: Mutex<State>,
    /// Runs in the middle of a commit.
    pub during_commit: Box<dyn Fn() + Send + Sync>,
}

struct State {
    devices: DeviceList,
    players: Vec<Player>,
    marks: Vec<Marks>,
    layouts: Vec<Layout>,
    wanted: Vec<Wanted>,
    lists: BTreeMap<PublicKey, GameList>,
    covers: BTreeMap<GameKey, Vec<u8>>,
    items: BTreeMap<Item, Offer>,
    receiving: BTreeMap<Item, Offer>,
}

impl Memory {
    pub fn new(own: PublicKey) -> TestResult<Self> {
        let directory = TempDir::new()?;
        fs::create_dir(directory.path().join("whole"))?;
        fs::create_dir(directory.path().join("arriving"))?;
        Ok(Self {
            directory,
            own,
            state: Mutex::new(State {
                devices: DeviceList::new(own),
                players: Vec::new(),
                marks: Vec::new(),
                layouts: Vec::new(),
                wanted: Vec::new(),
                lists: BTreeMap::from([(own, GameList::default())]),
                covers: BTreeMap::new(),
                items: BTreeMap::new(),
                receiving: BTreeMap::new(),
            }),
            during_commit: Box::new(|| {}),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn whole(&self, digest: &Digest) -> PathBuf {
        self.directory.path().join("whole").join(digest.to_string())
    }

    fn arriving(&self, digest: &Digest) -> PathBuf {
        self.directory
            .path()
            .join("arriving")
            .join(digest.to_string())
    }

    /// Signs the entry of a device that was paired.
    pub fn add_device(&self, key: &SecretKey, device: &hearth_peer::Device) -> TestResult {
        self.state().devices.add(key, device)?;
        Ok(())
    }

    /// Lays down files of the player, and says what they hold.
    fn lay(&self, files: &[(&str, &[u8])]) -> TestResult<Contents> {
        let directory = TempDir::new()?;
        for (name, bytes) in files {
            fs::write(directory.path().join(name), bytes)?;
            fs::write(self.whole(&Digest::of(bytes)), bytes)?;
        }
        Ok(Contents::read(directory.path(), |_| Ok(Part::Whole))?)
    }

    pub fn add_save(&self, bytes: &[u8]) -> TestResult<SaveKey> {
        let contents = self.lay(&[("save.sav", bytes)])?;
        let made = Made {
            session: SessionId::generate()?,
            console: "console".to_owned(),
            console_name: "Console".to_owned(),
            written: 1_800_000_000,
            play_time: 60,
        };
        let offer = SaveOffer {
            player: ProfileId::generate(),
            game: game()?,
            title: "Game".to_owned(),
            record: Record::first(contents.digest(), None, made)?,
            contents,
        };
        let key = offer.key();
        self.state()
            .items
            .insert(Item::Save(key.clone()), Offer::Save(offer));
        Ok(key)
    }

    pub fn add_game(&self, files: &[(&str, &[u8])]) -> TestResult<GameKey> {
        let contents = self.lay(files)?;
        let key = GameKey {
            game: game()?,
            version: contents.digest(),
        };
        let listed = ListedGame {
            key: key.clone(),
            title: "Game".to_owned(),
            system: "gba".to_owned(),
            size: contents.size(),
            added: 1_800_000_000,
            cover: None,
            save_format: None,
        };
        let mut state = self.state();
        let list = state.lists.entry(self.own).or_default();
        list.revision += 1;
        list.games.push(listed.clone());
        state.items.insert(
            Item::Game(key.clone()),
            Offer::Game(GameOffer {
                listed,
                contents,
                record: serde_json::Map::new(),
            }),
        );
        Ok(key)
    }

    /// The bytes of the files of an item that is here whole.
    pub fn files(&self, item: &Item) -> io::Result<Option<BTreeSet<Vec<u8>>>> {
        let Some(offer) = self.state().items.get(item).cloned() else {
            return Ok(None);
        };
        contents(&offer)
            .files()
            .iter()
            .map(|(digest, _)| fs::read(self.whole(digest)))
            .collect::<io::Result<_>>()
            .map(Some)
    }

    fn receiving(&self, item: &Item) -> StoreResult<Offer> {
        self.state()
            .receiving
            .get(item)
            .cloned()
            .ok_or(StoreError::Gone)
    }
}

pub fn game() -> TestResult<GameId> {
    Ok("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".parse()?)
}

fn contents(offer: &Offer) -> &Contents {
    match offer {
        Offer::Save(offer) => &offer.contents,
        Offer::Game(offer) => &offer.contents,
    }
}

fn digest(of: &impl Serialize) -> StoreResult<Digest> {
    serde_json::to_vec(of)
        .map(|text| Digest::of(&text))
        .map_err(|error| StoreError::Other(error.to_string()))
}

impl Store for Memory {
    fn overview(&self) -> StoreResult<Overview> {
        let saves = digest(&self.saves()?)?;
        let state = self.state();
        Ok(Overview {
            devices: digest(&state.devices.statements())?,
            players: digest(&state.players)?,
            marks: digest(&state.marks)?,
            layouts: digest(&state.layouts)?,
            saves,
            wanted: digest(&state.wanted)?,
            games: state
                .lists
                .iter()
                .map(|(device, list)| (*device, list.revision))
                .collect(),
        })
    }

    fn devices(&self) -> StoreResult<Statements> {
        Ok(self.state().devices.statements())
    }

    fn learn_devices(&self, statements: Statements) -> StoreResult<()> {
        self.state().devices.merge(&statements);
        Ok(())
    }

    fn players(&self) -> StoreResult<Vec<Player>> {
        Ok(self.state().players.clone())
    }

    fn learn_players(&self, players: Vec<Player>) -> StoreResult<()> {
        self.state().players = players;
        Ok(())
    }

    fn marks(&self) -> StoreResult<Vec<Marks>> {
        Ok(self.state().marks.clone())
    }

    fn learn_marks(&self, marks: Vec<Marks>) -> StoreResult<()> {
        self.state().marks = marks;
        Ok(())
    }

    fn layouts(&self) -> StoreResult<Vec<Layout>> {
        Ok(self.state().layouts.clone())
    }

    fn learn_layouts(&self, layouts: Vec<Layout>) -> StoreResult<()> {
        self.state().layouts = layouts;
        Ok(())
    }

    fn saves(&self) -> StoreResult<Vec<SaveHead>> {
        Ok(self
            .state()
            .items
            .values()
            .filter_map(|offer| match offer {
                Offer::Save(offer) => Some(SaveHead {
                    key: offer.key(),
                    content: Some(offer.contents.digest()),
                    size: offer.contents.size(),
                }),
                Offer::Game(_) => None,
            })
            .collect())
    }

    fn lacking(&self, heads: Vec<SaveHead>) -> StoreResult<Vec<SaveKey>> {
        let state = self.state();
        Ok(heads
            .into_iter()
            .map(|head| head.key)
            .filter(|key| !state.items.contains_key(&Item::Save(key.clone())))
            .collect())
    }

    fn earlier_saves(&self, _of: &SaveKey) -> StoreResult<Vec<SaveOffer>> {
        Ok(Vec::new())
    }

    fn games(&self, device: &PublicKey) -> StoreResult<Option<GameList>> {
        Ok(self.state().lists.get(device).cloned())
    }

    fn learn_games(&self, device: &PublicKey, list: GameList) -> StoreResult<()> {
        self.state().lists.insert(*device, list);
        Ok(())
    }

    fn lacking_covers(&self, _device: &PublicKey) -> StoreResult<Vec<GameKey>> {
        Ok(Vec::new())
    }

    fn cover(&self, game: &GameKey, _size: CoverSize) -> StoreResult<Option<Vec<u8>>> {
        Ok(self.state().covers.get(game).cloned())
    }

    fn learn_cover(&self, game: &GameKey, _size: CoverSize, image: Vec<u8>) -> StoreResult<()> {
        self.state().covers.insert(game.clone(), image);
        Ok(())
    }

    fn wanted(&self) -> StoreResult<Vec<Wanted>> {
        Ok(self.state().wanted.clone())
    }

    fn learn_wanted(&self, wanted: Vec<Wanted>) -> StoreResult<()> {
        self.state().wanted = wanted;
        Ok(())
    }

    fn offer(&self, item: &Item) -> StoreResult<Option<Offer>> {
        Ok(self.state().items.get(item).cloned())
    }

    fn source(&self, _item: &Item, digest: &Digest) -> StoreResult<File> {
        match File::open(self.whole(digest)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(StoreError::Gone),
            file => Ok(file?),
        }
    }

    fn receive(&self, _from: &PublicKey, offer: Offer) -> StoreResult<Reception> {
        let item = offer.item();
        if self.state().items.contains_key(&item) {
            return Ok(Reception::AlreadyHere);
        }
        let missing = contents(&offer)
            .files()
            .into_iter()
            .filter(|(digest, _)| !self.whole(digest).exists())
            .map(|(digest, size)| MissingFile {
                digest,
                size,
                held: fs::metadata(self.arriving(&digest)).map_or(0, |file| file.len()),
            })
            .collect();
        self.state().receiving.insert(item, offer);
        Ok(Reception::Missing(missing))
    }

    fn sink(&self, item: &Item, digest: &Digest) -> StoreResult<File> {
        self.receiving(item)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.arriving(digest))?;
        file.seek(SeekFrom::End(0))?;
        Ok(file)
    }

    fn received(&self, item: &Item, digest: &Digest) -> StoreResult<()> {
        self.receiving(item)?;
        let arriving = self.arriving(digest);
        if Digest::of_reader(File::open(&arriving)?)?.0 != *digest {
            fs::remove_file(arriving)?;
            return Err(StoreError::Damaged);
        }
        fs::rename(arriving, self.whole(digest))?;
        Ok(())
    }

    fn commit(&self, item: &Item) -> StoreResult<()> {
        let offer = self.receiving(item)?;
        if contents(&offer)
            .files()
            .iter()
            .any(|(digest, _)| !self.whole(digest).exists())
        {
            return Err(StoreError::Other("a file is missing".to_owned()));
        }
        (self.during_commit)();
        let mut state = self.state();
        state.receiving.remove(item);
        state.items.insert(item.clone(), offer);
        Ok(())
    }

    fn abandon(&self, item: &Item) -> StoreResult<()> {
        self.state().receiving.remove(item);
        Ok(())
    }

    fn take_game(&self, _from: &PublicKey, _game: &GameKey) -> StoreResult<bool> {
        Ok(true)
    }

    fn keeps_game(&self, game: &GameKey) -> StoreResult<bool> {
        Ok(self.state().items.contains_key(&Item::Game(game.clone())))
    }

    fn remove_game(&self, _game: &GameKey) -> StoreResult<bool> {
        Ok(false)
    }
}

/// Answers what it is asked, for the service `echo` alone.
pub struct Echo;

impl Services for Echo {
    fn answer(&self, _from: &PublicKey, service: &str, body: &str) -> Option<String> {
        (service == "echo").then(|| body.to_owned())
    }
}
