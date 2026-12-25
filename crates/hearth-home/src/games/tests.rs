use std::io::{Read, Write as _};
use std::os::unix::fs::{MetadataExt as _, symlink};
use std::time::Duration;

use hearth_id::GameId;
use hearth_save::{Entry, Meaning};

use super::*;

type TestResult<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nart";

fn file(bytes: &[u8]) -> Entry {
    Entry::File {
        digest: Digest::of(bytes),
        size: bytes.len() as u64,
        is_executable: false,
        meaning: None,
    }
}

fn directory() -> Entry {
    Entry::Directory { is_opaque: false }
}

/// The offer of a game that holds `entries`, in directories that need not be named.
fn offer(title: &str, entries: &[(&str, Entry)]) -> TestResult<Offer> {
    let mut tree = BTreeMap::new();
    for (path, entry) in entries {
        for (end, _) in path.match_indices('/') {
            tree.insert(path[..end].to_owned(), directory());
        }
        tree.insert((*path).to_owned(), entry.clone());
    }
    Ok(Offer {
        game: Description::new(
            GameId::from_digest([7; 32]),
            title.to_owned(),
            "pc".to_owned(),
        ),
        contents: Contents::try_from(tree)?,
        additions: Map::new(),
    })
}

fn accepted(answer: Answer) -> TestResult<Box<Transfer>> {
    match answer {
        Answer::Accepted(transfer) => Ok(transfer),
        answer => Err(format!("not accepted: {answer:?}").into()),
    }
}

/// Sends what `transfer` lacks, of files whose bytes are `files`.
fn send(transfer: &Transfer, files: &[(&str, &[u8])]) -> TestResult {
    for missing in transfer.missing() {
        let (_, bytes) = files
            .iter()
            .find(|(_, bytes)| Digest::of(bytes) == missing.digest)
            .ok_or("an unknown file")?;
        let rest = &bytes[usize::try_from(missing.offset)?..];
        write(transfer, &missing.digest, missing.offset, rest)?;
        transfer.received(&missing.digest)?;
    }
    Ok(())
}

fn write(transfer: &Transfer, digest: &Digest, offset: u64, bytes: &[u8]) -> Result<()> {
    Ok(transfer.sink(digest, offset)?.write_all(bytes)?)
}

fn missing(transfer: &Transfer) -> BTreeSet<Digest> {
    transfer.missing().iter().map(|file| file.digest).collect()
}

/// Puts a game of these files in the store, and gives its key.
fn keep(games: &Games, title: &str, files: &[(&str, &[u8])]) -> TestResult<GameKey> {
    let entries: Vec<_> = files
        .iter()
        .map(|(path, bytes)| (*path, file(bytes)))
        .collect();
    let offer = offer(title, &entries)?;
    let transfer = accepted(games.offer(&offer, Purpose::Kept)?)?;
    send(&transfer, files)?;
    assert_eq!(transfer.commit()?, Commit::Stored);
    Ok(offer.key())
}

