//! Putting new saves in the place of others, several together or none
//! ([ADR 0046](../../../../docs/adr/0046-saves-and-profiles-across-consoles.md)).
//!
//! ```text
//! <data>/saves/.arriving/<id>.new/        new saves being prepared, worth nothing yet
//! <data>/saves/.arriving/<id>.beside/     saves that go to the history instead
//! <data>/saves/.arriving/<id>/            a replacement that is decided, until it is over
//!     <profile id>-<game id>/             the part of a game, an entry of its history
//!         save/                           the new save directory, then the replaced one
//!             .replacement                in the new one, the id of the replacement
//!         replaced.json                   what the replaced one is, and why it was
//! ```
//!
//! Taking the final name decides it. From then on each part swaps its directory with that of
//! the game in one step, and goes to the history in another. The disk alone tells where a part
//! is: it is to swap as long as the directory in it is the new one. So a replacement that a
//! power cut or a failure interrupted goes on from any step.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use hearth_games::{GameId, ProfileId};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use tracing::{error, info, warn};
use uuid::Uuid;

use super::content::{self, SaveState};
use super::history::{REPLACED, Replaced, SAVE};
use super::{delete_dir, entries, measure};
use crate::import::{is_storage_full, space};
use crate::library::{Library, Result, lock, sync_dir};

/// Saves that are about to take the place of others, under the saves; no profile id has this
/// form.
pub(super) const ARRIVING: &str = ".arriving";

const PREPARED: &str = ".new";
const GIVEN_UP: &str = ".beside";
const MARK: &str = ".replacement";

/// Room for the directories and the records of a replacement, beside its saves.
const MARGIN: u64 = 1024 * 1024;

/// The new save of a game.
pub struct NewSave<'a> {
    pub game: GameId,
    /// The save that it was made from, as [`Library::read_save`] gave it.
    pub seen: Option<SaveState>,
    /// Makes the new save of a copy of the present save directory, whose path it gets. The
    /// links in it may lead anywhere.
    pub prepare: &'a mut dyn FnMut(&Path) -> io::Result<()>,
}

/// Why saves are replaced, for their history.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Cause {
    /// What brings the new ones.
    pub by: String,
    /// The same for the replacements that belong together, and for no other.
    pub session: String,
}

/// What came of a replacement.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Replacement {
    Done,
    /// The save of this game is no longer the one that was seen. Nothing changed.
    Changed(GameId),
    /// Nothing changed.
    NoRoom,
    /// The console has no such profile.
    NoProfile,
}

/// The part of a game in a replacement.
struct Part {
    dir: PathBuf,
    profile: ProfileId,
    game: GameId,
}

impl Part {
    fn new(replacement: &Path, profile: ProfileId, game: GameId) -> Self {
        Self {
            dir: replacement.join(format!("{profile}-{game}")),
            profile,
            game,
        }
    }

    /// The new save directory before the swap, the replaced one after it.
    fn save(&self) -> PathBuf {
        self.dir.join(SAVE)
    }

    /// Whether the new save is still here, and not in `save_dir`.
    fn is_to_swap(&self, id: &str, save_dir: &Path) -> io::Result<bool> {
        match has_mark(&self.save(), id) {
            // What a game left of an earlier one cannot be read: the new save has its own.
            Err(_) if !is_there(save_dir)? || has_mark(save_dir, id)? => Ok(false),
            found => found,
        }
    }

    fn swap(&self, save_dir: &Path) -> io::Result<()> {
        content::let_move(save_dir)?;
        renameat_with(CWD, self.save(), CWD, save_dir, RenameFlags::EXCHANGE)?;
        sync_dir(&self.dir)?;
        save_dir.parent().map_or(Ok(()), sync_dir)
    }
}

/// New saves that are prepared, deleted unless they are decided.
struct Prepared {
    dir: PathBuf,
    is_decided: bool,
}

