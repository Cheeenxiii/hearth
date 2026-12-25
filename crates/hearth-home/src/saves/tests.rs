use std::io::{Read as _, Write as _};
use std::thread;
use std::time::SystemTime;

use hearth_save::{Entry, Made, Meaning, SessionId};
use tempfile::TempDir;

use super::*;
use crate::database;

type TestResult<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const DAY: i64 = 86_400;
/// 2027-01-04, a Monday.
const MONDAY: i64 = 20_822;

/// A save as a console has it.
#[derive(Clone)]
struct Sent {
    record: Record,
    files: BTreeMap<String, Vec<u8>>,
}

impl Sent {
    fn contents(&self) -> TestResult<Contents> {
        contents(&self.files)
    }

    fn digests(&self) -> Vec<Digest> {
        self.files.values().map(|bytes| Digest::of(bytes)).collect()
    }
}

fn contents(files: &BTreeMap<String, Vec<u8>>) -> TestResult<Contents> {
    let entries: BTreeMap<String, Entry> = files
        .iter()
        .map(|(path, bytes)| {
            let file = Entry::File {
                digest: Digest::of(bytes),
                size: bytes.len() as u64,
                is_executable: false,
                meaning: None,
            };
            (path.clone(), file)
        })
        .collect();
    Ok(Contents::try_from(entries)?)
}

fn files(files: &[(&str, &str)]) -> BTreeMap<String, Vec<u8>> {
    files
        .iter()
        .map(|(path, text)| ((*path).to_owned(), text.as_bytes().to_vec()))
        .collect()
}

fn made(console: &str, day: i64) -> io::Result<Made> {
    Ok(Made {
        session: SessionId::generate()?,
        console: console.to_owned(),
        console_name: console.to_owned(),
        written: (MONDAY + day) * DAY,
        play_time: 0,
        unknown: serde_json::Map::new(),
    })
}

/// A save of a session of its own that comes from no other.
fn first(console: &str, text: &str) -> TestResult<Sent> {
    let files = files(&[("save", text)]);
    let digest = contents(&files)?.digest();
    let record = Record::first(digest, None, made(console, 0)?)?;
    Ok(Sent { record, files })
}

/// What `console` made of `save` in a new session.
fn next(save: &Sent, console: &str, day: i64, text: &str) -> TestResult<Sent> {
    let files = files(&[("save", text)]);
    let digest = contents(&files)?.digest();
    let record = save.record.next(digest, None, made(console, day)?)?;
    Ok(Sent { record, files })
}

fn chosen(save: &Sent, others: &[&Sent], console: &str) -> TestResult<Sent> {
    let others: Vec<&Record> = others.iter().map(|other| &other.record).collect();
    Ok(Sent {
        record: save.record.chosen_over(&others, made(console, 0)?)?,
        files: save.files.clone(),
    })
}

fn open(data: &Path, earlier_limit: u64) -> TestResult<Saves> {
    Ok(Saves::open(data, Database::open(data)?, earlier_limit)?)
}

struct Home {
    directory: TempDir,
    saves: Saves,
    player: BTreeSet<ProfileId>,
    game: GameId,
}

impl Home {
    fn new() -> TestResult<Self> {
        Self::with_limit(EARLIER_LIMIT)
    }

    fn with_limit(limit: u64) -> TestResult<Self> {
        let directory = tempfile::tempdir()?;
        let saves = open(directory.path(), limit)?;
        Ok(Self {
            directory,
            saves,
            player: BTreeSet::from([ProfileId::generate()]),
            game: GameId::from_digest([7; 32]),
        })
    }

    fn reopened(self) -> TestResult<Self> {
        let Self {
            directory,
            saves,
            player,
            game,
        } = self;
        drop(saves);
        let saves = open(directory.path(), EARLIER_LIMIT)?;
        Ok(Self {
            directory,
            saves,
            player,
            game,
        })
    }

    fn offer(&self, save: &Sent) -> TestResult<Answer> {
        let bytes = save.record.to_bytes()?;
        let contents = match save.record.content {
            Some(_) => Some(save.contents()?),
            None => None,
        };
        Ok(self
            .saves
            .offer(&self.player, self.game, "Quest", &bytes, contents)?)
    }

    fn arrival(&self, save: &Sent) -> TestResult<Arrival> {
        match self.offer(save)? {
            Answer::Wanted(arrival) => Ok(*arrival),
            answer => Err(format!("not wanted: {}", name(&answer)).into()),
        }
    }

    /// Offers a save, and sends what is missing.
    fn send(&self, save: &Sent) -> TestResult<Outcome> {
        let arrival = match self.offer(save)? {
            Answer::Wanted(arrival) => arrival,
            Answer::AlreadyHere => return Ok(Outcome::AlreadyHere),
            Answer::Older => return Ok(Outcome::Older),
            Answer::Refused(refusal) => return Ok(Outcome::Refused(refusal)),
            Answer::NoRoom => return Err("no room".into()),
        };
        send_missing(&arrival, save)?;
        Ok(arrival.commit()?)
    }

    fn profile(&self) -> TestResult<&ProfileId> {
        Ok(self.player.first().ok_or("no profile")?)
    }

    fn current(&self) -> TestResult<Vec<Kept>> {
        Ok(self.saves.current(self.profile()?, &self.game)?)
    }

    fn earlier(&self) -> TestResult<Vec<Kept>> {
        Ok(self.saves.earlier(self.profile()?, &self.game)?)
    }

    /// What the file `save` of each one holds.
    fn texts(&self, saves: &[Kept]) -> TestResult<Vec<String>> {
        saves.iter().map(|save| text(&self.saves, save)).collect()
    }

    fn current_texts(&self) -> TestResult<BTreeSet<String>> {
        Ok(self.texts(&self.current()?)?.into_iter().collect())
    }