fn read(games: &Games, key: &GameKey, path: &str, offset: u64) -> TestResult<Vec<u8>> {
    let mut bytes = Vec::new();
    games.read(key, path, offset)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn keys(games: &Games) -> TestResult<Vec<GameKey>> {
    Ok(games.list()?.games.iter().map(Game::key).collect())
}

fn is_empty(directory: &Path) -> io::Result<bool> {
    Ok(fs::read_dir(directory)?.next().is_none())
}

/// Changes a byte of a file, not its size nor its date.
fn rot(path: &Path) -> TestResult {
    let date = fs::metadata(path)?.modified()?;
    let mut bytes = fs::read(path)?;
    *bytes.last_mut().ok_or("an empty file")? ^= 1;
    fs::write(path, bytes)?;
    fs::File::options()
        .write(true)
        .open(path)?
        .set_modified(date)?;
    Ok(())
}

/// A directory beside this program: that of temporary files may be in memory.
fn on_disk() -> TestResult<tempfile::TempDir> {
    let program = std::env::current_exe()?;
    Ok(tempfile::tempdir_in(
        program.parent().ok_or("no directory")?,
    )?)
}

/// Bytes that this thread read from a disk, not from the memory.
fn read_from_disk() -> TestResult<u64> {
    let counts = fs::read_to_string("/proc/thread-self/io")?;
    let read = counts
        .lines()
        .find_map(|line| line.strip_prefix("read_bytes: "));
    Ok(read.ok_or("no count")?.parse()?)
}

#[test]
fn a_file_is_on_the_disk_once_received_and_verified_from_there() -> TestResult {
    let data = on_disk()?;
    let games = Games::open(data.path())?;
    let bytes = vec![7; 4 << 20];
    let size = bytes.len() as u64;
    let quest = offer("Quest", &[("a.bin", file(&bytes))])?;
    let key = quest.key();
    let transfer = accepted(games.offer(&quest, Purpose::Kept)?)?;
    send(&transfer, &[("a.bin", &bytes)])?;

    // Only what is written leaves the memory.
    let staging = data.path().join("incoming/games").join(incoming_name(&key));
    let received = fs::File::open(staging.join("a.bin"))?;
    rustix::fs::fadvise(&received, 0, None, rustix::fs::Advice::DontNeed)?;
    let before = read_from_disk()?;
    Digest::of_reader(received)?;
    assert!(read_from_disk()? - before >= size);

    assert_eq!(transfer.commit()?, Commit::Stored);
    let before = read_from_disk()?;
    assert!(games.verify(&key)?);
    assert!(read_from_disk()? - before >= size);
    Ok(())
}

#[test]
fn a_game_is_laid_down_as_it_came() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let empty_list = games.list()?;
    let files: [(&str, &[u8]); 3] = [
        ("content/Quest.exe", b"program"),
        ("content/data/level 1.bin", b"level"),
        ("content/empty.txt", b""),
    ];
    let link = Entry::Link {
        target: "/etc".to_owned(),
    };
    let mut entries: Vec<_> = files.iter().map(|(path, b)| (*path, file(b))).collect();
    entries.extend([
        ("content/link", link),
        ("content/deleted", Entry::Hidden),
        ("content/saves", directory()),
    ]);
    let mut offer = offer("Quest: The Beginning", &entries)?;
    offer
        .additions
        .insert("patches".to_owned(), "a patch".into());
    let key = offer.key();
    let transfer = accepted(games.offer(&offer, Purpose::Kept)?)?;
    let expected = BTreeSet::from([Digest::of(b"program"), Digest::of(b"level")]);
    assert_eq!(missing(&transfer), expected);
    send(&transfer, &files)?;
    assert_eq!(games.list()?, empty_list);
    assert_eq!(transfer.commit()?, Commit::Stored);
    assert!(matches!(transfer.commit(), Err(Error::Ended)));

    let root = data.path().join("games/pc/Quest The Beginning");
    for (path, bytes) in files {
        assert_eq!(fs::read(root.join(path))?, bytes);
        assert_eq!(read(&games, &key, path, 0)?, bytes);
    }
    assert_eq!(read(&games, &key, "content/Quest.exe", 3)?, b"gram");
    assert!(root.join("content/saves").is_dir());
    for path in ["content/link", "content/deleted"] {
        assert!(fs::symlink_metadata(root.join(path)).is_err(), "{path}");
        assert!(matches!(games.read(&key, path, 0), Err(Error::NoSuchFile)));
    }
    assert!(is_empty(&data.path().join("incoming/games"))?);

    drop(transfer);
    assert!(matches!(
        games.set_cover(&key, b"<svg/>"),
        Err(Error::Cover)
    ));
    games.set_cover(&key, PNG)?;
    games.set_cover(&key, b"\xff\xd8\xffanother")?;
    let list = games.list()?;
    assert_ne!(list.revision, empty_list.revision);
    let [game] = &list.games[..] else {
        return Err("not one game".into());
    };
    assert_eq!((game.key(), game.size), (key, 12));
    assert!(!game.is_passing && game.added > 0);
    assert_eq!(game.cover, Some(Digest::of(PNG)));
    drop(games);

    let games = Games::open(data.path())?;
    assert_eq!(games.list()?, list);
    assert_eq!(games.contents(&key)?, (offer.contents, offer.additions));
    assert_eq!(games.cover(&key)?.as_deref(), Some(PNG));
    assert!(games.verify(&key)?);
    Ok(())
}

#[test]
fn a_file_goes_on_from_where_it_was_cut() -> TestResult {
    let data = tempfile::tempdir()?;
    let bytes: Vec<u8> = (0..200_000_u32).map(|n| (n % 251) as u8).collect();
    let offer = offer("Quest", &[("a.bin", file(&bytes))])?;
    let games = Games::open(data.path())?;
    let transfer = accepted(games.offer(&offer, Purpose::Kept)?)?;
    let digest = Digest::of(&bytes);
    write(&transfer, &digest, 0, &bytes[..70_000])?;
    write(&transfer, &digest, 70_000, &bytes[70_000..100_000])?;
    assert!(matches!(
        transfer.sink(&digest, 100_001),
        Err(Error::Offset(100_000))
    ));
    assert!(matches!(
        transfer.sink(&Digest::of(b"b"), 0),
        Err(Error::NoSuchFile)
    ));
    assert!(matches!(
        transfer.received(&digest),
        Err(Error::Offset(100_000))
    ));
    let lacking = [Missing {
        digest,
        offset: 100_000,
        size: 200_000,
    }];
    assert_eq!(transfer.missing(), lacking);
    assert_eq!(transfer.commit()?, Commit::Missing(lacking.to_vec()));
    drop((transfer, games));

    let games = Games::open(data.path())?;
    let transfer = accepted(games.offer(&offer, Purpose::Kept)?)?;
    assert_eq!(transfer.missing(), lacking);
    write(&transfer, &digest, 100_000, &bytes[100_000..])?;
    transfer.received(&digest)?;
    assert_eq!(transfer.commit()?, Commit::Stored);
    assert_eq!(read(&games, &offer.key(), "a.bin", 0)?, bytes);
    Ok(())
}

