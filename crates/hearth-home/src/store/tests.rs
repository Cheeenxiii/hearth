//! The service as the other devices of a home use it: each test speaks to it as hearth-peer
//! does, through its trait alone.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::thread;

use hearth_id::{GameId, ProfileId};
use hearth_peer::{Device, DeviceKind, ListedGame, PlayTime, PlayerLook, SecretKey};
use hearth_save::{Contents, Entry, Made, Record, Revision, SessionId, Shared};
use serde_json::{Map, json};
use tempfile::TempDir;

use super::*;
use crate::saves::EARLIER_LIMIT;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
type Files = BTreeMap<String, Vec<u8>>;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nart";

/// The service, in a directory that outlives it.
struct Home {
    directory: TempDir,
    own: PublicKey,
    store: HomeStore,
}

impl Home {
    fn new() -> TestResult<Self> {
        let directory = tempfile::tempdir()?;
        let own = SecretKey::generate()?.public();
        let store = open(directory.path(), own)?;
        Ok(Self {
            directory,
            own,
            store,
        })
    }

    fn restart(&mut self) -> TestResult {
        let elsewhere = tempfile::tempdir()?;
        // The database has one owner: the old store leaves before the new one opens.
        self.store = open(elsewhere.path(), self.own)?;
        self.store = open(self.directory.path(), self.own)?;
        Ok(())
    }

    fn revision(&self) -> TestResult<u64> {
        let overview = self.store.overview()?;
        Ok(*overview.games.get(&self.own).ok_or("no list")?)
    }

    fn own_games(&self) -> TestResult<Vec<ListedGame>> {
        Ok(self.store.games(&self.own)?.ok_or("no list")?.games)
    }

    fn data(&self, path: &str) -> std::path::PathBuf {
        self.directory.path().join(path)
    }
}

fn open(directory: &Path, own: PublicKey) -> TestResult<HomeStore> {
    let named = directory.join("named");
    let shelf = named.is_dir().then(|| shelf(directory)).transpose()?;
    let data = directory.join("data");
    Ok(HomeStore::open(&data, own, shelf, EARLIER_LIMIT)?)
}

fn shelf(directory: &Path) -> TestResult<Shelf> {
    let data = directory.join("data");
    fs::create_dir_all(&data)?;
    let reader = directory.join("disc-reader");
    Ok(Shelf::open(&directory.join("named"), &data, &reader)?)
}

/// A console, with the saves and the games that it can send.
struct Console {
    key: SecretKey,
    name: String,
}

/// What a console sends, with the bytes of its files.
#[derive(Clone)]
struct Sent {
    offer: Offer,
    files: Files,
}

impl Console {
    fn new(name: &str) -> TestResult<Self> {
        Ok(Self {
            key: SecretKey::generate()?,
            name: name.to_owned(),
        })
    }

    fn public(&self) -> PublicKey {
        self.key.public()
    }

    fn made(&self) -> io::Result<Made> {
        Ok(Made {
            session: SessionId::generate()?,
            console: self.public().to_string(),
            console_name: self.name.clone(),
            written: 1_800_000_000,
            play_time: 60,
            unknown: Map::new(),
        })
    }

    /// A save that the game wrote here, from `before` on if there is one.
    fn play(
        &self,
        player: ProfileId,
        game: GameId,
        before: Option<&Sent>,
        text: &str,
    ) -> TestResult<Sent> {
        let files = files(&[("save", text.as_bytes()), ("d/settings", b"volume=3")]);
        let contents = contents(&files)?;
        let made = self.made()?;
        let record = match before.map(|sent| &sent.offer) {
            Some(Offer::Save(before)) => before.record.next(contents.digest(), None, made)?,
            _ => Record::first(contents.digest(), None, made)?,
        };
        Ok(save(player, game, record, contents, files))
    }

    /// Sends all of an item to the service, as the service fetches it.
    fn send(&self, home: &HomeStore, sent: &Sent) -> TestResult<Reception> {
        let reception = home.receive(&self.public(), sent.offer.clone())?;
        if let Reception::Missing(missing) = &reception {
            for file in missing {
                self.send_file(home, sent, file, u64::MAX)?;
                home.received(&sent.offer.item(), &file.digest)?;
            }
            home.commit(&sent.offer.item())?;
        }
        Ok(reception)
    }

    /// Sends at most `count` bytes of a file, from where the service has it.
    fn send_file(
        &self,
        home: &HomeStore,
        sent: &Sent,
        file: &MissingFile,
        count: u64,
    ) -> TestResult {
        let bytes = sent
            .files
            .values()
            .find(|bytes| Digest::of(bytes) == file.digest)
            .ok_or("asked for a file that was not offered")?;
        assert_eq!(bytes.len() as u64, file.size);
        let mut sink = home.sink(&sent.offer.item(), &file.digest)?;
        assert_eq!(sink.stream_position()?, file.held);
        let rest = &bytes[usize::try_from(file.held)?..];
        let end = rest.len().min(usize::try_from(count).unwrap_or(usize::MAX));
        sink.write_all(&rest[..end])?;
        Ok(())
    }

    /// The list of the games of the console.
    fn list(&self, home: &HomeStore, revision: u64, games: &[&Sent]) -> TestResult {
        let games = games.iter().filter_map(|sent| match &sent.offer {
            Offer::Game(offer) => Some(offer.listed.clone()),
            Offer::Save(_) => None,
        });
        let list = GameList {
            revision,
            games: games.collect(),
        };
        Ok(home.learn_games(&self.public(), list)?)
    }
}