    fn earlier_texts(&self) -> TestResult<Vec<String>> {
        self.texts(&self.earlier()?)
    }

    fn stored(&self) -> TestResult<BTreeSet<String>> {
        stored(self.directory.path())
    }
}

fn name(answer: &Answer) -> &'static str {
    match answer {
        Answer::AlreadyHere => "already here",
        Answer::Older => "older",
        Answer::Wanted(_) => "wanted",
        Answer::NoRoom => "no room",
        Answer::Refused(_) => "refused",
    }
}

fn write(arrival: &Arrival, digest: &Digest, offset: u64, bytes: &[u8]) -> Result<()> {
    Ok(arrival.sink(digest, offset)?.write_all(bytes)?)
}

fn send_missing(arrival: &Arrival, save: &Sent) -> TestResult {
    for missing in arrival.missing() {
        let bytes = save
            .files
            .values()
            .find(|bytes| Digest::of(bytes) == missing.digest)
            .ok_or("a file of another save")?;
        let from = usize::try_from(missing.received)?;
        write(arrival, &missing.digest, missing.received, &bytes[from..])?;
        arrival.received(&missing.digest)?;
    }
    Ok(())
}

fn read(saves: &Saves, digest: &Digest) -> TestResult<Vec<u8>> {
    let mut file = saves.open_file(digest)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn text(saves: &Saves, save: &Kept) -> TestResult<String> {
    let contents = saves.contents(save.id)?.ok_or("no contents")?;
    let mut texts = Vec::new();
    for (digest, _) in contents.files() {
        texts.push(String::from_utf8(read(saves, &digest)?)?);
    }
    texts.sort_unstable();
    Ok(texts.join("+"))
}

/// The names of the files stored in the data directory.
fn stored(data: &Path) -> TestResult<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for directory in fs::read_dir(data.join("files"))? {
        for entry in fs::read_dir(directory?.path())? {
            let name = entry?.file_name();
            names.insert(name.to_str().ok_or("not text")?.to_owned());
        }
    }
    Ok(names)
}

fn names(saves: &[&Sent]) -> BTreeSet<String> {
    let digests = saves.iter().flat_map(|save| save.digests());
    digests.map(|digest| digest.to_string()).collect()
}

fn set(texts: &[&str]) -> BTreeSet<String> {
    texts.iter().map(|text| (*text).to_owned()).collect()
}

/// What a disk holds after a cut: a copy of the data directory, its files as they are.
fn image(data: &Path) -> TestResult<TempDir> {
    let copy = tempfile::tempdir()?;
    copy_directory(data, copy.path())?;
    Ok(copy)
}

fn copy_directory(from: &Path, to: &Path) -> TestResult {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            fs::create_dir_all(&to)?;
            copy_directory(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

/// Opens what a cut left, and gives the current saves after checking that every save is
/// whole and that nothing else is stored.
fn after_cut(home: &Home, data: &Path) -> TestResult<BTreeSet<String>> {
    let saves = open(data, EARLIER_LIMIT)?;
    let profile = home.profile()?;
    let current = saves.current(profile, &home.game)?;
    let earlier = saves.earlier(profile, &home.game)?;
    let mut named = BTreeSet::new();
    for save in current.iter().chain(&earlier) {
        assert!(!save.is_damaged);
        let contents = saves.contents(save.id)?.ok_or("no contents")?;
        for (digest, _) in contents.files() {
            read(&saves, &digest)?;
            named.insert(digest.to_string());
        }
    }
    assert_eq!(stored(data)?, named);
    current.iter().map(|save| text(&saves, save)).collect()
}

#[test]
fn a_save_is_kept_whole_with_what_is_not_known() -> TestResult {
    let home = Home::new()?;
    let mut save = first("a", "one")?;
    save.files = files(&[
        ("save", "one"),
        ("copy", "one"),
        ("empty", ""),
        ("b", "two"),
    ]);
    save.record.content = Some(save.contents()?.digest());
    let mut value: serde_json::Value = serde_json::from_slice(&save.record.to_bytes()?)?;
    value["later"] = "kept".into();
    value["made"]["later"] = "kept too".into();
    let bytes = serde_json::to_vec_pretty(&value)?;

    let answer = home.saves.offer(
        &home.player,
        home.game,
        "Quest",
        &bytes,
        Some(save.contents()?),
    )?;
    let Answer::Wanted(arrival) = answer else {
        return Err("not wanted".into());
    };
    assert_eq!(arrival.missing().len(), 2, "an empty file is not sent");
    assert_eq!(arrival.commit()?, Outcome::Incomplete);
    send_missing(&arrival, &save)?;
    assert_eq!(arrival.commit()?, Outcome::Kept);
    drop(arrival);

    let home = home.reopened()?;
    let current = home.current()?;
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].bytes, bytes);
    assert_eq!(home.saves.contents(current[0].id)?, Some(save.contents()?));
    assert_eq!(home.stored()?, names(&[&save]));
    let all = home.saves.all_current()?;
    assert_eq!(all.len(), 1);
    assert_eq!((&all[0].profiles, all[0].game), (&home.player, home.game));
    assert_eq!(all[0].saves[0].bytes, bytes);
    Ok(())
}

#[test]
fn a_newer_save_takes_the_place_of_the_one_it_comes_from() -> TestResult {
    let home = Home::new()?;
    let one = first("a", "one")?;
    let two = next(&one, "a", 1, "two")?;
    assert_eq!(home.send(&one)?, Outcome::Kept);
    assert_eq!(home.send(&two)?, Outcome::Kept);
    assert_eq!(home.current_texts()?, set(&["two"]));
    assert_eq!(home.earlier_texts()?, ["one"]);
    for _ in 0..2 {
        assert_eq!(home.send(&two)?, Outcome::AlreadyHere);
        assert_eq!(home.send(&one)?, Outcome::Older);
    }
    assert_eq!(home.earlier_texts()?, ["one"]);
    Ok(())
}