impl Prepared {
    /// Gives the replacement its final name, and returns it.
    fn decide(mut self) -> io::Result<PathBuf> {
        let decided = self.dir.with_extension("");
        fs::rename(&self.dir, &decided)?;
        let parent = self.dir.parent().unwrap_or(&self.dir);
        // Decided all the same if it cannot be taken back.
        if let Err(error) = sync_dir(parent)
            && fs::rename(&decided, &self.dir).is_ok()
        {
            return Err(error);
        }
        self.is_decided = true;
        Ok(decided)
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if !self.is_decided
            && let Err(error) = delete_dir(&self.dir)
        {
            warn!(path = %self.dir.display(), %error, "cannot delete saves that were prepared");
        }
    }
}

/// A replacement that is decided.
struct Decided {
    dir: PathBuf,
    id: String,
    /// Its saves go to the history: the player went on with those they were to replace.
    is_given_up: bool,
    /// Those that are not over.
    parts: Vec<Part>,
}

impl Decided {
    /// `None` for what this version of Hearth does not know, which stays as it is.
    fn open(dir: PathBuf) -> io::Result<Option<Self>> {
        let name = dir.file_name().and_then(|name| name.to_str());
        let name = name.unwrap_or_default();
        let (id, is_given_up) = match name.strip_suffix(GIVEN_UP) {
            Some(id) => (id, true),
            None => (name, false),
        };
        if !is_id(id) || !is_there(&dir)? {
            return Ok(None);
        }
        let mut parts = Vec::new();
        for entry in entries(&dir)? {
            // The id of a profile has dashes too.
            let ids = entry.file_name().to_str().and_then(|name| {
                let (profile, game) = name.rsplit_once('-')?;
                Some((profile.parse().ok()?, game.parse().ok()?))
            });
            let is_part = entry.file_type()?.is_dir();
            let Some((profile, game)) = ids.filter(|_| is_part) else {
                return Ok(None);
            };
            parts.push(Part::new(&dir, profile, game));
        }
        Ok(Some(Self {
            id: id.to_owned(),
            dir,
            is_given_up,
            parts,
        }))
    }
}

impl Library {
    /// What `profile` saved of `game`; `None` when it saved nothing. What cannot be read whole
    /// is an error. The game must not be open.
    pub fn read_save(&self, profile: &ProfileId, game: &GameId) -> Result<Option<SaveState>> {
        let _saves = lock(&self.saves_lock);
        self.settle_save(profile, game)?;
        Ok(content::read(&self.save_dir(profile, game))?)
    }