/// Fetches an item from the service, and checks every file of it as a console does.
fn fetch(home: &HomeStore, item: &Item) -> TestResult<Sent> {
    let offer = home.offer(item)?.ok_or("nothing is offered")?;
    let contents = match &offer {
        Offer::Save(offer) => &offer.contents,
        Offer::Game(offer) => &offer.contents,
    };
    let mut files = Files::new();
    for (path, entry) in contents.entries() {
        if let Entry::File { digest, size, .. } = entry {
            let mut bytes = Vec::new();
            // In two parts, as after a cut.
            let source = home.source(item, digest)?;
            source.take(size / 2).read_to_end(&mut bytes)?;
            let mut source = home.source(item, digest)?;
            source.seek(SeekFrom::Start(bytes.len() as u64))?;
            source.read_to_end(&mut bytes)?;
            assert_eq!(Digest::of(&bytes), *digest);
            files.insert(path.to_owned(), bytes);
        }
    }
    Ok(Sent { offer, files })
}

fn files(files: &[(&str, &[u8])]) -> Files {
    let files = files.iter();
    files
        .map(|(path, bytes)| ((*path).to_owned(), bytes.to_vec()))
        .collect()
}

fn contents(files: &Files) -> TestResult<Contents> {
    let mut entries = BTreeMap::new();
    for (path, bytes) in files {
        for (end, _) in path.match_indices('/') {
            entries.insert(
                path[..end].to_owned(),
                Entry::Directory { is_opaque: false },
            );
        }
        entries.insert(
            path.clone(),
            Entry::File {
                digest: Digest::of(bytes),
                size: bytes.len() as u64,
                is_executable: false,
                meaning: None,
            },
        );
    }
    Ok(Contents::try_from(entries)?)
}

fn save(player: ProfileId, game: GameId, record: Record, contents: Contents, files: Files) -> Sent {
    let offer = Offer::Save(SaveOffer {
        player,
        game,
        title: "Quest".to_owned(),
        record,
        contents,
    });
    Sent { offer, files }
}

/// A game as a console offers it.
fn game(title: &str, held: &[(&str, &[u8])]) -> TestResult<Sent> {
    let files = files(held);
    let contents = contents(&files)?;
    let key = GameKey {
        game: id(title),
        version: contents.digest(),
    };
    let offer = Offer::Game(GameOffer {
        listed: ListedGame {
            key,
            title: title.to_owned(),
            system: "gba".to_owned(),
            size: contents.size(),
            added: 1_800_000_000,
            cover: None,
            save_format: Some("later".to_owned()),
        },
        contents,
        record: Map::from_iter([("entry".to_owned(), json!("a.gba"))]),
    });
    Ok(Sent { offer, files })
}

fn id(text: &str) -> GameId {
    GameId::from_digest(*Digest::of(text.as_bytes()).as_bytes())
}

impl Sent {
    fn game(&self) -> TestResult<GameKey> {
        match &self.offer {
            Offer::Game(offer) => Ok(offer.listed.key.clone()),
            Offer::Save(_) => Err("not a game".into()),
        }
    }

    fn save(&self) -> TestResult<&SaveOffer> {
        match &self.offer {
            Offer::Save(offer) => Ok(offer),
            Offer::Game(_) => Err("not a save".into()),
        }
    }

    fn head(&self) -> TestResult<SaveHead> {
        let offer = self.save()?;
        Ok(SaveHead {
            key: offer.key(),
            content: offer.record.content,
            size: offer.contents.size(),
        })
    }

    /// The same game with the small cover `image` in the list.
    fn with_cover(&self, image: &[u8]) -> TestResult<Self> {
        let mut sent = self.clone();
        let Offer::Game(offer) = &mut sent.offer else {
            return Err("not a game".into());
        };
        offer.listed.cover = Some(Digest::of(image));
        Ok(sent)
    }
}

fn first<T: Clone + PartialEq>(value: T) -> io::Result<Shared<T>> {
    Ok(Shared {
        value,
        revision: Revision::from_all([])?,
    })
}

fn next<T: Clone + PartialEq>(before: &Shared<T>, value: T) -> io::Result<Shared<T>> {
    Ok(Shared {
        value,
        revision: Revision::from_all([&before.revision])?,
    })
}

fn look(name: &str) -> PlayerLook {
    PlayerLook {
        name: Some(name.to_owned()),
        number: None,
        avatar: "birds/robin".to_owned(),
    }
}

#[test]
fn two_consoles_never_on_together_exchange_their_saves() -> TestResult {
    let mut home = Home::new()?;
    let (one, other) = (Console::new("Salon")?, Console::new("Bureau")?);
    let player = ProfileId::generate();
    let saves = (0..300)
        .map(|n| one.play(player, id(&n.to_string()), None, &format!("one {n}")))
        .collect::<TestResult<Vec<_>>>()?;
    let heads: Vec<_> = saves.iter().map(Sent::head).collect::<TestResult<_>>()?;
    let lacking = home.store.lacking(heads.clone())?;
    assert_eq!(lacking.len(), saves.len());
    for key in lacking {
        let sent = saves
            .iter()
            .find(|sent| sent.offer.item() == Item::Save(key.clone()));
        one.send(&home.store, sent.ok_or("asked for another save")?)?;
    }
    assert!(home.store.lacking(heads)?.is_empty());
    home.restart()?;

    // The other console plays on from one of them, after the first has left.
    let listed = home.store.saves()?;
    assert_eq!(listed.len(), saves.len());
    for head in &listed {
        let fetched = fetch(&home.store, &Item::Save(head.key.clone()))?;
        assert_eq!(fetched.save()?.title, "Quest");
        assert_eq!(head, &fetched.head()?);
    }
    let fetched = fetch(&home.store, &saves[7].offer.item())?;
    assert_eq!(fetched.files, saves[7].files);
    let before = home.store.overview()?;
    let played = other.play(player, id("7"), Some(&fetched), "played on")?;
    assert_eq!(home.store.lacking(vec![played.head()?])?.len(), 1);
    other.send(&home.store, &played)?;
    let after = home.store.overview()?;
    assert_ne!(before.saves, after.saves);
    assert_eq!((before.marks, &before.games), (after.marks, &after.games));
    home.restart()?;
    assert_eq!(home.store.overview()?, after);

    // The first one hears of it, and its own is older now.
    let back = fetch(&home.store, &played.offer.item())?;
    assert_eq!(back.files["save"], b"played on");
    assert!(home.store.lacking(vec![saves[7].head()?])?.is_empty());
    assert_eq!(one.send(&home.store, &saves[7])?, Reception::AlreadyHere);
    let earlier = home.store.earlier_saves(&played.save()?.key())?;
    assert_eq!(earlier.len(), 1);
    assert_eq!(earlier[0].record, saves[7].save()?.record);
    let earlier = fetch(&home.store, &saves[7].offer.item())?;
    assert_eq!(earlier.files, saves[7].files);
    Ok(())
}