#[test]
fn a_commit_asked_again_changes_nothing() -> TestResult {
    let home = Home::new()?;
    let one = first("a", "one")?;
    let arrival = home.arrival(&one)?;
    send_missing(&arrival, &one)?;
    assert_eq!(arrival.commit()?, Outcome::Kept);
    assert_eq!(arrival.commit()?, Outcome::AlreadyHere);
    let two = next(&one, "a", 0, "two")?;
    assert_eq!(home.send(&two)?, Outcome::Kept);
    assert_eq!(arrival.commit()?, Outcome::Older);
    drop(arrival);
    assert_eq!(home.current_texts()?, set(&["two"]));
    assert_eq!(home.stored()?, names(&[&one, &two]));
    Ok(())
}

#[test]
fn saves_apart_wait_until_a_choice() -> TestResult {
    let home = Home::new()?;
    let start = first("a", "start")?;
    let here = next(&start, "a", 0, "here")?;
    let there = next(&start, "b", 0, "there")?;
    for save in [&start, &here, &there] {
        assert_eq!(home.send(save)?, Outcome::Kept);
    }
    assert_eq!(home.current_texts()?, set(&["here", "there"]));

    // The content chosen is here, so its record is all that comes.
    let choice = chosen(&there, &[&here], "a")?;
    assert_eq!(home.send(&choice)?, Outcome::AlreadyHere);
    let current = home.current()?;
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].record, choice.record);
    assert_eq!(home.earlier_texts()?, ["start", "here"]);
    for old in [&here, &there] {
        assert_ne!(home.send(old)?, Outcome::Kept);
    }
    assert_eq!(home.current()?.len(), 1);
    Ok(())
}

#[test]
fn a_choice_among_three_settles_them_all() -> TestResult {
    let home = Home::new()?;
    let saves = ["a", "b", "c"].map(|console| first(console, console));
    let [a, b, c] = saves;
    let (a, b, c) = (a?, b?, c?);
    for save in [&a, &b, &c] {
        assert_eq!(home.send(save)?, Outcome::Kept);
    }
    assert_eq!(home.current()?.len(), 3);
    // One console knew two of them only.
    let two = next(&chosen(&a, &[&b], "a")?, "a", 1, "a on")?;
    assert_eq!(home.send(&two)?, Outcome::Kept);
    assert_eq!(home.current_texts()?, set(&["a on", "c"]));
    let all = next(&chosen(&c, &[&two], "b")?, "b", 2, "c on")?;
    assert_eq!(home.send(&all)?, Outcome::Kept);
    assert_eq!(home.current_texts()?, set(&["c on"]));
    // Not "a": it was played on from on its console, and three later sessions are here.
    assert_eq!(home.earlier_texts()?, ["b", "c", "a on"]);
    Ok(())
}

#[test]
fn a_deletion_leaves_the_earlier_saves() -> TestResult {
    let home = Home::new()?;
    let one = first("a", "one")?;
    home.send(&one)?;
    let deletion = Sent {
        record: Record::deleted(&[&one.record], made("a", 0)?)?,
        files: BTreeMap::new(),
    };
    assert_eq!(home.send(&deletion)?, Outcome::Kept);
    assert_eq!(home.send(&deletion)?, Outcome::AlreadyHere);
    assert_eq!(home.send(&one)?, Outcome::Older);
    let current = home.current()?;
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].record.content, None);
    assert_eq!(
        home.saves.contents(current[0].id)?,
        Some(Contents::default())
    );
    assert_eq!(home.earlier_texts()?, ["one"]);

    let back = chosen(&one, &[&deletion], "a")?;
    assert_eq!(home.send(&back)?, Outcome::Kept);
    assert_eq!(home.current_texts()?, set(&["one"]));
    assert_eq!(home.earlier_texts()?, ["one"], "without the deletion");
    assert_eq!(home.send(&deletion)?, Outcome::Older);
    Ok(())
}

#[test]
fn a_deletion_ends_the_same_whatever_came_first() -> TestResult {
    let deleted = first("a", "deleted")?;
    let beside = first("b", "beside")?;
    let deletion = Sent {
        record: Record::deleted(&[&deleted.record], made("a", 0)?)?,
        files: BTreeMap::new(),
    };
    for order in [
        [&deleted, &beside, &deletion],
        [&deleted, &deletion, &beside],
        [&beside, &deleted, &deletion],
        [&beside, &deletion, &deleted],
        [&deletion, &deleted, &beside],
        [&deletion, &beside, &deleted],
    ] {
        let home = Home::new()?;
        for save in order.into_iter().chain([&deleted, &deletion]) {
            home.send(save)?;
        }
        assert_eq!(home.current_texts()?, set(&["beside"]));
        let home = home.reopened()?;
        assert_eq!(home.current_texts()?, set(&["beside"]));
    }
    Ok(())
}

#[test]
fn a_save_put_aside_is_held_though_the_choice_itself_never_came() -> TestResult {
    let home = Home::new()?;
    let (one, other) = (first("a", "one")?, first("a", "other")?);
    home.send(&one)?;
    home.send(&other)?;
    let mut last = next(&chosen(&one, &[&other], "a")?, "a", 0, "played on")?;
    home.send(&last)?;
    for session in 0..5 {
        last = next(&last, "a", 0, &format!("session {session}"))?;
        home.send(&last)?;
    }
    assert!(home.earlier_texts()?.contains(&"other".to_owned()));
    home.send(&next(&last, "a", 0, "session 5")?)?;
    assert!(!home.earlier_texts()?.contains(&"other".to_owned()));
    Ok(())
}