#[test]
fn a_file_with_a_wrong_digest_is_sent_again() -> TestResult {
    let data = tempfile::tempdir()?;
    let offer = offer("Quest", &[("a.bin", file(b"right"))])?;
    let digest = Digest::of(b"right");
    let games = Games::open(data.path())?;
    let transfer = accepted(games.offer(&offer, Purpose::Kept)?)?;
    for wrong in [&b"wrong"[..], b"right and more"] {
        write(&transfer, &digest, 0, wrong)?;
        assert!(matches!(
            transfer.received(&digest),
            Err(Error::WrongDigest)
        ));
        assert_eq!(transfer.missing()[0].offset, 0);
    }
    write(&transfer, &digest, 0, b"wr")?;
    drop((transfer, games));

    // The start came before a stop, so only the whole file can tell.
    let games = Games::open(data.path())?;
    let transfer = accepted(games.offer(&offer, Purpose::Kept)?)?;
    write(&transfer, &digest, 2, b"ght")?;
    let lacking = Missing {
        digest,
        offset: 0,
        size: 5,
    };
    assert_eq!(transfer.commit()?, Commit::Missing(vec![lacking]));
    assert!(games.list()?.games.is_empty());
    send(&transfer, &[("a.bin", b"right")])?;
    assert_eq!(transfer.commit()?, Commit::Stored);
    Ok(())
}

#[test]
fn a_file_that_a_game_has_twice_comes_once() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let entries = ["a.bin", "d/b.bin", "d/c.bin"].map(|path| (path, file(b"same")));
    let offer = offer("Quest", &entries)?;
    let transfer = accepted(games.offer(&offer, Purpose::Kept)?)?;
    assert_eq!(transfer.missing().len(), 1);
    send(&transfer, &[("", b"same")])?;
    assert_eq!(transfer.commit()?, Commit::Stored);
    for (path, _) in entries {
        assert_eq!(read(&games, &offer.key(), path, 0)?, b"same");
    }
    assert!(games.verify(&offer.key())?);
    Ok(())
}

#[test]
fn a_name_that_is_another_on_this_disk_is_not_written_over() -> TestResult {
    let data = tempfile::tempdir()?;
    let quest = offer("Quest", &[("a.bin", file(b"a"))])?;
    let games = Games::open(data.path())?;
    let transfer = accepted(games.offer(&quest, Purpose::Kept)?)?;
    let staging = data.path().join("incoming/games");
    let there = staging.join(incoming_name(&quest.key())).join("a.bin");
    fs::write(&there, b"b")?;
    assert!(matches!(
        transfer.sink(&Digest::of(b"a"), 0),
        Err(Error::Io(_))
    ));
    assert_eq!(fs::read(there)?, b"b");
    Ok(())
}

#[test]
fn several_threads_send_the_files_of_a_game() -> TestResult {
    let data = tempfile::tempdir()?;
    let names: Vec<String> = (0..8).map(|n| format!("d/{n}.bin")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), n.as_bytes())).collect();
    let entries: Vec<_> = files.iter().map(|(path, b)| (*path, file(b))).collect();
    let offer = offer("Quest", &entries)?;
    let games = Games::open(data.path())?;
    let transfer = accepted(games.offer(&offer, Purpose::Kept)?)?;
    let received = std::thread::scope(|scope| {
        let senders: Vec<_> = files
            .iter()
            .map(|(_, bytes)| {
                let transfer = &transfer;
                scope.spawn(move || {
                    let digest = Digest::of(bytes);
                    write(transfer, &digest, 0, bytes)?;
                    transfer.received(&digest)
                })
            })
            .collect();
        senders
            .into_iter()
            .all(|sender| matches!(sender.join(), Ok(Ok(()))))
    });
    assert!(received);
    assert_eq!(transfer.commit()?, Commit::Stored);
    Ok(())
}

#[test]
fn one_console_at_a_time_sends_a_version() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let quest = offer("Quest", &[("a.bin", file(b"a"))])?;
    let transfer = accepted(games.offer(&quest, Purpose::Kept)?)?;
    assert!(matches!(
        games.offer(&quest, Purpose::Kept)?,
        Answer::UnderWay
    ));
    let newer = offer("Quest", &[("a.bin", file(b"b"))])?;
    accepted(games.offer(&newer, Purpose::Kept)?)?;
    drop(transfer);
    games.discard(&quest.key())?;
    accepted(games.offer(&quest, Purpose::Kept)?)?;
    Ok(())
}