#[test]
fn the_player_chooses_when_both_consoles_moved() -> TestResult {
    let home = Home::new()?;
    let (one, other) = (Console::new("Salon")?, Console::new("Bureau")?);
    let (player, quest) = (ProfileId::generate(), id("Quest"));
    let start = one.play(player, quest, None, "start")?;
    let here = one.play(player, quest, Some(&start), "here")?;
    let there = other.play(player, quest, Some(&start), "there")?;
    one.send(&home.store, &start)?;
    one.send(&home.store, &here)?;
    other.send(&home.store, &there)?;
    assert_eq!(home.store.saves()?.len(), 2);
    for sent in [&here, &there] {
        assert_eq!(fetch(&home.store, &sent.offer.item())?.files, sent.files);
    }

    // What is chosen is here, so its record is all that comes.
    let choice = there
        .save()?
        .record
        .chosen_over(&[&here.save()?.record], other.made()?)?;
    let chosen = save(
        player,
        quest,
        choice,
        there.save()?.contents.clone(),
        there.files.clone(),
    );
    let lacking = home.store.lacking(vec![chosen.head()?])?;
    assert_eq!(lacking, [chosen.save()?.key()]);
    assert_eq!(other.send(&home.store, &chosen)?, Reception::AlreadyHere);
    assert_eq!(home.store.saves()?, [chosen.head()?]);
    assert_eq!(home.store.earlier_saves(&chosen.save()?.key())?.len(), 2);

    // Deleted everywhere, it is told of as a save without a content.
    let deletion = Record::deleted(&[&chosen.save()?.record], one.made()?)?;
    let deletion = save(player, quest, deletion, Contents::default(), Files::new());
    one.send(&home.store, &deletion)?;
    let heads = home.store.saves()?;
    assert_eq!((heads.len(), heads[0].content), (1, None));
    let told = fetch(&home.store, &deletion.offer.item())?;
    assert_eq!(told.save()?.record, deletion.save()?.record);
    Ok(())
}

#[test]
fn a_save_goes_on_where_it_was_cut_whatever_stops() -> TestResult {
    let mut home = Home::new()?;
    let console = Console::new("Salon")?;
    let text = "0123456789".repeat(1000);
    let sent = console.play(ProfileId::generate(), id("Quest"), None, &text)?;
    let item = sent.offer.item();
    let mut held = Vec::new();
    // A restart between any two calls.
    for step in 0.. {
        let reception = home.store.receive(&console.public(), sent.offer.clone())?;
        let Reception::Missing(missing) = reception else {
            return Err("it is not taken".into());
        };
        let Some(file) = missing.first() else {
            break;
        };
        held.push(file.held);
        console.send_file(&home.store, &sent, file, 4000)?;
        if step % 2 == 0 {
            home.restart()?;
            assert!(matches!(home.store.commit(&item), Err(StoreError::Gone)));
            assert!(matches!(
                home.store.sink(&item, &file.digest),
                Err(StoreError::Gone)
            ));
        }
        assert!(home.store.saves()?.is_empty());
    }
    assert!(held.contains(&4000) && held.contains(&8000), "{held:?}");
    home.restart()?;
    console.send(&home.store, &sent)?;
    home.restart()?;
    assert_eq!(fetch(&home.store, &item)?.files, sent.files);
    assert!(matches!(
        home.store.receive(&console.public(), sent.offer.clone())?,
        Reception::AlreadyHere
    ));
    Ok(())
}

#[test]
fn a_save_given_up_leaves_nothing() -> TestResult {
    let home = Home::new()?;
    let console = Console::new("Salon")?;
    let sent = console.play(ProfileId::generate(), id("Quest"), None, "a save")?;
    let Reception::Missing(missing) = home.store.receive(&console.public(), sent.offer.clone())?
    else {
        return Err("it is not taken".into());
    };
    console.send_file(&home.store, &sent, &missing[0], 3)?;
    home.store.abandon(&sent.offer.item())?;
    home.store.abandon(&sent.offer.item())?;
    assert_eq!(fs::read_dir(home.data("data/incoming/saves"))?.count(), 0);
    Ok(())
}