#[test]
fn what_makes_no_sense_is_refused() -> TestResult {
    let home = Home::new()?;
    let one = first("a", "one")?;
    home.send(&one)?;
    let refused = |save: &Sent| -> TestResult<Refusal> {
        match home.offer(save)? {
            Answer::Refused(refusal) => Ok(refusal),
            answer => Err(name(&answer).into()),
        }
    };

    let mut reused = first("a", "other")?;
    reused.record.revision = one.record.revision.clone();
    assert_eq!(refused(&reused)?, Refusal::ReusedRevision);
    // Also that of an earlier one.
    home.send(&next(&one, "a", 0, "two")?)?;
    assert_eq!(refused(&reused)?, Refusal::ReusedRevision);

    let mut other = first("a", "three")?;
    other.files = files(&[("save", "four")]);
    assert_eq!(refused(&other)?, Refusal::OtherContents);
    let mut own = first("a", "three")?;
    let id = own.record.revision.id;
    own.record.revision.ancestors.insert(id);
    assert_eq!(refused(&own)?, Refusal::OwnAncestor);

    let nobody = home
        .saves
        .offer(&BTreeSet::new(), home.game, "Quest", b"", None)?;
    assert!(matches!(nobody, Answer::Refused(Refusal::NoPlayer)));
    let record = home
        .saves
        .offer(&home.player, home.game, "Quest", b"{}", None)?;
    assert!(matches!(record, Answer::Refused(Refusal::Record(_))));

    let lying = |size| -> TestResult<Contents> {
        Ok(Contents::try_from(BTreeMap::from([(
            "another".to_owned(),
            Entry::File {
                digest: Digest::of(b"two"),
                size,
                is_executable: false,
                meaning: None,
            },
        )]))?)
    };
    let longer = lying(4)?;
    let record = Record::first(longer.digest(), None, made("a", 0)?)?;
    let answer = home.saves.offer(
        &home.player,
        home.game,
        "Quest",
        &record.to_bytes()?,
        Some(longer),
    )?;
    assert!(matches!(answer, Answer::Refused(Refusal::TwoSizes(_))));
    assert_eq!(home.current_texts()?, set(&["two"]));
    Ok(())
}

#[test]
fn a_shared_id_makes_one_player_whose_saves_are_settled() -> TestResult {
    let mut home = Home::new()?;
    let (here, there) = (ProfileId::generate(), ProfileId::generate());
    let one = first("a", "one")?;
    let two = next(&one, "a", 1, "two")?;
    let other = first("b", "other")?;
    home.player = BTreeSet::from([here]);
    home.send(&one)?;
    home.send(&two)?;
    home.player = BTreeSet::from([there]);
    home.send(&one)?;
    home.send(&next(&one, "b", 1, "two")?)?;
    home.game = GameId::from_digest([8; 32]);
    home.send(&other)?;
    home.game = GameId::from_digest([7; 32]);
    assert_eq!(home.saves.all_current()?.len(), 3);

    let both = BTreeSet::from([here, there]);
    home.saves.join(&both)?;
    home.saves.join(&both)?;
    for profile in [here, there] {
        home.player = BTreeSet::from([profile]);
        // The two contents are the same, and so is the save that both come from.
        assert_eq!(home.current()?.len(), 1);
        assert_eq!(home.earlier_texts()?, ["one"]);
    }
    let all = home.saves.all_current()?;
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|game| game.profiles == both));

    // A third one, known through an id that it shares.
    let third = ProfileId::generate();
    home.player = BTreeSet::from([third]);
    home.send(&other)?;
    home.player = BTreeSet::from([third, there]);
    assert_eq!(home.send(&other)?, Outcome::AlreadyHere);
    home.player = BTreeSet::from([here]);
    assert_eq!(home.current_texts()?, set(&["two", "other"]));
    let choice = chosen(&other, &[&two], "a")?;
    home.send(&choice)?;
    assert_eq!(home.reopened()?.saves.all_current()?.len(), 2);
    Ok(())
}

#[test]
fn a_join_takes_a_save_that_the_other_player_had_gone_on_from() -> TestResult {
    let mut home = Home::new()?;
    let (here, there) = (ProfileId::generate(), ProfileId::generate());
    let one = first("a", "one")?;
    home.player = BTreeSet::from([here]);
    home.send(&one)?;
    home.player = BTreeSet::from([there]);
    home.send(&next(&one, "b", 0, "two")?)?;
    home.saves.join(&BTreeSet::from([here, there]))?;
    assert_eq!(home.current_texts()?, set(&["two"]));
    assert_eq!(home.earlier_texts()?, ["one"]);
    Ok(())
}

#[test]
fn a_daily_player_keeps_a_spread_of_saves_and_their_files_alone() -> TestResult {
    let home = Home::new()?;
    let mut save = first("a", "0")?;
    home.send(&save)?;
    for day in 1..60 {
        // Two pauses of one session: only the last one is worth keeping.
        let paused = next(&save, "a", day, &format!("{day} paused"))?;
        home.send(&paused)?;
        save = next(&paused, "a", day, &day.to_string())?;
        save.record.made.session = paused.record.made.session;
        home.send(&save)?;
    }
    assert_eq!(home.current_texts()?, set(&["59"]));
    let days = ["34", "41", "48", "52", "53", "54", "55", "56", "57", "58"];
    assert_eq!(home.earlier_texts()?, days);
    assert_eq!(home.stored()?.len(), days.len() + 1);
    Ok(())
}

#[test]
fn a_save_put_aside_stays_for_five_sessions() -> TestResult {
    let home = Home::new()?;
    let lost = first("a", "lost")?;
    let other = first("b", "other")?;
    home.send(&lost)?;
    home.send(&other)?;
    let mut save = chosen(&other, &[&lost], "b")?;
    home.send(&save)?;
    let mut held = Vec::new();
    // Many sessions of one evening, which spread to three.
    for session in 1..=8 {
        save = next(&save, "b", 0, &format!("session {session}"))?;
        home.send(&save)?;
        let mut paused = next(&save, "b", 0, &format!("session {session} on"))?;
        paused.record.made.session = save.record.made.session;
        home.send(&paused)?;
        save = paused;
        held.push(home.earlier_texts()?.contains(&"lost".to_owned()));
    }
    assert_eq!(held, [true, true, true, true, true, false, false, false]);
    assert_eq!(home.earlier()?.len(), 3);
    Ok(())
}