#[test]
fn versions_of_a_game_stand_side_by_side_and_share_their_files() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let first = keep(&games, "Quest", &[("big.bin", b"big"), ("v.txt", b"1")])?;
    let update = offer(
        "quest",
        &[("v.txt", file(b"2")), ("d/big.bin", file(b"big"))],
    )?;
    let transfer = accepted(games.offer(&update, Purpose::Kept)?)?;
    assert_eq!(missing(&transfer), BTreeSet::from([Digest::of(b"2")]));
    send(&transfer, &[("v.txt", b"2")])?;
    assert_eq!(transfer.commit()?, Commit::Stored);

    let at = |path: &str| data.path().join("games/pc").join(path);
    let inode = |path: &str| fs::metadata(at(path)).map(|found| found.ino());
    assert_eq!(inode("Quest/big.bin")?, inode("quest (2)/d/big.bin")?);
    assert_eq!(games.list()?.games.len(), 2);
    games.remove(&first)?;
    assert_eq!(keys(&games)?, [update.key()]);
    assert_eq!(read(&games, &update.key(), "d/big.bin", 0)?, b"big");

    // The files alone make a version, whatever is said of them.
    let mut added = update.clone();
    added
        .additions
        .insert("patches".to_owned(), "a patch".into());
    assert_eq!(added.key().version, update.contents.digest());
    drop(transfer);
    assert!(matches!(
        games.offer(&added, Purpose::Kept)?,
        Answer::AlreadyHere
    ));
    assert_eq!(games.contents(&update.key())?.1, added.additions);
    Ok(())
}

#[test]
fn a_damaged_file_of_another_version_is_received_instead() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    keep(&games, "Quest", &[("big.bin", b"big"), ("v.txt", b"1")])?;
    let old = data.path().join("games/pc/Quest/big.bin");
    rot(&old)?;
    let rotten = fs::read(&old)?;
    let update = offer("Quest", &[("big.bin", file(b"big"))])?;
    let transfer = accepted(games.offer(&update, Purpose::Kept)?)?;
    assert!(transfer.missing().is_empty());
    assert!(matches!(transfer.commit()?, Commit::Missing(_)));
    drop(transfer);
    // Offered again, it is not linked again.
    let transfer = accepted(games.offer(&update, Purpose::Kept)?)?;
    assert_eq!(transfer.missing().len(), 1);
    send(&transfer, &[("big.bin", b"big")])?;
    assert_eq!(transfer.commit()?, Commit::Stored);
    assert_eq!(read(&games, &update.key(), "big.bin", 0)?, b"big");
    assert_eq!(fs::read(old)?, rotten);
    Ok(())
}

#[test]
fn what_no_disk_should_get_is_refused() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let refusal = |offer: &Offer| match games.offer(offer, Purpose::Kept)? {
        Answer::Refused(refusal) => TestResult::Ok(Some(refusal)),
        _ => Ok(None),
    };
    let one = |path: &str| offer("Quest", &[(path, file(b"a"))]);
    for path in ["hearth.json", "Hearth.PNG", "hearth.jpg", "hearth.new"] {
        assert_eq!(
            refusal(&one(path)?)?,
            Some(Refusal::Ours(path.to_owned())),
            "{path}"
        );
    }
    assert_eq!(refusal(&one("content/hearth.json")?)?, None);
    for (first, second) in [("d/A.bin", "D/a.bin"), ("a", "A/b"), ("É", "é")] {
        let twins = offer("Quest", &[(first, file(b"1")), (second, file(b"2"))])?;
        assert!(
            matches!(refusal(&twins)?, Some(Refusal::Twice(_))),
            "{first}"
        );
    }
    let apart = offer("Quest", &[("D/a", file(b"1")), ("d/b", file(b"2"))])?;
    assert_eq!(refusal(&apart)?, None);

    let Entry::File { digest, size, .. } = file(b"a") else {
        return Err("not a file".into());
    };
    let meant = Entry::File {
        digest,
        size,
        is_executable: false,
        meaning: Some(Meaning {
            name: "a".to_owned(),
            digest,
        }),
    };
    let meant = offer("Quest", &[("a", meant)])?;
    assert_eq!(refusal(&meant)?, Some(Refusal::Meaning("a".to_owned())));
    let empty = offer("Quest", &[("a", directory())])?;
    assert_eq!(refusal(&empty)?, Some(Refusal::Empty));

    let good = one("a")?;
    for title in ["", " ", "a\nb", &"a".repeat(201)] {
        let mut offer = good.clone();
        offer.game.title = title.to_owned();
        assert_eq!(refusal(&offer)?, Some(Refusal::Title), "{title:?}");
    }
    for system in ["", "..", "a/b", "PC"] {
        let mut offer = good.clone();
        offer.game.system = system.to_owned();
        assert_eq!(refusal(&offer)?, Some(Refusal::System), "{system:?}");
    }
    let Entry::File { digest, .. } = file(b"a") else {
        return Err("not a file".into());
    };
    let longer = Entry::File {
        digest,
        size: 2,
        is_executable: false,
        meaning: None,
    };
    let two = offer("Quest", &[("a", file(b"a")), ("b", longer)])?;
    assert_eq!(refusal(&two)?, Some(Refusal::TwoSizes(digest)));
    assert!(is_empty(&data.path().join("games"))?);
    Ok(())
}