#[test]
fn players_who_turn_out_to_be_one_bring_all_they_did_together() -> TestResult {
    let mut home = Home::new()?;
    let (one, other) = (Console::new("Salon")?, Console::new("Bureau")?);
    let (here, there, quest) = (ProfileId::generate(), ProfileId::generate(), id("Quest"));
    // The saves come before anything is known of the players.
    let first_save = one.play(here, quest, None, "here")?;
    one.send(&home.store, &first_save)?;
    other.send(&home.store, &other.play(there, quest, None, "there")?)?;
    assert!(home.store.players()?.is_empty());
    let looks = [first(look("Ana"))?, first(look("Ana B."))?];
    let player = |ids: &[ProfileId], look: &Shared<PlayerLook>| Player {
        ids: ids.iter().copied().collect(),
        look: look.clone(),
    };
    home.store.learn_players(vec![player(&[here], &looks[0])])?;
    home.store
        .learn_players(vec![player(&[there], &looks[1])])?;
    let marks = |player, console: &Console, seconds, favourite: bool| -> TestResult<Marks> {
        let time = PlayTime {
            seconds,
            last_played: Some(5),
        };
        Ok(Marks {
            player,
            game: quest,
            favourite: Some(first(favourite)?),
            plays: BTreeMap::from([(console.public(), time)]),
        })
    };
    home.store
        .learn_marks(vec![marks(here, &one, 100, false)?])?;
    home.store
        .learn_marks(vec![marks(there, &other, 30, true)?])?;
    assert_eq!(home.store.players()?.len(), 2);
    assert_eq!(home.store.marks()?.len(), 2);

    let renamed = next(&looks[0], look("Anna"))?;
    let joined = player(&[here, there], &renamed);
    home.store.learn_players(vec![joined.clone()])?;
    home.restart()?;
    let known = home.store.players()?;
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].ids, joined.ids);
    let expected = looks[0]
        .merged(&looks[1], |_, _| None)
        .merged(&renamed, |_, _| None);
    assert_eq!(known[0].look, expected);

    let marks = home.store.marks()?;
    assert_eq!(marks.len(), 1);
    assert!(
        marks[0]
            .favourite
            .as_ref()
            .is_some_and(|favourite| favourite.value)
    );
    let seconds: Vec<u64> = marks[0].plays.values().map(|time| time.seconds).collect();
    assert_eq!(seconds.iter().sum::<u64>(), 130);
    // Both saves wait for the choice, under either id.
    let heads = home.store.saves()?;
    assert_eq!(heads.len(), 2);
    assert_eq!(heads[0].key.player, heads[1].key.player);
    assert!(home.store.lacking(vec![first_save.head()?])?.is_empty());
    fetch(&home.store, &first_save.offer.item())?;
    let before = home.store.overview()?;
    home.store.learn_players(vec![joined])?;
    assert_eq!(home.store.overview()?, before);
    Ok(())
}

#[test]
fn what_is_shared_ends_the_same_in_any_order() -> TestResult {
    let console = Console::new("Salon")?;
    let (player, quest) = (ProfileId::generate(), id("Quest"));
    let base = first(false)?;
    let time = |seconds, last_played| PlayTime {
        seconds,
        last_played,
    };
    let marks = [
        (next(&base, true)?, time(10, Some(9))),
        (next(&base, false)?, time(30, Some(2))),
        (base, time(30, None)),
    ]
    .map(|(favourite, time)| Marks {
        player,
        game: quest,
        favourite: Some(favourite),
        plays: BTreeMap::from([(console.public(), time)]),
    });
    let layout = first(json!({"a": "b"}))?;
    let layouts = [
        next(&layout, json!({"a": "x"}))?,
        next(&layout, json!({"a": "y"}))?,
        layout,
    ]
    .map(|buttons| Layout {
        game: quest,
        buttons,
    });
    let mut ends = Vec::new();
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let mut home = Home::new()?;
        for index in order {
            home.store.learn_marks(vec![marks[index].clone()])?;
            home.store.learn_layouts(vec![layouts[index].clone()])?;
        }
        home.restart()?;
        ends.push((home.store.marks()?, home.store.layouts()?));
    }
    assert!(ends.iter().all(|end| *end == ends[0]));
    let (marks, layouts) = &ends[0];
    assert!(
        marks[0]
            .favourite
            .as_ref()
            .is_some_and(|favourite| favourite.value)
    );
    assert_eq!(marks[0].plays[&console.public()], time(30, Some(2)));
    assert_ne!(layouts[0].buttons.value, json!({"a": "b"}));
    Ok(())
}

#[test]
fn the_list_of_the_devices_goes_from_one_to_the_next() -> TestResult {
    let mut home = Home::new()?;
    let (one, other) = (Console::new("Salon")?, Console::new("Bureau")?);
    let mut list = DeviceList::new(one.public());
    let entry = |console: &Console| -> TestResult<Device> {
        Ok(Device {
            key: console.public(),
            transport: SecretKey::generate()?.public(),
            kind: DeviceKind::Console,
            name: console.name.clone(),
            version: 1,
        })
    };
    list.add(&one.key, &entry(&other)?)?;
    // Nobody is believed before the pairing.
    home.store.learn_devices(list.statements())?;
    assert_eq!(home.store.devices()?, Statements::default());
    home.store.pair_with(one.public())?;
    home.store.learn_devices(list.statements())?;
    home.restart()?;
    assert_eq!(home.store.devices()?, list.statements());

    let quest = game("Quest", &[("a.gba", b"a")])?;
    other.list(&home.store, 3, &[&quest])?;
    let wish = Wanted {
        key: game("Other", &[("b.gba", b"b")])?.game()?,
        by: other.public(),
    };
    home.store.learn_wanted(vec![wish.clone()])?;
    let before = home.store.overview()?;
    assert_eq!(before.games.get(&other.public()), Some(&3));
    list.remove(&one.key, &other.public())?;
    home.store.learn_devices(list.statements())?;
    for _ in 0..2 {
        let after = home.store.overview()?;
        assert_ne!(before.devices, after.devices);
        assert_eq!(after.games.get(&other.public()), None);
        assert!(home.store.wanted()?.is_empty());
        // One that has not heard of it passes on what it said.
        other.list(&home.store, 4, &[&quest])?;
        home.store.learn_wanted(vec![wish.clone()])?;
        home.restart()?;
    }
    assert_eq!(home.store.games(&other.public())?, None);
    Ok(())
}