#[test]
fn a_save_that_another_console_went_on_from_is_held() -> TestResult {
    let home = Home::new()?;
    let mut save = first("a", "of a")?;
    home.send(&save)?;
    for session in 1..=5 {
        save = next(&save, "b", 0, &format!("session {session}"))?;
        home.send(&save)?;
    }
    assert_eq!(home.earlier_texts()?[0], "of a");
    assert_eq!(home.earlier()?.len(), 4);
    Ok(())
}

#[test]
fn a_session_counts_once_even_if_its_saves_left() -> TestResult {
    let home = Home::new()?;
    let mut saves = vec![first("a", "0")?];
    for session in 1..=6 {
        saves.push(next(&saves[session - 1], "a", 0, &session.to_string())?);
    }
    for save in &saves {
        home.send(save)?;
    }
    assert_eq!(home.earlier_texts()?, ["3", "4", "5"]);
    let other = first("b", "other")?;
    home.send(&other)?;
    let mut save = chosen(&other, &[&saves[6]], "b")?;
    home.send(&save)?;
    for round in 0..9 {
        save = next(&save, "b", 0, &format!("late {round}"))?;
        save.record.made.session = saves[round % 3].record.made.session;
        home.send(&save)?;
    }
    assert!(home.earlier_texts()?.contains(&"6".to_owned()));
    Ok(())
}

#[test]
fn past_the_limit_the_oldest_leave_first_and_those_held_last() -> TestResult {
    let home = Home::with_limit(30)?;
    let text = |name: &str| format!("{name:_<10}");
    let held = first("a", &text("held"))?;
    home.send(&held)?;
    let mut save = next(&held, "b", 1, &text("1"))?;
    home.send(&save)?;
    for day in 2..=5 {
        save = next(&save, "b", day, &text(&day.to_string()))?;
        home.send(&save)?;
    }
    assert_eq!(home.earlier_texts()?, [text("held"), text("3"), text("4")]);

    // What a current save has too costs nothing.
    let back = chosen(&save, &[], "b")?;
    let mut both = next(&back, "b", 6, "")?;
    both.files = files(&[("save", &text("5")), ("more", &text("6"))]);
    both.record.content = Some(both.contents()?.digest());
    home.send(&both)?;
    assert_eq!(home.earlier()?.len(), 4);
    assert_eq!(home.stored()?.len(), 5);

    let Home {
        directory,
        saves,
        player,
        game,
    } = home;
    drop(saves);
    let saves = open(directory.path(), 0)?;
    let profile = player.first().ok_or("no profile")?;
    assert_eq!(saves.current(profile, &game)?.len(), 1);
    let earlier = saves.earlier(profile, &game)?;
    assert_eq!(earlier.len(), 1);
    assert_eq!(self::text(&saves, &earlier[0])?, text("5"));
    assert_eq!(stored(directory.path())?.len(), 2);
    Ok(())
}

#[test]
fn a_file_goes_on_where_a_cut_stopped_it() -> TestResult {
    let home = Home::new()?;
    let save = first("a", "a long file")?;
    let digest = Digest::of(b"a long file");
    let arrival = home.arrival(&save)?;
    write(&arrival, &digest, 0, b"a lo")?;
    assert!(matches!(arrival.received(&digest), Err(Error::NotWhole(_))));
    let missing = |received| {
        vec![Missing {
            digest,
            size: 11,
            received,
        }]
    };
    assert_eq!(home.arrival(&save)?.missing(), missing(4));
    drop(arrival);

    let home = home.reopened()?;
    let arrival = home.arrival(&save)?;
    assert_eq!(arrival.missing(), missing(4));
    assert!(matches!(
        arrival.sink(&digest, 5),
        Err(Error::Gap { received: 4, .. })
    ));
    assert!(matches!(
        arrival.sink(&Digest::of(b""), 0),
        Err(Error::NotAwaited(_))
    ));
    // Another console that sends the same from the start.
    let other = home.arrival(&save)?;
    let mut slow = other.sink(&digest, 0)?;
    slow.write_all(b"a lon")?;
    write(&arrival, &digest, 4, b"ng file")?;
    slow.write_all(b"g file")?;
    arrival.received(&digest)?;
    other.received(&digest)?;
    // What it sends once the file is whole changes nothing.
    write(&other, &digest, 0, b"b")?;
    other.received(&digest)?;
    assert_eq!(other.commit()?, Outcome::Kept);
    assert_eq!(arrival.commit()?, Outcome::AlreadyHere);
    assert_eq!(home.current_texts()?, set(&["a long file"]));
    Ok(())
}

#[test]
fn bytes_with_another_digest_are_sent_again() -> TestResult {
    let home = Home::new()?;
    let save = first("a", "right")?;
    let digest = Digest::of(b"right");
    let arrival = home.arrival(&save)?;
    write(&arrival, &digest, 0, b"wrong")?;
    assert!(matches!(
        arrival.received(&digest),
        Err(Error::NotItsDigest(_))
    ));
    write(&arrival, &digest, 0, b"right and more")?;
    assert!(matches!(arrival.received(&digest), Err(Error::TooLong(_))));
    assert_eq!(arrival.missing()[0].received, 0);
    assert_eq!(arrival.commit()?, Outcome::Incomplete);
    drop(arrival);

    // The whole length is there, but a cut lost some of the bytes.
    let partial = home.saves.0.incoming.join(digest.to_string());
    fs::write(&partial, b"ri\0\0\0")?;
    let arrival = home.arrival(&save)?;
    assert!(arrival.missing().is_empty());
    assert!(matches!(arrival.commit(), Err(Error::NotItsDigest(_))));
    assert_eq!(arrival.missing().len(), 1);
    send_missing(&arrival, &save)?;
    assert_eq!(arrival.commit()?, Outcome::Kept);
    drop(arrival);

    // Longer than the file is.
    let save = first("a", "short")?;
    let partial = home.saves.0.incoming.join(Digest::of(b"short").to_string());
    fs::write(&partial, b"much longer")?;
    assert_eq!(home.send(&save)?, Outcome::Kept);
    assert!(home.current_texts()?.contains("short"));
    Ok(())
}