#[test]
fn nothing_is_reached_through_a_link() -> TestResult {
    let data = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    fs::write(outside.path().join("a.bin"), b"a")?;
    let quest = offer("Quest", &[("d/a.bin", file(b"a"))])?;
    let games = Games::open(data.path())?;

    // A transfer, its directory replaced meanwhile and then before it goes on.
    let staging = data
        .path()
        .join("incoming/games")
        .join(incoming_name(&quest.key()));
    let transfer = accepted(games.offer(&quest, Purpose::Kept)?)?;
    fs::remove_dir(staging.join("d"))?;
    symlink(outside.path(), staging.join("d"))?;
    fs::remove_file(outside.path().join("a.bin"))?;
    assert!(transfer.sink(&Digest::of(b"a"), 0).is_err());
    assert!(is_empty(outside.path())?);
    drop(transfer);
    let transfer = accepted(games.offer(&quest, Purpose::Kept)?)?;
    send(&transfer, &[("d/a.bin", b"a")])?;
    assert_eq!(transfer.commit()?, Commit::Stored);
    assert!(is_empty(outside.path())?);
    drop(transfer);

    // A game in the store.
    let stored = data.path().join("games/pc/Quest/d");
    fs::rename(&stored, outside.path().join("d"))?;
    symlink(outside.path().join("d"), &stored)?;
    assert!(games.read(&quest.key(), "d/a.bin", 0).is_err());
    assert!(games.list()?.games.is_empty());

    // The directory of a system.
    let mut other = quest;
    other.game.system = "gba".to_owned();
    symlink(outside.path(), data.path().join("games/gba"))?;
    let transfer = accepted(games.offer(&other, Purpose::Kept)?)?;
    send(&transfer, &[("d/a.bin", b"a")])?;
    assert!(transfer.commit().is_err());
    assert_eq!(fs::read_dir(outside.path())?.count(), 1);
    Ok(())
}

#[test]
fn a_game_that_does_not_fit_is_refused() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let of_size = |title: &str, size: u64| {
        let entry = Entry::File {
            digest: Digest::of(title.as_bytes()),
            size,
            is_executable: false,
            meaning: None,
        };
        offer(title, &[("a.bin", entry)])
    };
    let incoming = data.path().join("incoming/games");
    let huge = of_size("Huge", u64::MAX)?;
    assert!(matches!(
        games.offer(&huge, Purpose::Kept)?,
        Answer::NoRoom { .. }
    ));
    assert!(is_empty(&incoming)?);

    // Two that fit apart and not together: the first counts while it is under way.
    let most = disk::room(data.path())? / 3 * 2;
    let first = accepted(games.offer(&of_size("First", most)?, Purpose::Kept)?)?;
    write(&first, &Digest::of(b"First"), 0, b"some")?;
    let second = of_size("Second", most)?;
    let Answer::NoRoom { needed, room } = games.offer(&second, Purpose::Kept)? else {
        return Err("more than fits was accepted".into());
    };
    assert!(needed >= most && room < needed);
    drop(first);
    accepted(games.offer(&second, Purpose::Kept)?)?;
    Ok(())
}

#[test]
fn what_transfers_need_follows_what_came() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let quest = offer("Quest", &[("a.bin", file(b"right")), ("b.bin", file(b"b"))])?;
    let transfer = accepted(games.offer(&quest, Purpose::Kept)?)?;
    let block = games.0.block;
    let owed = || {
        let state = games.state();
        let claimed = state.claims.get(&quest.key());
        claimed.map(|claimed| claimed.owed.bytes(block))
    };
    assert_eq!(owed(), Some(2 * block));
    let digest = Digest::of(b"right");
    write(&transfer, &digest, 0, b"wr")?;
    assert_eq!(owed(), Some(2 * block - 2));
    write(&transfer, &digest, 2, b"ong")?;
    assert!(transfer.received(&digest).is_err());
    assert_eq!(owed(), Some(2 * block));
    send(&transfer, &[("a.bin", b"right"), ("b.bin", b"b")])?;
    assert_eq!(owed(), Some(0));
    drop(transfer);
    assert_eq!(owed(), None);
    Ok(())
}

#[test]
fn the_oldest_leftovers_make_room_first() {
    let leftover = |age: u64, taken: u64| Leftover {
        since: UNIX_EPOCH + Duration::from_secs(age),
        key: GameKey {
            id: GameId::from_digest([7; 32]),
            version: Digest::of(b""),
        },
        path: PathBuf::from(age.to_string()),
        taken,
    };
    let all = [leftover(3, 10), leftover(1, 10), leftover(2, 10)];
    let given = give_up(all.to_vec(), 15);
    assert_eq!(given, Some(vec![leftover(1, 10), leftover(2, 10)]));
    assert_eq!(give_up(all.to_vec(), 31), None);
}