#[test]
fn a_wanted_game_passes_through_and_leaves() -> TestResult {
    let mut home = Home::new()?;
    let (one, other) = (Console::new("Salon")?, Console::new("Bureau")?);
    let quest = game("Quest", &[("a.gba", &[1; 5000]), ("d/b.bin", &[2; 100])])?;
    let key = quest.game()?;
    one.list(&home.store, 1, &[&quest])?;
    // Nobody asked for it, and nobody sends it here.
    assert_eq!(one.send(&home.store, &quest)?, Reception::Refused);
    let wish = Wanted {
        key: key.clone(),
        by: other.public(),
    };
    home.store.learn_wanted(vec![wish.clone()])?;
    assert_eq!(home.store.wanted()?, std::slice::from_ref(&wish));
    let revision = home.revision()?;

    let Reception::Missing(missing) = home.store.receive(&one.public(), quest.offer.clone())?
    else {
        return Err("it is not taken".into());
    };
    let large = missing.iter().find(|file| file.size == 5000);
    one.send_file(&home.store, &quest, large.ok_or("no large file")?, 2000)?;
    home.restart()?;
    one.send(&home.store, &quest)?;
    home.restart()?;
    assert!(home.own_games()?.is_empty());
    assert_eq!(home.revision()?, revision);
    assert!(!home.store.keeps_game(&key)?);
    assert!(!home.store.remove_game(&key)?);

    let fetched = fetch(&home.store, &Item::Game(key.clone()))?;
    assert_eq!(fetched.files, quest.files);
    let (Offer::Game(sent), Offer::Game(got)) = (&quest.offer, &fetched.offer) else {
        return Err("not a game".into());
    };
    assert_eq!((&sent.record, &sent.contents), (&got.record, &got.contents));
    assert_eq!(sent.listed.save_format, got.listed.save_format);
    other.list(&home.store, 1, &[&quest])?;
    assert!(home.store.wanted()?.is_empty());
    assert_eq!(home.store.offer(&Item::Game(key.clone()))?, None);
    assert_eq!(fs::read_dir(home.data("data/games/gba"))?.count(), 0);
    // A request that is told again after that starts nothing.
    home.store.learn_wanted(vec![wish.clone()])?;
    assert!(home.store.wanted()?.is_empty());

    // Asked for, then sent by a player, it stays.
    let third = Console::new("Chambre")?;
    home.store.learn_wanted(vec![Wanted {
        by: third.public(),
        ..wish
    }])?;
    one.send(&home.store, &quest)?;
    assert!(home.own_games()?.is_empty());
    assert!(home.store.take_game(&one.public(), &key)?);
    assert_eq!(home.own_games()?.len(), 1);
    assert_eq!(one.send(&home.store, &quest)?, Reception::AlreadyHere);
    third.list(&home.store, 1, &[&quest])?;
    assert_eq!(home.own_games()?.len(), 1);
    assert!(home.store.keeps_game(&key)?);
    Ok(())
}

#[test]
fn a_game_sent_while_it_comes_to_pass_through_stays() -> TestResult {
    let home = Home::new()?;
    let (one, other) = (Console::new("Salon")?, Console::new("Bureau")?);
    let quest = game("Quest", &[("a.gba", b"a game")])?;
    let (key, item) = (quest.game()?, quest.offer.item());
    home.store.learn_wanted(vec![Wanted {
        key: key.clone(),
        by: other.public(),
    }])?;
    let Reception::Missing(missing) = home.store.receive(&one.public(), quest.offer.clone())?
    else {
        return Err("it is not taken".into());
    };
    one.send_file(&home.store, &quest, &missing[0], u64::MAX)?;
    assert!(home.store.take_game(&one.public(), &key)?);
    home.store.received(&item, &missing[0].digest)?;
    home.store.commit(&item)?;
    other.list(&home.store, 1, &[&quest])?;
    assert!(home.store.keeps_game(&key)?);
    Ok(())
}

#[test]
fn a_game_cut_and_no_longer_wanted_leaves_nothing() -> TestResult {
    let home = Home::new()?;
    let (one, other) = (Console::new("Salon")?, Console::new("Bureau")?);
    let quest = game("Quest", &[("a.gba", b"a game")])?;
    home.store.learn_wanted(vec![Wanted {
        key: quest.game()?,
        by: other.public(),
    }])?;
    let Reception::Missing(missing) = home.store.receive(&one.public(), quest.offer.clone())?
    else {
        return Err("it is not taken".into());
    };
    one.send_file(&home.store, &quest, &missing[0], 2)?;
    other.list(&home.store, 1, &[&quest])?;
    // The transfer goes on: it is given up by who carries it.
    home.store.abandon(&quest.offer.item())?;
    assert_eq!(fs::read_dir(home.data("data/incoming/games"))?.count(), 0);
    Ok(())
}

#[test]
fn a_game_moved_here_is_kept_only_while_every_byte_is_right() -> TestResult {
    let mut home = Home::new()?;
    let console = Console::new("Salon")?;
    let quest = game(
        "Quest",
        &[("a.gba", &[7; 200_000]), ("copy.gba", &[7; 200_000])],
    )?;
    let key = quest.game()?;
    console.list(&home.store, 1, &[&quest])?;
    assert!(home.store.take_game(&console.public(), &key)?);
    assert!(!home.store.keeps_game(&key)?);
    home.restart()?;
    let before = home.revision()?;
    let reception = console.send(&home.store, &quest)?;
    let Reception::Missing(missing) = reception else {
        return Err("it is not taken".into());
    };
    assert_eq!(missing.len(), 1, "a file that it has twice comes once");
    assert!(home.revision()? > before);
    assert!(home.store.keeps_game(&key)?);
    home.restart()?;
    assert!(home.store.keeps_game(&key)?);
    let listed = home.own_games()?;
    assert_eq!(
        (listed[0].size, listed[0].title.as_str()),
        (400_000, "Quest")
    );

    // One byte changes, neither the size nor the date.
    let path = home.data("data/games/gba/Quest/a.gba");
    let date = fs::metadata(&path)?.modified()?;
    let mut bytes = fs::read(&path)?;
    bytes[100_000] = 0;
    fs::write(&path, bytes)?;
    File::options()
        .write(true)
        .open(&path)?
        .set_modified(date)?;
    assert!(!home.store.keeps_game(&key)?);
    assert!(home.own_games()?.is_empty());
    assert_eq!(home.store.offer(&Item::Game(key.clone()))?, None);

    // Sent again, it is whole, and a console may delete it.
    assert!(home.store.take_game(&console.public(), &key)?);
    console.send(&home.store, &quest)?;
    assert!(home.store.keeps_game(&key)?);
    let revision = home.revision()?;
    assert!(home.store.remove_game(&key)?);
    assert!(!home.store.remove_game(&key)?);
    assert!(home.revision()? > revision);
    Ok(())
}