#[test]
fn an_arrival_abandoned_leaves_only_what_another_awaits() -> TestResult {
    let home = Home::new()?;
    let save = first("a", "given up")?;
    let digest = Digest::of(b"given up");
    let (arrival, other) = (home.arrival(&save)?, home.arrival(&save)?);
    write(&arrival, &digest, 0, b"giv")?;
    arrival.abandon()?;
    drop(arrival);
    assert_eq!(other.missing()[0].received, 3);
    other.abandon()?;
    assert_eq!(other.missing()[0].received, 0);
    assert_eq!(fs::read_dir(&home.saves.0.incoming)?.count(), 0);
    Ok(())
}

#[test]
fn the_title_of_the_last_save_stays_with_the_game_of_the_player() -> TestResult {
    let mut home = Home::new()?;
    let offer = |home: &Home, save: &Sent, title: &str| -> TestResult {
        let bytes = save.record.to_bytes()?;
        let contents = Some(save.contents()?);
        let answer = home
            .saves
            .offer(&home.player, home.game, title, &bytes, contents)?;
        if let Answer::Wanted(arrival) = answer {
            send_missing(&arrival, save)?;
            arrival.commit()?;
        }
        Ok(())
    };
    let title = |home: &Home| -> TestResult<Option<String>> {
        Ok(home.saves.title(home.profile()?, &home.game)?)
    };
    let one = first("a", "one")?;
    offer(&home, &one, "Quest\n\u{202e}")?;
    assert_eq!(title(&home)?, Some("Quest".to_owned()));
    offer(&home, &one, "")?;
    offer(&home, &next(&one, "a", 0, "two")?, "Quest Remade")?;
    offer(&home, &one, "An older one")?;
    assert_eq!(title(&home)?, Some("Quest Remade".to_owned()));

    let (first_player, second) = (home.player.clone(), ProfileId::generate());
    home.player = BTreeSet::from([second]);
    offer(&home, &one, "Quest of the second")?;
    home.saves.join(&(&first_player | &home.player))?;
    assert_eq!(title(&home)?, Some("Quest Remade".to_owned()));
    Ok(())
}

#[test]
fn a_damaged_file_is_never_served_and_comes_again() -> TestResult {
    let home = Home::new()?;
    let save = first("a", "good")?;
    home.send(&save)?;
    let digest = Digest::of(b"good");
    let path = home.saves.0.path(&digest);
    fs::write(&path, b"goof")?;
    assert!(!home.current()?[0].is_damaged);
    assert!(matches!(
        home.saves.open_file(&digest),
        Err(Error::DamagedFile(_))
    ));
    assert!(home.current()?[0].is_damaged);
    assert_eq!(home.send(&save)?, Outcome::Kept);
    assert!(!home.current()?[0].is_damaged);
    assert_eq!(home.current_texts()?, set(&["good"]));

    fs::remove_file(&path)?;
    let home = home.reopened()?;
    assert!(home.current()?[0].is_damaged);
    assert_eq!(home.send(&save)?, Outcome::Kept);
    assert_eq!(home.current_texts()?, set(&["good"]));
    assert!(matches!(
        home.saves.open_file(&Digest::of(b"never")),
        Err(Error::NotKept(_))
    ));
    Ok(())
}

#[test]
fn a_damaged_save_takes_the_files_of_its_like() -> TestResult {
    let home = Home::new()?;
    let slot = |bytes: &'static str, revision: Option<&Sent>| -> TestResult<(Sent, Contents)> {
        let contents = Contents::try_from(BTreeMap::from([(
            "save.0".to_owned(),
            Entry::File {
                digest: Digest::of(bytes.as_bytes()),
                size: bytes.len() as u64,
                is_executable: false,
                meaning: Some(Meaning {
                    name: "save".to_owned(),
                    digest: Digest::of(b"badges"),
                }),
            },
        )]))?;
        let record = match revision {
            Some(save) => save.record.clone(),
            None => Record::first(contents.digest(), None, made("a", 0)?)?,
        };
        let files = files(&[("save.0", bytes)]);
        Ok((Sent { record, files }, contents))
    };
    let send = |save: &Sent, contents: &Contents| -> TestResult<Outcome> {
        let bytes = save.record.to_bytes()?;
        let contents = Some(contents.clone());
        match home
            .saves
            .offer(&home.player, home.game, "Quest", &bytes, contents)?
        {
            Answer::Wanted(arrival) => {
                send_missing(&arrival, save)?;
                Ok(arrival.commit()?)
            }
            Answer::AlreadyHere => Ok(Outcome::AlreadyHere),
            answer => Err(name(&answer).into()),
        }
    };
    let (noon, noon_contents) = slot("noon", None)?;
    let (one, one_contents) = slot("one o'clock", Some(&noon))?;
    assert_eq!(send(&noon, &noon_contents)?, Outcome::Kept);
    assert_eq!(send(&one, &one_contents)?, Outcome::AlreadyHere);
    assert_eq!(home.current_texts()?, set(&["noon"]));

    fs::remove_file(home.saves.0.path(&Digest::of(b"noon")))?;
    assert!(home.saves.open_file(&Digest::of(b"noon")).is_err());
    assert_eq!(send(&one, &one_contents)?, Outcome::Kept);
    assert_eq!(home.current_texts()?, set(&["one o'clock"]));
    assert_eq!(home.stored()?, names(&[&one]));
    Ok(())
}