#[test]
fn a_changed_game_is_left_alone_until_its_digests_are_right() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let key = keep(&games, "Quest", &[("a.bin", b"a"), ("b.bin", b"b")])?;
    drop(games);
    let path = data.path().join("games/pc/Quest/a.bin");

    // The date alone, as in a copy.
    let touched = fs::File::options().write(true).open(&path)?;
    touched.set_modified(UNIX_EPOCH + Duration::from_secs(1))?;
    let games = Games::open(data.path())?;
    assert!(keys(&games)?.is_empty());
    games.check_doubtful();
    assert_eq!(keys(&games)?, [key]);
    drop(games);
    let games = Games::open(data.path())?;
    assert_eq!(keys(&games)?, [key]);

    // The bytes, while the service runs.
    fs::write(&path, b"x")?;
    assert!(matches!(games.read(&key, "a.bin", 0), Err(Error::Changed)));
    assert!(keys(&games)?.is_empty());
    games.check_doubtful();
    assert!(keys(&games)?.is_empty());

    // It can come again, beside the changed one.
    keep(&games, "Quest", &[("a.bin", b"a"), ("b.bin", b"b")])?;
    assert!(data.path().join("games/pc/Quest (2)").is_dir());
    drop(games);

    // Both right again: one is offered.
    fs::write(&path, b"a")?;
    let games = Games::open(data.path())?;
    games.check_doubtful();
    assert_eq!(keys(&games)?, [key]);
    fs::remove_file(data.path().join("games/pc/Quest (2)/b.bin"))?;
    let games = Games::open(data.path())?;
    assert_eq!(keys(&games)?, [key]);
    assert!(path.exists());
    Ok(())
}

#[test]
fn a_game_whose_dates_changed_is_checked_when_it_is_offered() -> TestResult {
    let data = tempfile::tempdir()?;
    let files: [(&str, &[u8]); 1] = [("a.bin", b"a")];
    let quest = offer("Quest", &[("a.bin", file(b"a"))])?;
    let games = Games::open(data.path())?;
    let key = keep(&games, "Quest", &files)?;
    let path = data.path().join("games/pc/Quest/a.bin");
    let touch = |seconds| -> TestResult {
        let file = fs::File::options().write(true).open(&path)?;
        Ok(file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))?)
    };

    // While the service runs, then after a start.
    touch(1)?;
    assert!(matches!(
        games.offer(&quest, Purpose::Kept)?,
        Answer::AlreadyHere
    ));
    touch(2)?;
    let games = Games::open(data.path())?;
    assert!(keys(&games)?.is_empty());
    assert!(matches!(
        games.offer(&quest, Purpose::Kept)?,
        Answer::AlreadyHere
    ));
    assert_eq!(keys(&games)?, [key]);
    assert!(!data.path().join("games/pc/Quest (2)").exists());

    // Other bytes: it is received.
    fs::write(&path, b"x")?;
    keep(&games, "Quest", &files)?;
    assert!(data.path().join("games/pc/Quest (2)").is_dir());
    Ok(())
}

#[test]
fn every_copy_of_a_game_is_removed_offered_or_not() -> TestResult {
    let data = tempfile::tempdir()?;
    let pc = data.path().join("games/pc");
    let files: [(&str, &[u8]); 1] = [("a.bin", b"a")];
    let games = Games::open(data.path())?;
    let key = keep(&games, "Quest", &files)?;

    // One changed beside a good one, then both good.
    fs::write(pc.join("Quest/a.bin"), b"x")?;
    keep(&games, "Quest", &files)?;
    games.remove(&key)?;
    assert!(is_empty(&pc)?);
    keep(&games, "Quest", &files)?;
    fs::write(pc.join("Quest/a.bin"), b"x")?;
    keep(&games, "Quest", &files)?;
    fs::write(pc.join("Quest/a.bin"), b"a")?;
    games.check_doubtful();
    games.remove(&key)?;
    assert!(is_empty(&pc)?);

    // The only one, damaged.
    keep(&games, "Quest", &files)?;
    rot(&pc.join("Quest/a.bin"))?;
    assert!(!games.verify(&key)?);
    assert!(!games.keeps(&key) && games.holds(&key));
    games.remove(&key)?;
    assert!(!games.holds(&key));
    assert!(is_empty(&pc)?);
    assert!(keys(&Games::open(data.path())?)?.is_empty());
    Ok(())
}

#[test]
fn a_file_that_lost_its_digest_never_arrives_whole() -> TestResult {
    let data = tempfile::tempdir()?;
    let bytes = vec![1; 150_000];
    let games = Games::open(data.path())?;
    let key = keep(&games, "Quest", &[("a.bin", &bytes)])?;
    rot(&data.path().join("games/pc/Quest/a.bin"))?;
    let mut arrived = Vec::new();
    let mut file = games.read(&key, "a.bin", 0)?;
    assert!(file.read_to_end(&mut arrived).is_err());
    assert!(arrived.len() < bytes.len());
    assert!(file.read(&mut [0; 8]).is_err());
    assert!(keys(&games)?.is_empty());

    // Neither its size nor its date tells, so its record does.
    let games = Games::open(data.path())?;
    assert!(keys(&games)?.is_empty());
    games.check_doubtful();
    assert!(keys(&games)?.is_empty());
    rot(&data.path().join("games/pc/Quest/a.bin"))?;
    games.check_doubtful();
    assert_eq!(keys(&games)?, [key]);
    rot(&data.path().join("games/pc/Quest/a.bin"))?;
    assert!(!games.verify(&key)?);
    assert!(matches!(games.verify(&key), Err(Error::NotHere)));
    Ok(())
}