#[test]
fn the_revision_of_the_own_list_never_goes_back() -> TestResult {
    let mut home = Home::new()?;
    let console = Console::new("Salon")?;
    let old = home.revision()?;
    let backup = tempfile::tempdir()?;
    let games = (0..200)
        .map(|n| {
            game(
                &format!("Quest {n}"),
                &[("a.gba", n.to_string().as_bytes())],
            )
        })
        .collect::<TestResult<Vec<_>>>()?;
    let mut last = old;
    for sent in &games {
        assert!(home.store.take_game(&console.public(), &sent.game()?)?);
        console.send(&home.store, sent)?;
        let revision = home.revision()?;
        assert!(revision > last);
        last = revision;
    }
    assert_eq!(home.own_games()?.len(), games.len());
    home.restart()?;
    assert_eq!(home.revision()?, last);
    home.store.remove_game(&games[0].game()?)?;
    assert!(home.revision()? > last);
    last = home.revision()?;

    // Without home.db the number starts again, until a device tells the one that it has.
    let elsewhere = open(backup.path(), home.own)?;
    drop(std::mem::replace(&mut home.store, elsewhere));
    for name in ["home.db", "home.db-wal"] {
        let path = home.data("data").join(name);
        if path.exists() {
            fs::remove_file(path)?;
        }
    }
    home.restart()?;
    assert!(home.revision()? < last);
    let known = |revision| GameList {
        revision,
        games: Vec::new(),
    };
    home.store.learn_games(&home.own, known(last))?;
    assert!(home.revision()? > last);
    last = home.revision()?;
    home.store.learn_games(&home.own, known(u64::MAX))?;
    home.store.learn_games(&home.own, known(3))?;
    assert_eq!(home.revision()?, last);
    assert_eq!(home.own_games()?.len(), games.len() - 1);
    Ok(())
}

#[test]
fn the_games_of_the_named_directory_are_offered_and_stay() -> TestResult {
    let mut home = Home::new()?;
    fs::create_dir(home.data("named"))?;
    let mut rom = vec![0; 0x200];
    rom[0xb2] = 0x96;
    fs::write(home.data("named/Quest.gba"), &rom)?;
    fs::write(home.data("named/Quest.png"), SMALL_PNG)?;
    // Two looks far enough apart, whose digests stay for the one of the service.
    let early = shelf(home.directory.path())?;
    let (now, interrupt) = (Instant::now(), Interrupt::new());
    for later in [0, 90] {
        let now = now + Duration::from_secs(later);
        early.look_at(now, Duration::from_secs(60), &interrupt)?;
    }
    drop(early);
    home.restart()?;
    // Until it has looked, the service does not say that these games are gone.
    assert_eq!(home.store.games(&home.own)?, None);
    assert_eq!(home.store.overview()?.games, BTreeMap::new());
    assert!(home.store.look(&interrupt)?.is_some());
    let before = home.revision()?;
    home.restart()?;
    assert!(home.store.look(&interrupt)?.is_some());
    assert_eq!(home.revision()?, before);
    let listed = home.own_games()?;
    assert_eq!((listed.len(), listed[0].title.as_str()), (1, "Quest"));
    let key = listed[0].key.clone();
    assert_eq!(listed[0].cover, Some(Digest::of(SMALL_PNG)));
    for size in [CoverSize::Small, CoverSize::Full] {
        assert_eq!(home.store.cover(&key, size)?.as_deref(), Some(SMALL_PNG));
    }
    let fetched = fetch(&home.store, &Item::Game(key.clone()))?;
    assert_eq!(fetched.files["Quest.gba"], rom);
    assert!(!home.store.keeps_game(&key)?);
    assert!(!home.store.remove_game(&key)?);
    assert!(home.data("named/Quest.gba").exists());

    // Moved here too, it is told once, and only that copy counts.
    let console = Console::new("Salon")?;
    assert!(home.store.take_game(&console.public(), &key)?);
    console.send(&home.store, &fetched)?;
    assert_eq!(home.own_games()?.len(), 1);
    assert!(home.store.keeps_game(&key)?);
    assert!(home.store.remove_game(&key)?);
    assert_eq!(home.own_games()?.len(), 1);
    Ok(())
}

const SMALL_PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40\x08\x06\0\0\0\0\0\0\0\
                     \0\0\0\0IDAT\0\0\0\0";

#[test]
fn small_covers_are_asked_for_once_and_stay_with_a_moved_game() -> TestResult {
    let mut home = Home::new()?;
    let (one, other) = (Console::new("Salon")?, Console::new("Bureau")?);
    let small = [PNG, b"small"].concat();
    let large = [PNG, &vec![0; SMALL]].concat();
    let quest = game("Quest", &[("a.gba", b"a")])?.with_cover(&small)?;
    let plain = game("Plain", &[("b.gba", b"b")])?;
    let wrong = game("Wrong", &[("c.gba", b"c")])?.with_cover(&large)?;
    one.list(&home.store, 1, &[&quest, &plain, &wrong])?;
    let (key, too_large) = (quest.game()?, wrong.game()?);
    let lacking = home.store.lacking_covers(&one.public())?;
    assert_eq!(lacking, [key.clone(), too_large.clone()]);
    let learn = |home: &Home, key: &GameKey, image: &[u8]| {
        home.store
            .learn_cover(key, CoverSize::Small, image.to_vec())
    };
    assert!(matches!(
        learn(&home, &key, b"another"),
        Err(StoreError::Damaged)
    ));
    assert!(learn(&home, &too_large, &large).is_err());
    learn(&home, &key, &small)?;
    assert!(home.store.lacking_covers(&one.public())?.is_empty());
    let cover = |home: &Home| home.store.cover(&key, CoverSize::Small);
    assert_eq!(cover(&home)?, Some(small.clone()));

    // The console moves the game here, then no longer has it.
    assert!(home.store.take_game(&one.public(), &key)?);
    one.send(&home.store, &quest)?;
    assert_eq!(home.own_games()?[0].cover, Some(Digest::of(&small)));
    let full = [PNG, b"full"].concat();
    home.store
        .learn_cover(&key, CoverSize::Full, full.clone())?;
    one.list(&home.store, 2, &[])?;
    home.restart()?;
    assert_eq!(cover(&home)?, Some(small));
    assert_eq!(home.store.cover(&key, CoverSize::Full)?, Some(full.clone()));
    let gone = home.store.learn_cover(&too_large, CoverSize::Full, full);
    assert!(matches!(gone, Err(StoreError::Gone)));

    home.store.remove_game(&key)?;
    assert_eq!(cover(&home)?, None);
    assert_eq!(fs::read_dir(home.data("data/covers"))?.count(), 0);
    assert_eq!(home.store.lacking_covers(&other.public())?, []);
    Ok(())
}