#[test]
fn a_file_of_several_saves_is_sent_and_stored_once() -> TestResult {
    let home = Home::new()?;
    let mut one = first("a", "")?;
    one.files = files(&[("big", "big"), ("save", "1")]);
    one.record.content = Some(one.contents()?.digest());
    home.send(&one)?;
    let mut two = next(&one, "a", 1, "")?;
    two.files = files(&[("big", "big"), ("save", "2")]);
    two.record.content = Some(two.contents()?.digest());
    let arrival = home.arrival(&two)?;
    let missing: Vec<_> = arrival.missing().iter().map(|file| file.digest).collect();
    assert_eq!(missing, [Digest::of(b"2")]);
    send_missing(&arrival, &two)?;
    assert_eq!(arrival.commit()?, Outcome::Kept);
    assert_eq!(home.stored()?.len(), 3);
    Ok(())
}

#[test]
fn a_file_told_to_be_here_stays_until_the_commit() -> TestResult {
    let mut home = Home::with_limit(0)?;
    let one = first("a", "shared")?;
    home.send(&one)?;
    let player = home.player.clone();
    home.player = BTreeSet::from([ProfileId::generate()]);
    let arrival = home.arrival(&first("b", "shared")?)?;
    let forsaken = home.arrival(&first("b", "shared")?)?;
    assert!(arrival.missing().is_empty());

    // No save names it any more, since none may be kept once replaced.
    let other = std::mem::replace(&mut home.player, player);
    home.send(&next(&one, "a", 0, "alone")?)?;
    assert_eq!(home.stored()?.len(), 2);
    drop(forsaken);
    assert_eq!(home.stored()?.len(), 2);
    assert_eq!(arrival.commit()?, Outcome::Kept);
    drop(arrival);
    home.player = other;
    assert_eq!(home.current_texts()?, set(&["shared"]));

    let arrival = home.arrival(&first("c", "left")?)?;
    send_missing(&arrival, &first("c", "left")?)?;
    assert!(arrival.place()?);
    assert_eq!(home.stored()?.len(), 3);
    drop(arrival);
    assert_eq!(home.stored()?.len(), 2, "placed but never committed");
    Ok(())
}

#[test]
fn a_cut_at_any_step_leaves_the_save_before_or_the_new_one() -> TestResult {
    let home = Home::new()?;
    let data = home.directory.path();
    let mut save = first("a", "0")?;
    home.send(&save)?;
    // Enough for the next commit to drop a save.
    for session in 1..=4 {
        save = next(&save, "a", 0, &session.to_string())?;
        home.send(&save)?;
    }
    let before = home.stored()?;
    let mut new = next(&save, "a", 0, "")?;
    new.files = files(&[("save", "new"), ("other", "newer")]);
    new.record.content = Some(new.contents()?.digest());
    let (old_texts, new_texts) = (set(&["4"]), set(&["new+newer"]));

    let mut images = vec![image(data)?];
    let arrival = home.arrival(&new)?;
    for missing in arrival.missing() {
        let bytes = new
            .files
            .values()
            .find(|bytes| Digest::of(bytes) == missing.digest)
            .ok_or("no such file")?;
        for (offset, byte) in (0..).zip(bytes) {
            write(&arrival, &missing.digest, offset, &[*byte])?;
            images.push(image(data)?);
        }
        arrival.received(&missing.digest)?;
        images.push(image(data)?);
    }
    let wholes: Vec<_> = arrival.awaited.values().collect();
    for whole in wholes {
        whole.place()?;
        images.push(image(data)?);
    }
    for image in &images {
        assert_eq!(after_cut(&home, image.path())?, old_texts);
        // The console offers it again.
        let again = Home {
            directory: tempfile::tempdir()?,
            saves: open(image.path(), EARLIER_LIMIT)?,
            player: home.player.clone(),
            game: home.game,
        };
        assert_eq!(again.send(&new)?, Outcome::Kept);
        assert_eq!(again.current_texts()?, new_texts);
    }

    // The transaction is on the disk, and the files dropped are not deleted yet.
    let placed = image(data)?;
    assert!(arrival.place()?);
    let (outcome, dropped) = home.saves.0.keep(&arrival)?;
    assert_eq!(outcome, Outcome::Kept);
    assert_eq!(dropped.len(), 1);
    let committed = image(data)?;
    assert!(before.is_subset(&stored(committed.path())?));
    assert_eq!(after_cut(&home, committed.path())?, new_texts);
    home.saves.0.delete(&dropped);
    assert_eq!(after_cut(&home, image(data)?.path())?, new_texts);

    // The transaction is cut anywhere in the log.
    let committed = image(data)?;
    let log = fs::read(committed.path().join("home.db-wal"))?;
    let start = fs::read(placed.path().join("home.db-wal"))?.len();
    assert!(start < log.len());
    let mut seen = BTreeSet::new();
    for end in (start..log.len()).step_by(997).chain([log.len()]) {
        let cut = image(placed.path())?;
        fs::write(cut.path().join("home.db-wal"), &log[..end])?;
        let texts = after_cut(&home, cut.path())?;
        assert!(texts == old_texts || texts == new_texts, "{texts:?}");
        seen.insert(texts);
    }
    assert_eq!(seen.len(), 2);
    Ok(())
}