    /// Gives `profile` these saves, all of them or none. Those that they replace go to the
    /// history. None of the games is open.
    ///
    /// Once it is decided, a failure is logged, and the replacement completed before one of
    /// the games starts or its save is read.
    pub fn replace_saves(
        &self,
        profile: &ProfileId,
        cause: &Cause,
        saves: &mut [NewSave<'_>],
    ) -> Result<Replacement> {
        for save in saves.iter() {
            if self.create_save_dir(profile, &save.game)?.is_none() {
                return Ok(Replacement::NoProfile);
            }
        }
        let Some(prepared) = self.prepare_saves(profile, cause, saves)? else {
            return Ok(Replacement::NoRoom);
        };
        let _saves = lock(&self.saves_lock);
        for save in saves.iter() {
            self.settle_save(profile, &save.game)?;
            let save_dir = self.save_dir(profile, &save.game);
            let present = content::read(&save_dir)?;
            if !is_there(&save_dir)? || digest(&present) != digest(&save.seen) {
                return Ok(Replacement::Changed(save.game));
            }
        }
        let decided = prepared.decide()?;
        info!(%profile, by = cause.by, saves = saves.len(), "saves take the place of others");
        if let Err(error) = self.resume(decided) {
            error!(%profile, %error, "saves wait to take their place");
        }
        Ok(Replacement::Done)
    }

    /// Keeps in the history of `save.game` a save that does not take the place of the present
    /// one, such as one that the player did not choose. False without room for it, or without
    /// such a profile.
    pub fn keep_beside(
        &self,
        profile: &ProfileId,
        cause: &Cause,
        save: NewSave<'_>,
    ) -> Result<bool> {
        let game = save.game;
        if self.create_save_dir(profile, &game)?.is_none() {
            return Ok(false);
        }
        let Some(prepared) = self.prepare_saves(profile, cause, &mut [save])? else {
            return Ok(false);
        };
        let part = Part::new(&prepared.dir, *profile, game);
        fs::remove_file(part.save().join(MARK))?;
        let Some(state) = content::read(&part.save())? else {
            return Ok(true);
        };
        let _saves = lock(&self.saves_lock);
        if !is_there(&self.save_dir(profile, &game))? {
            return Ok(false);
        }
        Replaced::new(cause, &[game], Some(&state)).write(&part.dir)?;
        rustix::fs::syncfs(File::open(&part.dir)?).map_err(io::Error::from)?;
        self.enter_history(profile, &game, &part.dir)?;
        Ok(true)
    }

    /// Completes what is decided for a save. The caller holds `saves_lock`.
    pub(super) fn settle_save(&self, profile: &ProfileId, game: &GameId) -> io::Result<()> {
        for decided in self.decided()? {
            let mut parts = decided.parts.iter();
            if parts.any(|part| part.profile == *profile && part.game == *game) {
                self.settle(&decided)?;
            }
        }
        Ok(())
    }

    /// Completes the replacements that were interrupted, when the library opens. One that
    /// cannot be waits for the next start of its games.
    pub(crate) fn resume_replacements(&self) {
        let arriving = entries(&self.saves_dir().join(ARRIVING)).unwrap_or_else(|error| {
            error!(%error, "cannot list the saves that arrive");
            Vec::new()
        });
        for entry in arriving {
            let name = entry.file_name();
            let id = name.to_str().and_then(|name| name.strip_suffix(PREPARED));
            let resumed = if id.is_some_and(is_id) {
                delete_dir(&entry.path())
            } else {
                self.resume(entry.path())
            };
            if let Err(error) = resumed {
                error!(?name, %error, "saves wait to take their place");
            }
        }
    }

    fn decided(&self) -> io::Result<Vec<Decided>> {
        let mut decided = Vec::new();
        for entry in entries(&self.saves_dir().join(ARRIVING))? {
            match Decided::open(entry.path()) {
                Ok(opened) => decided.extend(opened),
                // Whose saves they are is not known: no game waits for them.
                Err(error) => {
                    error!(name = ?entry.file_name(), %error, "cannot read arrived saves")
                }
            }
        }
        Ok(decided)
    }

    fn resume(&self, dir: PathBuf) -> io::Result<()> {
        match Decided::open(dir)? {
            Some(decided) => self.settle(&decided),
            None => {
                warn!("saves that this version of Hearth does not know stay as they are");
                Ok(())
            }
        }
    }

    /// Prepares whole new saves; `None` without room for them.
    fn prepare_saves(
        &self,
        profile: &ProfileId,
        cause: &Cause,
        saves: &mut [NewSave<'_>],
    ) -> Result<Option<Prepared>> {
        let mut size = MARGIN;
        for save in saves.iter() {
            let present = measure(&self.save_dir(profile, &save.game))?;
            size = size.saturating_add(present.map_or(0, |(size, _)| size));
        }
        if space(self.saves_dir())?.free < size {
            return Ok(None);
        }
        let arriving = self.saves_dir().join(ARRIVING);
        fs::create_dir_all(&arriving)?;
        sync_dir(self.saves_dir())?;
        let id = Uuid::new_v4().simple();
        let prepared = Prepared {
            dir: arriving.join(format!("{id}{PREPARED}")),
            is_decided: false,
        };
        let games: Vec<GameId> = saves.iter().map(|save| save.game).collect();
        let prepare = || -> io::Result<()> {
            fs::create_dir(&prepared.dir)?;
            for save in saves {
                let part = Part::new(&prepared.dir, *profile, save.game);
                fs::create_dir(&part.dir)?;
                content::copy(&self.save_dir(profile, &save.game), &part.save())?;
                (save.prepare)(&part.save())?;
                content::let_move(&part.save())?;
                write_anew(&part.save().join(MARK), id.to_string().as_bytes())?;
                Replaced::new(cause, &games, save.seen.as_ref()).write(&part.dir)?;
                self.create_history_dir(profile, &save.game)?;
            }
            Ok(rustix::fs::syncfs(File::open(&prepared.dir)?)?)
        };
        match prepare() {
            Ok(()) => Ok(Some(prepared)),
            Err(error) if is_storage_full(&error) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Goes on with a decided replacement from wherever it is, to its end. It is given up when
    /// nothing of it is done and one of the saves has changed since, as a version of Hearth
    /// that knows nothing of it lets a game do.
    fn settle(&self, decided: &Decided) -> io::Result<()> {
        if !decided.is_given_up {
            if self.is_untouched(decided)? && self.has_changed(&decided.parts)? {
                warn!(
                    id = decided.id,
                    "a save has changed: the new ones are given up"
                );
                let given_up = decided.dir.with_extension(&GIVEN_UP[1..]);
                fs::rename(&decided.dir, &given_up)?;
                sync_dir(&self.saves_dir().join(ARRIVING))?;
                return self.resume(given_up);
            }
            for part in &decided.parts {
                let save_dir = self.save_dir(&part.profile, &part.game);
                if part.is_to_swap(&decided.id, &save_dir)? && is_there(&save_dir)? {
                    part.swap(&save_dir)?;
                }
            }
        }
        for part in &decided.parts {
            self.put_away(decided, part)?;
        }
        fs::remove_dir(&decided.dir)?;
        sync_dir(&self.saves_dir().join(ARRIVING))
    }

    /// Whether every save is still to swap.
    fn is_untouched(&self, decided: &Decided) -> io::Result<bool> {
        for part in &decided.parts {
            let save_dir = self.save_dir(&part.profile, &part.game);
            let replaced = Replaced::read(&part.dir);
            if !part.is_to_swap(&decided.id, &save_dir)?
                || replaced.is_some_and(|replaced| replaced.games.len() != decided.parts.len())
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether one of the saves to replace is not the one that was seen.
    fn has_changed(&self, parts: &[Part]) -> io::Result<bool> {
        for part in parts {
            let Some(replaced) = Replaced::read(&part.dir) else {
                continue;
            };
            let save_dir = self.save_dir(&part.profile, &part.game);
            let is_seen = match content::read(&save_dir) {
                Ok(present) => replaced.digest == digest(&present),
                // It was read when it was seen.
                Err(_) if is_there(&save_dir)? => false,
                Err(error) => return Err(error),
            };
            if !is_seen {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Moves the save that a part holds to the history of its game. A save deleted meanwhile
    /// has none, and neither has a game that had no save.
    fn put_away(&self, decided: &Decided, part: &Part) -> io::Result<()> {
        let held = content::read(&part.save());
        let is_deleted = !is_there(&self.save_dir(&part.profile, &part.game))?;
        if is_deleted || matches!(held, Ok(None)) {
            // Out of the replacement in one step: a part of it would pass for a whole save.
            let name = format!("{}-{}", part.profile, part.game);
            let removed_name = format!("{}-{name}", decided.id);
            let removed = self.set_aside(&decided.dir, &name, &removed_name)?;
            return removed.map_or(Ok(()), |removed| removed.delete());
        }
        let held = held.unwrap_or_else(|error| {
            warn!(path = %part.dir.display(), %error, "a replaced save cannot be read whole");
            None
        });
        // Not always the one that was seen: a version of Hearth that knows nothing of the
        // replacement may have let the player go on.
        if let Some(mut replaced) = Replaced::read(&part.dir)
            && replaced.digest != digest(&held)
        {
            replaced.digest = digest(&held);
            if let Err(error) = replaced.write(&part.dir) {
                warn!(path = %part.dir.display(), %error, "a replaced save says not what it is");
                fs::remove_file(part.dir.join(REPLACED))?;
            }
        }
        self.enter_history(&part.profile, &part.game, &part.dir)
    }
}

/// Whether `name` is the id of a replacement.
fn is_id(name: &str) -> bool {
    Uuid::try_parse(name).is_ok_and(|id| id.simple().to_string() == name)
}

/// Whether the save directory `dir` is the new one of the replacement `id`.
fn has_mark(dir: &Path, id: &str) -> io::Result<bool> {
    let mark = dir.join(MARK);
    let found = match fs::symlink_metadata(&mark) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        found => found?,
    };
    // Anything else is of a game's making.
    Ok(found.is_file() && found.len() == id.len() as u64 && fs::read(mark)? == id.as_bytes())
}

/// Whether a directory is there. What cannot be known is an error.
fn is_there(dir: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        found => Ok(found?.is_dir()),
    }
}

fn digest(save: &Option<SaveState>) -> Option<String> {
    save.as_ref().map(|save| save.digest.clone())
}

/// Writes the file `path`, in the place of what a game may have put there.
fn write_anew(path: &Path, content: &[u8]) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        found => {
            if found?.is_dir() {
                delete_dir(path)?;
            } else {
                fs::remove_file(path)?;
            }
        }
    }
    io::Write::write_all(&mut File::create_new(path)?, content)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::LazyLock;

    use tempfile::TempDir;

    use super::*;

    type TestResult<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

    static GAMES: LazyLock<[GameId; 2]> =
        LazyLock::new(|| [GameId::from_digest([1; 32]), GameId::from_digest([2; 32])]);

    struct Bench {
        dir: TempDir,
        library: Library,
        player: ProfileId,
    }

    fn cause() -> Cause {
        Cause {
            by: "test".to_owned(),
            session: "one".to_owned(),
        }
    }

    fn put(level: &str) -> impl FnMut(&Path) -> io::Result<()> {
        move |save| fs::write(save.join("slot"), level)
    }

    impl Bench {
        /// A player with a save of level 1 in both games.
        fn new() -> TestResult<Self> {
            let dir = tempfile::tempdir()?;
            let library = open(dir.path())?;
            let player = library.create_profile("cubes/fox")?.id;
            let bench = Self {
                dir,
                library,
                player,
            };
            for game in *GAMES {
                bench.play(&game, "1")?;
            }
            Ok(bench)
        }

        fn play(&self, game: &GameId, level: &str) -> TestResult {
            let save_dir = self.library.create_save_dir(&self.player, game)?;
            Ok(fs::write(
                save_dir.ok_or("no profile")?.join("slot"),
                level,
            )?)
        }

        fn level(&self, game: &GameId) -> io::Result<String> {
            fs::read_to_string(self.library.save_dir(&self.player, game).join("slot"))
        }

        /// The levels of the earlier saves, the oldest first.
        fn earlier(&self, game: &GameId) -> io::Result<Vec<String>> {
            let history = self.library.history_dir(&self.player, game);
            let mut entries: Vec<_> = entries(&history)?.iter().map(fs::DirEntry::path).collect();
            entries
                .sort_by_key(|entry| entry.file_name().map(|name| (name.len(), name.to_owned())));
            let levels = entries.iter().map(|entry| entry.join("save/slot"));
            levels.map(fs::read_to_string).collect()
        }

        fn arriving(&self) -> io::Result<usize> {
            Ok(entries(&self.library.saves_dir().join(ARRIVING))?.len())
        }

        fn seen(&self, game: &GameId) -> Result<Option<SaveState>> {
            self.library.read_save(&self.player, game)
        }

        fn replace(&self, games: &[GameId], level: &str) -> TestResult<Replacement> {
            let mut prepare: Vec<_> = games.iter().map(|_| put(level)).collect();
            let mut saves = Vec::new();
            for (game, prepare) in games.iter().zip(&mut prepare) {
                saves.push(NewSave {
                    game: *game,
                    seen: self.seen(game)?,
                    prepare,
                });
            }
            let library = &self.library;
            Ok(library.replace_saves(&self.player, &cause(), &mut saves)?)
        }

        /// A replacement of both saves by level 2 that is decided and no more.
        fn decide(&self) -> TestResult<Decided> {
            let (mut one, mut other) = (put("2"), put("2"));
            let mut saves = [
                NewSave {
                    game: GAMES[0],
                    seen: self.seen(&GAMES[0])?,
                    prepare: &mut one,
                },
                NewSave {
                    game: GAMES[1],
                    seen: self.seen(&GAMES[1])?,
                    prepare: &mut other,
                },
            ];
            let library = &self.library;
            let prepared = library.prepare_saves(&self.player, &cause(), &mut saves)?;
            let decided = prepared.ok_or("no room")?.decide()?;
            Ok(Decided::open(decided)?.ok_or("not a replacement")?)
        }

        fn reopen(self) -> TestResult<Self> {
            let Self {
                dir,
                library,
                player,
            } = self;
            drop(library);
            let library = open(dir.path())?;
            Ok(Self {
                dir,
                library,
                player,
            })
        }
    }

    fn open(data: &Path) -> Result<Library> {
        Library::open(data, data, Path::new("/nonexistent"))
    }

    #[test]
    fn saves_are_replaced_together_and_the_earlier_ones_kept_once() -> TestResult {
        let bench = Bench::new()?;
        assert_eq!(bench.replace(&*GAMES, "2")?, Replacement::Done);
        for game in *GAMES {
            assert_eq!(bench.level(&game)?, "2");
            assert_eq!(bench.earlier(&game)?, ["1"]);
        }
        assert_eq!(bench.arriving()?, 0);

        let game = GAMES[0];
        bench.replace(&[game], "1")?;
        bench.replace(&[game], "3")?;
        assert_eq!(bench.earlier(&game)?, ["1", "2", "1"]);
        bench.replace(&[game], "2")?;
        bench.replace(&[game], "4")?;
        assert_eq!(bench.earlier(&game)?, ["1", "1", "3", "2"]);
        for level in 4..16 {
            bench.replace(&[game], &level.to_string())?;
        }
        let earlier = bench.earlier(&game)?;
        assert_eq!(
            (earlier.len(), earlier.last()),
            (10, Some(&"14".to_owned()))
        );
        Ok(())
    }

    #[test]
    fn a_save_that_changed_since_it_was_seen_stays_with_all_the_others() -> TestResult {
        let bench = Bench::new()?;
        let seen = bench.seen(&GAMES[1])?;
        bench.play(&GAMES[1], "played")?;
        let (mut one, mut other) = (put("2"), put("2"));
        let mut saves = [
            NewSave {
                game: GAMES[0],
                seen: bench.seen(&GAMES[0])?,
                prepare: &mut one,
            },
            NewSave {
                game: GAMES[1],
                seen,
                prepare: &mut other,
            },
        ];
        let replaced = bench
            .library
            .replace_saves(&bench.player, &cause(), &mut saves)?;
        assert_eq!(replaced, Replacement::Changed(GAMES[1]));
        assert_eq!(bench.level(&GAMES[0])?, "1");
        assert_eq!(bench.level(&GAMES[1])?, "played");
        assert_eq!((bench.arriving()?, bench.earlier(&GAMES[0])?.len()), (0, 0));
        Ok(())
    }

    #[test]
    fn a_replacement_goes_on_from_each_step_where_the_power_was_cut() -> TestResult {
        for steps in 0..=4 {
            let bench = Bench::new()?;
            let decided = bench.decide()?;
            let parts = &decided.parts;
            for part in parts.iter().take(steps) {
                part.swap(&bench.library.save_dir(&bench.player, &part.game))?;
            }
            for part in parts.iter().take(steps.saturating_sub(2)) {
                bench.library.put_away(&decided, part)?;
            }
            let bench = bench.reopen()?;
            for game in *GAMES {
                assert_eq!(bench.level(&game)?, "2", "after {steps} steps");
                assert_eq!(bench.earlier(&game)?, ["1"], "after {steps} steps");
            }
            assert_eq!(bench.arriving()?, 0);
        }
        Ok(())
    }

    #[test]
    fn what_was_only_prepared_is_deleted() -> TestResult {
        let bench = Bench::new()?;
        let decided = bench.decide()?;
        fs::rename(&decided.dir, decided.dir.with_extension("new"))?;
        let bench = bench.reopen()?;
        assert_eq!(
            (bench.level(&GAMES[0])?.as_str(), bench.arriving()?),
            ("1", 0)
        );
        Ok(())
    }

    #[test]
    fn play_under_a_version_that_knows_no_replacement_is_not_lost() -> TestResult {
        let bench = Bench::new()?;
        bench.decide()?;
        let save_dir = bench.library.save_dir(&bench.player, &GAMES[1]);
        fs::write(save_dir.join("slot"), "weeks")?;
        let bench = bench.reopen()?;
        assert_eq!(bench.level(&GAMES[0])?, "1");
        assert_eq!(bench.level(&GAMES[1])?, "weeks");
        assert_eq!(bench.earlier(&GAMES[0])?, ["2"]);
        assert_eq!(bench.earlier(&GAMES[1])?, ["2"]);

        let decided = bench.decide()?;
        let (first, last) = (&decided.parts[0], &decided.parts[1]);
        first.swap(&bench.library.save_dir(&bench.player, &first.game))?;
        bench.library.put_away(&decided, first)?;
        fs::write(
            bench
                .library
                .save_dir(&bench.player, &last.game)
                .join("slot"),
            "months",
        )?;
        let bench = bench.reopen()?;
        assert_eq!(bench.level(&last.game)?, "2");
        assert_eq!(bench.earlier(&last.game)?, ["2", "months"]);
        bench.replace(&[last.game], "weeks")?;
        bench.replace(&[last.game], "3")?;
        assert_eq!(bench.earlier(&last.game)?, ["2", "months", "2", "weeks"]);
        Ok(())
    }

    #[test]
    fn a_failure_keeps_the_game_from_starting_until_it_is_over() -> TestResult {
        let bench = Bench::new()?;
        bench.decide()?;
        let save_dir = bench.library.save_dir(&bench.player, &GAMES[0]);
        let aside = bench.dir.path().join("aside");
        fs::rename(&save_dir, &aside)?;
        fs::write(&save_dir, "")?;
        assert!(
            bench
                .library
                .create_save_dir(&bench.player, &GAMES[1])
                .is_err()
        );
        assert!(bench.replace(&[GAMES[1]], "3").is_err());
        fs::remove_file(&save_dir)?;
        fs::rename(&aside, &save_dir)?;
        assert_eq!(bench.replace(&[GAMES[1]], "3")?, Replacement::Done);
        assert_eq!(bench.earlier(&GAMES[1])?, ["1", "2"]);
        assert_eq!(bench.level(&GAMES[0])?, "2");
        Ok(())
    }

    #[test]
    fn a_game_without_a_save_gets_one_and_a_deleted_one_does_not_come_back() -> TestResult {
        let bench = Bench::new()?;
        let new = GameId::from_digest([3; 32]);
        assert_eq!(bench.replace(&[new], "2")?, Replacement::Done);
        assert_eq!(bench.level(&new)?, "2");
        assert!(bench.earlier(&new)?.is_empty());

        bench.replace(&[new], "3")?;
        let saves = bench.library.saves()?;
        let save = saves.iter().find(|save| save.game == new);
        assert!(save.is_some_and(|save| save.size > 2 + 64));
        assert!(bench.library.delete_save(&bench.player, &new)?);
        assert!(!bench.library.history_dir(&bench.player, &new).exists());

        bench.decide()?;
        bench.library.create_profile("cubes/owl")?;
        assert!(bench.library.remove_profile(&bench.player)?);
        let bench = bench.reopen()?;
        assert_eq!(bench.arriving()?, 0);
        assert_eq!(bench.library.saves()?, []);
        assert_eq!(entries(&bench.library.history)?.len(), 0);
        let gone = bench.replace(&[new], "2")?;
        assert_eq!(gone, Replacement::NoProfile);
        Ok(())
    }

    #[test]
    fn no_file_that_a_game_left_leads_the_library_elsewhere() -> TestResult {
        let bench = Bench::new()?;
        let outside = bench.dir.path().join("outside");
        fs::write(&outside, "mine")?;
        let save_dir = bench.library.save_dir(&bench.player, &GAMES[0]);
        std::os::unix::fs::symlink(&outside, save_dir.join(MARK))?;
        fs::set_permissions(&save_dir, fs::Permissions::from_mode(0o555))?;
        assert_eq!(bench.replace(&[GAMES[0]], "2")?, Replacement::Done);
        assert_eq!(fs::read(outside)?, b"mine");
        assert_eq!(bench.earlier(&GAMES[0])?, ["1"]);
        Ok(())
    }

    #[test]
    fn a_save_that_was_not_chosen_is_kept_beside() -> TestResult {
        let bench = Bench::new()?;
        let mut other = put("theirs");
        let save = NewSave {
            game: GAMES[0],
            seen: bench.seen(&GAMES[0])?,
            prepare: &mut other,
        };
        assert!(bench.library.keep_beside(&bench.player, &cause(), save)?);
        assert_eq!(bench.level(&GAMES[0])?, "1");
        assert_eq!(bench.earlier(&GAMES[0])?, ["theirs"]);
        assert_eq!(bench.arriving()?, 0);
        Ok(())
    }

    #[test]
    fn a_profile_that_an_earlier_version_removed_leaves_no_history() -> TestResult {
        let bench = Bench::new()?;
        bench.replace(&*GAMES, "2")?;
        let history = bench.library.history.clone();
        let removed = history.join(ProfileId::generate().to_string());
        fs::create_dir(&removed)?;
        let bench = bench.reopen()?;
        assert!(!removed.exists());
        assert_eq!(bench.earlier(&GAMES[0])?, ["1"]);
        Ok(())
    }

    #[test]
    fn a_replaced_save_that_cannot_be_read_does_not_block_its_game() -> TestResult {
        let bench = Bench::new()?;
        let decided = bench.decide()?;
        for part in &decided.parts {
            part.swap(&bench.library.save_dir(&bench.player, &part.game))?;
            let slot = part.save().join("slot");
            fs::set_permissions(slot, fs::Permissions::from_mode(0o000))?;
            let mark = part.save().join(MARK);
            fs::write(&mark, "0".repeat(32))?;
            fs::set_permissions(mark, fs::Permissions::from_mode(0o000))?;
        }
        let bench = bench.reopen()?;
        assert_eq!(bench.arriving()?, 0);
        for game in *GAMES {
            assert_eq!(bench.level(&game)?, "2");
            let history = bench.library.history_dir(&bench.player, &game);
            assert_eq!(entries(&history)?.len(), 1);
        }
        Ok(())
    }

    #[test]
    fn what_a_later_version_left_stays_and_blocks_nothing() -> TestResult {
        let bench = Bench::new()?;
        let decided = bench.decide()?;
        fs::create_dir(decided.dir.join("shared-data"))?;
        let arriving = bench.library.saves_dir().join(ARRIVING);
        fs::write(arriving.join("index"), "")?;
        fs::create_dir(arriving.join("carried"))?;
        fs::write(arriving.join("0".repeat(32)), "")?;
        let later = arriving.join("1".repeat(32));
        fs::create_dir(&later)?;
        fs::write(later.join(format!("{}-{}", bench.player, GAMES[0])), "")?;
        let bench = bench.reopen()?;
        assert_eq!(bench.replace(&*GAMES, "3")?, Replacement::Done);
        assert_eq!(bench.arriving()?, 5);
        assert_eq!(entries(&decided.dir)?.len(), 3);
        Ok(())
    }

    #[test]
    fn earlier_saves_without_a_present_one_are_listed_and_deleted() -> TestResult {
        let bench = Bench::new()?;
        let game = GAMES[0];
        bench.replace(&[game], "2")?;
        fs::remove_dir_all(bench.library.save_dir(&bench.player, &game))?;
        assert!(bench.library.saves()?.iter().any(|save| save.game == game));
        assert!(bench.library.delete_save(&bench.player, &game)?);
        assert!(!bench.library.history_dir(&bench.player, &game).exists());
        Ok(())
    }
}