#[test]
fn hostile_offers_change_nothing() -> TestResult {
    let home = Home::new()?;
    let console = Console::new("Salon")?;
    let from = console.public();
    let (player, quest) = (ProfileId::generate(), id("Quest"));

    // A record of other files, and a game that has not the version it says.
    let mut lying = console.play(player, quest, None, "one")?;
    if let Offer::Save(offer) = &mut lying.offer {
        offer.contents = contents(&files(&[("save", b"two")]))?;
    }
    assert_eq!(home.store.receive(&from, lying.offer)?, Reception::Refused);
    let mut lying = game("Quest", &[("a.gba", b"a")])?;
    if let Offer::Game(offer) = &mut lying.offer {
        offer.listed.key.version = Digest::of(b"another");
    }
    let key = lying.game()?;
    assert!(home.store.take_game(&from, &key)?);
    assert_eq!(home.store.receive(&from, lying.offer)?, Reception::Refused);

    // More bytes than were said, or others.
    let honest_game = game("Honest", &[("a.gba", b"right")])?;
    assert!(home.store.take_game(&from, &honest_game.game()?)?);
    for sent in [
        console.play(player, quest, None, "right")?,
        honest_game.clone(),
    ] {
        let item = sent.offer.item();
        for wrong in [&b"wrong"[..], b"right and much more"] {
            let Reception::Missing(missing) = home.store.receive(&from, sent.offer.clone())? else {
                return Err("it is not taken".into());
            };
            let file = missing
                .iter()
                .find(|file| file.size == 5)
                .ok_or("no file")?;
            assert_eq!(file.held, 0);
            home.store.sink(&item, &file.digest)?.write_all(wrong)?;
            assert!(matches!(
                home.store.received(&item, &file.digest),
                Err(StoreError::Damaged)
            ));
            assert!(home.store.commit(&item).is_err());
            assert!(matches!(
                home.store.sink(&item, &file.digest),
                Err(StoreError::Gone)
            ));
        }
    }

    // Paths that lead out do not even become an offer, and names of the service are refused.
    for path in ["../a", "/etc/passwd", "a/../../b"] {
        assert!(contents(&files(&[(path, b"a")])).is_err());
    }
    let ours = game("Ours", &[("hearth.json", b"{}")])?;
    assert!(home.store.take_game(&from, &ours.game()?)?);
    assert_eq!(home.store.receive(&from, ours.offer)?, Reception::Refused);
    let mut outside = game("Outside", &[("a.gba", b"a")])?;
    if let Offer::Game(offer) = &mut outside.offer {
        offer.listed.system = "../..".to_owned();
    }
    assert!(home.store.take_game(&from, &outside.game()?)?);
    assert_eq!(
        home.store.receive(&from, outside.offer)?,
        Reception::Refused
    );

    let mut huge = game("Huge", &[("a.gba", b"a")])?;
    if let Offer::Game(offer) = &mut huge.offer {
        offer.listed.size = u64::MAX;
    }
    console.list(&home.store, 1, &[&huge])?;
    assert!(!home.store.take_game(&from, &huge.game()?)?);

    assert!(home.store.saves()?.is_empty() && home.own_games()?.is_empty());
    Ok(())
}

#[test]
fn lists_without_end_leave_room_for_the_others() -> TestResult {
    let home = Home::new()?;
    let console = Console::new("Salon")?;
    let quest = game("Quest", &[("a.gba", b"a")])?;
    console.list(&home.store, 1, &[&quest])?;
    let Offer::Game(offer) = &quest.offer else {
        return Err("not a game".into());
    };
    let games = (0..40_000_u32).map(|n| {
        let mut listed = offer.listed.clone();
        listed.key.version = Digest::of(&n.to_le_bytes());
        listed
    });
    let list = GameList {
        revision: 2,
        games: games.collect(),
    };
    home.store.learn_games(&console.public(), list)?;
    let kept = home.store.games(&console.public())?.ok_or("no list")?;
    assert_eq!((kept.revision, kept.games.len()), (1, 1));

    let wanted = |n: u32| Wanted {
        key: GameKey {
            game: id("Quest"),
            version: Digest::of(&n.to_le_bytes()),
        },
        by: console.public(),
    };
    home.store
        .learn_wanted((0..100_000).map(wanted).collect())?;
    let layout = Layout {
        game: id("Quest"),
        buttons: first(json!("a".repeat(100_000)))?,
    };
    home.store.learn_layouts(vec![layout])?;
    assert!(home.store.layouts()?.is_empty());
    let answer = serde_json::to_vec(&home.store.wanted()?)?;
    assert!(answer.len() < hearth_peer::ANSWER_LIMIT);
    let ids = (0..1000)
        .map(|_| ProfileId::generate())
        .collect::<BTreeSet<_>>();
    home.store.learn_players(vec![Player {
        ids,
        look: first(look("Everybody"))?,
    }])?;
    assert!(home.store.players()?.is_empty());
    Ok(())
}