#[test]
fn what_nobody_goes_on_sending_is_deleted() -> TestResult {
    let home = Home::new()?;
    let incoming = home.saves.0.incoming.clone();
    let games = home.directory.path().join("incoming/game");
    fs::write(&games, b"of the games")?;
    let recent = incoming.join(Digest::of(b"recent").to_string());
    let old = incoming.join(Digest::of(b"old").to_string());
    for path in [&recent, &old, &incoming.join("not a digest")] {
        fs::write(path, b"x")?;
    }
    fs::create_dir(incoming.join("directory"))?;
    let long_ago = SystemTime::now() - 2 * ABANDONED;
    File::options()
        .write(true)
        .open(&old)?
        .set_modified(long_ago)?;
    let home = home.reopened()?;
    let left: Vec<_> = fs::read_dir(&incoming)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<_>>()?;
    assert_eq!(left, [recent]);
    assert!(games.exists());

    // Without room, even a recent one leaves.
    let arrival = home.arrival(&first("a", "long")?)?;
    write(&arrival, &Digest::of(b"long"), 0, b"lo")?;
    let huge = Contents::try_from(BTreeMap::from([(
        "save".to_owned(),
        Entry::File {
            digest: Digest::of(b"huge"),
            size: 1 << 60,
            is_executable: false,
            meaning: None,
        },
    )]))?;
    let record = Record::first(huge.digest(), None, made("a", 0)?)?.to_bytes()?;
    let answer = home
        .saves
        .offer(&home.player, home.game, "Quest", &record, Some(huge))?;
    assert!(matches!(answer, Answer::NoRoom));
    assert_eq!(fs::read_dir(&incoming)?.count(), 1);
    assert_eq!(arrival.missing()[0].received, 2);
    assert_eq!(home.send(&first("a", "small")?)?, Outcome::Kept);
    Ok(())
}

#[test]
fn a_database_that_cannot_be_read_costs_no_file() -> TestResult {
    let home = Home::new()?;
    let save = first("a", "one")?;
    home.send(&save)?;
    let data = home.directory.path().to_owned();
    let path = data.join("home.db");
    assert!(open(&data, EARLIER_LIMIT).is_err(), "it has an owner");
    let Home {
        directory, saves, ..
    } = home;
    drop(saves);

    let good = fs::read(&path)?;
    let db = Connection::open(&path)?;
    db.pragma_update(None, "user_version", 2)?;
    drop(db);
    assert!(matches!(Database::open(&data), Err(database::Error::Newer)));
    let mut bad = good.clone();
    for byte in &mut bad[4096..] {
        *byte = 0x55;
    }
    fs::write(&path, bad)?;
    assert!(matches!(
        Database::open(&data),
        Err(database::Error::Damaged(_) | database::Error::Sql(_))
    ));
    assert_eq!(stored(&data)?, names(&[&save]));

    fs::remove_file(&path)?;
    let saves = open(&data, EARLIER_LIMIT)?;
    assert!(saves.all_current()?.is_empty());
    let name = Digest::of(b"one").to_string();
    let aside = data.join("files.lost-1").join(&name[..2]).join(name);
    assert_eq!(fs::read(aside)?, b"one");
    drop(saves);
    drop(directory);
    Ok(())
}

#[test]
fn consoles_that_send_at_once_lose_nothing() -> TestResult {
    // Without earlier saves, files leave as fast as they come.
    let home = Home::with_limit(0)?;
    let players: Vec<_> = (0..4).map(|_| ProfileId::generate()).collect();
    let run = |player: ProfileId, console: usize| -> Result<String, String> {
        let work = || -> TestResult<String> {
            let mut save: Option<Sent> = None;
            for round in 0..30 {
                // The same few files for every console.
                let shared = format!("shared {}", (round + console) % 3);
                let own = format!("{console} {round}");
                let files = files(&[("shared", &shared), ("own", &own)]);
                let digest = contents(&files)?.digest();
                let made = made(&console.to_string(), 0)?;
                let record = match &save {
                    Some(save) => save.record.next(digest, None, made)?,
                    None => Record::first(digest, None, made)?,
                };
                let new = Sent { record, files };
                let bytes = new.record.to_bytes()?;
                loop {
                    let answer = home.saves.offer(
                        &BTreeSet::from([player]),
                        home.game,
                        "Quest",
                        &bytes,
                        Some(new.contents()?),
                    )?;
                    let Answer::Wanted(arrival) = answer else {
                        return Err(name(&answer).into());
                    };
                    if round % 7 == 3 && arrival.missing().len() == 2 {
                        send_missing(&arrival, &new)?;
                        continue;
                    }
                    send_missing(&arrival, &new)?;
                    assert_eq!(arrival.commit()?, Outcome::Kept);
                    break;
                }
                save = Some(new);
            }
            let kept = home.saves.current(&player, &home.game)?;
            assert_eq!(kept.len(), 1);
            text(&home.saves, &kept[0])
        };
        work().map_err(|error| error.to_string())
    };
    let run = &run;
    let texts = thread::scope(|scope| {
        let threads: Vec<_> = players
            .iter()
            .enumerate()
            .map(|(console, player)| scope.spawn(move || run(*player, console)))
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().map_err(|_| "a panic".to_owned())?)
            .collect::<Result<Vec<_>, String>>()
    })?;
    for (console, text) in texts.iter().enumerate() {
        assert!(text.starts_with(&format!("{console} 29+shared")), "{text}");
    }
    assert!(home.saves.0.lock().claims.is_empty());
    let named = names_of_all(&home.saves)?;
    assert_eq!(home.stored()?, named);
    assert_eq!(fs::read_dir(&home.saves.0.incoming)?.count(), 0);
    Ok(())
}

fn names_of_all(saves: &Saves) -> TestResult<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for game in saves.all_current()? {
        for save in game.saves {
            let contents = saves.contents(save.id)?.ok_or("no contents")?;
            names.extend(contents.files().iter().map(|(file, _)| file.to_string()));
        }
    }
    Ok(names)
}