#[test]
fn a_passing_game_stays_once_a_player_sends_it() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let files: [(&str, &[u8]); 1] = [("a.bin", b"a")];
    let mut quest = offer("Quest", &[("a.bin", file(b"a"))])?;
    let key = quest.key();
    let pass = |quest: &Offer| -> TestResult {
        let transfer = accepted(games.offer(quest, Purpose::Passing)?)?;
        send(&transfer, &files)?;
        assert_eq!(transfer.commit()?, Commit::Stored);
        Ok(())
    };
    pass(&quest)?;
    assert!(games.list()?.games[0].is_passing);
    assert!(games.forget_passing(&key)?);
    assert!(!games.forget_passing(&key)?);
    assert!(games.list()?.games.is_empty());

    pass(&quest)?;
    let before = games.list()?.revision;
    quest.game.title = "Quest Remade".to_owned();
    assert!(matches!(
        games.offer(&quest, Purpose::Kept)?,
        Answer::AlreadyHere
    ));
    assert_ne!(games.list()?.revision, before);
    games.set_cover(&key, PNG)?;
    assert!(matches!(
        games.offer(&quest, Purpose::Passing)?,
        Answer::AlreadyHere
    ));
    assert!(!games.forget_passing(&key)?);
    let games = Games::open(data.path())?;
    let list = games.list()?;
    assert!(!list.games[0].is_passing);
    assert_eq!(list.games[0].description.title, "Quest Remade");
    assert_eq!(games.cover(&key)?.as_deref(), Some(PNG));
    assert!(data.path().join("games/pc/Quest").is_dir());
    Ok(())
}

#[test]
fn a_game_sent_to_stay_while_it_passes_stays() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let quest = offer("Quest", &[("a.bin", file(b"a"))])?;
    let transfer = accepted(games.offer(&quest, Purpose::Passing)?)?;
    for purpose in [Purpose::Kept, Purpose::Passing] {
        assert!(matches!(games.offer(&quest, purpose)?, Answer::UnderWay));
    }
    send(&transfer, &[("a.bin", b"a")])?;
    assert_eq!(transfer.commit()?, Commit::Stored);
    // The transfer is not dropped yet, and does not hold the game any more.
    assert!(matches!(
        games.offer(&quest, Purpose::Passing)?,
        Answer::AlreadyHere
    ));
    assert!(!games.forget_passing(&quest.key())?);
    let games = Games::open(data.path())?;
    assert!(games.keeps(&quest.key()));
    Ok(())
}

#[test]
fn a_lost_cover_is_replaced_once_the_game_is_offered() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let key = keep(&games, "Quest", &[("a.bin", b"a")])?;
    let quest = offer("Quest", &[("a.bin", file(b"a"))])?;
    let cover = data.path().join("games/pc/Quest/hearth.png");
    let damage: [&dyn Fn() -> TestResult; 2] = [&|| rot(&cover), &|| Ok(fs::remove_file(&cover)?)];
    for damage in damage {
        games.set_cover(&key, PNG)?;
        damage()?;
        assert_eq!(games.cover(&key)?, None);
        assert!(matches!(
            games.offer(&quest, Purpose::Kept)?,
            Answer::AlreadyHere
        ));
        assert_eq!(games.list()?.games[0].cover, None);
        games.set_cover(&key, PNG)?;
        assert_eq!(games.list()?.games[0].cover, Some(Digest::of(PNG)));
        assert_eq!(games.cover(&key)?.as_deref(), Some(PNG));
    }
    Ok(())
}

#[test]
fn a_request_withdrawn_takes_what_came_with_it() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let quest = offer("Quest", &[("a.bin", file(b"abc"))])?;
    let key = quest.key();
    let transfer = accepted(games.offer(&quest, Purpose::Passing)?)?;
    write(&transfer, &Digest::of(b"abc"), 0, b"a")?;
    assert!(!games.forget_passing(&key)?);
    drop(transfer);
    assert!(games.forget_passing(&key)?);
    assert!(is_empty(&data.path().join("incoming/games"))?);

    // A player who sent it first makes it stay, whoever goes on.
    drop(accepted(games.offer(&quest, Purpose::Kept)?)?);
    let transfer = accepted(games.offer(&quest, Purpose::Passing)?)?;
    send(&transfer, &[("a.bin", b"abc")])?;
    assert_eq!(transfer.commit()?, Commit::Stored);
    assert!(!games.list()?.games[0].is_passing);
    Ok(())
}