#[test]
fn what_is_here_changes_when_there_is_no_room_for_more() -> TestResult {
    let home = Home::new()?;
    let console = Console::new("Salon")?;
    let player = ProfileId::generate();
    let marks = |n: u32, seconds| Marks {
        player,
        game: id(&n.to_string()),
        favourite: None,
        plays: BTreeMap::from([(
            console.public(),
            PlayTime {
                seconds,
                last_played: None,
            },
        )]),
    };
    let learn = |games: std::ops::Range<u32>, seconds| {
        home.store
            .learn_marks(games.map(|n| marks(n, seconds)).collect())
    };
    learn(0..80_000, 1)?;
    let full = home.store.marks()?.len();
    assert!(full < 80_000, "{full}");
    learn(0..80_000, 2)?;
    let known = home.store.marks()?;
    assert_eq!(known.len(), full);
    let is_later = |marks: &Marks| marks.plays.values().all(|time| time.seconds == 2);
    assert!(known.iter().all(is_later));
    assert!(serde_json::to_vec(&known)?.len() < hearth_peer::ANSWER_LIMIT);
    Ok(())
}

#[test]
fn an_idle_reception_gives_up_its_place() -> TestResult {
    let home = Home::new()?;
    let console = Console::new("Salon")?;
    let most = crate::disk::room(home.directory.path())? / 3 * 2;
    let of_size = |title: &str| -> TestResult<Sent> {
        let mut sent = game(title, &[("a.gba", title.as_bytes())])?;
        let Offer::Game(offer) = &mut sent.offer else {
            return Err("not a game".into());
        };
        let entry = Entry::File {
            digest: Digest::of(title.as_bytes()),
            size: most,
            is_executable: false,
            meaning: None,
        };
        offer.contents = Contents::try_from(BTreeMap::from([("a.gba".to_owned(), entry)]))?;
        offer.listed.key.version = offer.contents.digest();
        Ok(sent)
    };
    let (one, two) = (of_size("One")?, of_size("Two")?);
    for sent in [&one, &two] {
        assert!(home.store.take_game(&console.public(), &sent.game()?)?);
    }
    let receive = |sent: &Sent| home.store.receive(&console.public(), sent.offer.clone());
    assert!(matches!(receive(&one)?, Reception::Missing(_)));
    assert_eq!(receive(&two)?, Reception::NoRoom);
    let long_ago = Instant::now().checked_sub(2 * IDLE).ok_or("just started")?;
    for reserved in lock(&home.store.receiving).values_mut() {
        reserved.used = long_ago;
    }
    assert!(matches!(receive(&two)?, Reception::Missing(_)));
    assert!(matches!(
        home.store.commit(&one.offer.item()),
        Err(StoreError::Gone)
    ));
    Ok(())
}

#[test]
fn devices_that_speak_at_once_lose_nothing() -> TestResult {
    let home = Home::new()?;
    let consoles = (0..4)
        .map(|n| Console::new(&n.to_string()))
        .collect::<TestResult<Vec<_>>>()?;
    let run = |number: usize, console: &Console| -> TestResult {
        let player = ProfileId::generate();
        let mut before = None;
        for round in 0..15 {
            let quest = id(&(round % 3).to_string());
            let sent = console.play(player, quest, None, &format!("{number} {round}"))?;
            console.send(&home.store, &sent)?;
            fetch(&home.store, &sent.offer.item())?;
            let shared = game(
                &format!("{number} {round}"),
                &[("a", b"shared"), ("b", &[number as u8, round])],
            )?;
            assert!(home.store.take_game(&console.public(), &shared.game()?)?);
            console.send(&home.store, &shared)?;
            console.list(&home.store, u64::from(round) + 1, &[&shared])?;
            assert!(home.store.keeps_game(&shared.game()?)?);
            let revision = home.revision()?;
            assert!(before.is_none_or(|before| before <= revision));
            before = Some(revision);
        }
        Ok(())
    };
    let run = &run;
    thread::scope(|scope| {
        let threads: Vec<_> = consoles
            .iter()
            .enumerate()
            .map(|(number, console)| {
                scope.spawn(move || run(number, console).map_err(|error| error.to_string()))
            })
            .collect();
        threads
            .into_iter()
            .try_for_each(|thread| thread.join().map_err(|_| "a panic".to_owned())?)
    })?;
    assert_eq!(home.store.saves()?.len(), 60);
    assert_eq!(home.own_games()?.len(), 60);
    assert!(lock(&home.store.receiving).is_empty());
    Ok(())
}

/// A home that played for years: what a console asks each time that it meets the service must
/// not make it wait.
#[test]
fn a_thousand_saves_are_told_of_at_once() -> TestResult {
    let mut home = Home::new()?;
    let console = Console::new("Salon")?;
    let players = [ProfileId::generate(), ProfileId::generate()];
    let mut heads = Vec::new();
    for n in 0..1000 {
        let mut sent = console.play(players[n % 2], id(&n.to_string()), None, &n.to_string())?;
        if let Offer::Save(offer) = &mut sent.offer {
            // As many exchanges before it.
            for _ in 0..200 {
                let ancestor = Revision::from_all([])?.id;
                offer.record.revision.ancestors.insert(ancestor);
            }
        }
        console.send(&home.store, &sent)?;
        heads.push(sent.head()?);
        heads.push(
            console
                .play(players[n % 2], id(&n.to_string()), Some(&sent), "on")?
                .head()?,
        );
    }
    home.restart()?;
    let limit = Duration::from_secs(2);
    let start = Instant::now();
    let overview = home.store.overview()?;
    let first = start.elapsed();
    let start = Instant::now();
    assert_eq!(home.store.overview()?, overview);
    let again = start.elapsed();
    let start = Instant::now();
    assert_eq!(home.store.saves()?.len(), 1000);
    let saves = start.elapsed();
    let start = Instant::now();
    assert_eq!(home.store.lacking(heads)?.len(), 1000);
    let lacking = start.elapsed();
    println!("overview {first:?}, again {again:?}, saves {saves:?}, lacking {lacking:?}");
    assert!(first < limit && again < limit && saves < limit && lacking < limit);
    Ok(())
}