#[test]
fn a_transfer_cut_at_any_step_goes_on_or_leaves_nothing() -> TestResult {
    let data = tempfile::tempdir()?;
    let files: [(&str, &[u8]); 2] = [("a.bin", b"first"), ("d/b.bin", b"second")];
    let entries = files.map(|(path, bytes)| (path, file(bytes)));
    let quest = offer("Quest", &entries)?;
    let key = quest.key();
    let incoming = data.path().join("incoming/games");
    let staging = incoming.join(incoming_name(&key));

    // Step 1: no record, or one half written.
    fs::create_dir_all(staging.join("d"))?;
    fs::write(staging.join(tree::NEW), b"{")?;
    drop(Games::open(data.path())?);
    assert!(is_empty(&incoming)?);

    // Step 3: one file there, the other cut, and bytes that never reached the disk.
    let games = Games::open(data.path())?;
    let transfer = accepted(games.offer(&quest, Purpose::Kept)?)?;
    write(&transfer, &Digest::of(b"first"), 0, b"first")?;
    transfer.received(&Digest::of(b"first"))?;
    write(&transfer, &Digest::of(b"second"), 0, b"sec")?;
    drop((transfer, games));
    fs::write(staging.join("a.bin"), [0; 5])?;
    let games = Games::open(data.path())?;
    let transfer = accepted(games.offer(&quest, Purpose::Kept)?)?;
    assert_eq!(transfer.missing().len(), 1);
    send(&transfer, &files)?;
    let Commit::Missing(missing) = transfer.commit()? else {
        return Err("a file of zeros was accepted".into());
    };
    assert_eq!(missing[0].digest, Digest::of(b"first"));
    send(&transfer, &files)?;
    assert_eq!(transfer.commit()?, Commit::Stored);
    drop((transfer, games));

    // Step 5: the record has its dates, and the directory is not in place yet.
    let root = data.path().join("games/pc/Quest");
    fs::rename(&root, &staging)?;
    fs::write(staging.join(tree::NEW), b"{")?;
    let games = Games::open(data.path())?;
    assert!(games.list()?.games.is_empty());
    let transfer = accepted(games.offer(&quest, Purpose::Kept)?)?;
    assert!(transfer.missing().is_empty());
    assert_eq!(transfer.commit()?, Commit::Stored);
    drop((transfer, games));

    // Step 6: in place, and nobody was told.
    let games = Games::open(data.path())?;
    assert!(matches!(
        games.offer(&quest, Purpose::Kept)?,
        Answer::AlreadyHere
    ));
    assert_eq!(keys(&games)?, [key]);
    assert!(!root.join(tree::NEW).exists());
    Ok(())
}

#[test]
fn a_removal_cut_short_ends_at_the_next_start() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let files: [(&str, &[u8]); 2] = [("a.bin", b"a"), ("d/b.bin", b"b")];
    let key = keep(&games, "Quest", &files)?;
    games.remove(&key)?;
    assert!(matches!(games.remove(&key), Err(Error::NotHere)));
    assert!(is_empty(&data.path().join("games/pc"))?);

    // Whole but out of its place: gone all the same.
    keep(&games, "Quest", &files)?;
    let incoming = data.path().join("incoming/games");
    let removed = incoming.join(format!("{}{REMOVED}", incoming_name(&key)));
    fs::rename(data.path().join("games/pc/Quest"), &removed)?;
    let games = Games::open(data.path())?;
    assert!(keys(&games)?.is_empty());
    assert!(is_empty(&incoming)?);
    Ok(())
}

#[test]
fn a_record_cut_short_leaves_the_old_one() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let key = keep(&games, "Quest", &[("a.bin", b"a")])?;
    let list = games.list()?;
    let root = data.path().join("games/pc/Quest");
    fs::write(root.join("hearth.png"), PNG)?;
    fs::write(root.join(tree::NEW), b"{")?;
    let games = Games::open(data.path())?;
    assert_eq!(games.list()?, list);
    assert_eq!(games.cover(&key)?, None);

    fs::write(root.join(RECORD), b"{}")?;
    let games = Games::open(data.path())?;
    assert!(games.list()?.games.is_empty());
    assert!(root.join("a.bin").exists());
    Ok(())
}

#[test]
fn what_the_service_does_not_know_is_passed_on() -> TestResult {
    let data = tempfile::tempdir()?;
    let games = Games::open(data.path())?;
    let mut quest = offer("Quest", &[("a.bin", file(b"a"))])?;
    let sent = serde_json::json!({
        "id": quest.game.id,
        "title": "Quest",
        "system": "a-later-one",
        "entry": "a.bin",
        "version": { "text": "1.2" },
    });
    quest.game = serde_json::from_value(sent.clone())?;
    let transfer = accepted(games.offer(&quest, Purpose::Kept)?)?;
    send(&transfer, &[("a.bin", b"a")])?;
    transfer.commit()?;
    let games = Games::open(data.path())?;
    let described = &games.list()?.games[0].description;
    assert_eq!(serde_json::to_value(described)?, sent);
    Ok(())
}
