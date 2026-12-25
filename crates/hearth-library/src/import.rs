//! Copying games from a drive into the library.
//!
//! One game at a time, one import at a time: the game file is copied into
//! `incoming/copy/` while its SHA-256 (the game id) and SHA-1 (the catalog key) are
//! computed, synced, then the directory is moved into `games/` and recorded, as
//! [`crate::library`] describes. Games of several files are copied by [`crate::kept`]. A
//! game is never visible half-copied, and a game found identical to an installed one is
//! discarded. The installer of a Windows game is run rather than copied
//! ([`crate::installers`]). A set of discs that completes a game, as
//! [ADR 0031](../../../docs/adr/0031-games-of-several-files.md) defines it, takes its place
//! and its id. Runs on the caller's thread, which should have an idle I/O priority so that a
//! game played meanwhile is not slowed.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::MutexGuard;
use std::sync::atomic::Ordering;
use std::time::SystemTime;

use hearth_games::{GameId, SystemId};
use rusqlite::Connection;
use rustix::fs::{CWD, RenameFlags, renameat_with, statvfs};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use tracing::{error, info, warn};

use crate::catalog::Catalog;
use crate::cover::{ArtFormat, PARTIAL_COVER};
use crate::discs;
use crate::format::GameFormat;
use crate::interrupt::{Interrupt, Interruption, REMOVAL_REPORTED_WITHIN};
use crate::library::{
    Error, Game, Installed, Library, Result, lock, remove_tree, sync_dir, write_source,
};
use crate::package::{self, Archive, Package, PackageError};
use crate::places::{Place, Root};
use crate::scan::{Candidate, NotImported, Reason, Source};
use crate::transfers::Hold;
use crate::updates::Steps;

/// Space an import always leaves free on the console's storage, in bytes, so that games
/// can still save ([feedback.md](../../../docs/design/feedback.md#storage)).
pub const STORAGE_RESERVE: u64 = 512_000_000;

const BUFFER: usize = 1 << 20;

/// The staging directory of the import in progress.
pub(crate) const COPY_STAGING: &str = "copy";

/// What an import reports while it runs.
#[derive(Debug)]
pub enum ImportEvent<'a> {
    /// The copy of the `index`th candidate (from 0) starts.
    Copying {
        index: usize,
        candidate: &'a Candidate,
    },
    /// `copied` of `total` bytes of the whole import are copied, `kept` of which by an
    /// earlier import that was cut short.
    Progress {
        copied: u64,
        kept: u64,
        total: u64,
    },
    /// A game was moved into the library.
    Imported(&'a Game),
    /// The candidate goes into a game of the console, which cannot be played until it is
    /// [`Updated`](Self::Updated), or [`Left`](Self::Left) as it is.
    Updating(GameId),
    /// A game of the console has what a candidate added to it.
    Updated(&'a Game),
    Left(GameId),
    /// The installer of a game waits for the player, for this reason; the report says
    /// nothing of it. The candidate goes into the game that it was for here.
    Held {
        candidate: &'a Candidate,
        hold: Hold,
    },
}

/// How an import ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ImportEnd {
    /// Every candidate was handled.
    Completed,
    /// Interrupted; the game being copied was discarded, or kept for the next import of the
    /// same files if it has several and the drive went.
    Interrupted(Interruption),
    /// The console's storage filled up during a copy.
    StorageFull,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ImportReport {
    pub end: ImportEnd,
    pub imported: Vec<GameId>,
    /// The games of the console that something was added to, by game id.
    pub updated: Vec<GameId>,
    /// Candidates found identical to an installed game, by game id.
    pub already_on_console: usize,
    pub not_imported: Vec<NotImported>,
}

/// Why one candidate's copy stopped.
pub(crate) enum Failure {
    /// The candidate cannot be imported; the import goes on.
    Skip(Reason),
    /// The candidate cannot be imported without the player; the import goes on.
    Hold(Hold),
    /// The import ends, with the candidate counted as not imported for `Reason`.
    End(ImportEnd, Option<Reason>),
    /// The console's own storage failed.
    Library(Error),
}

impl Failure {
    /// The same when it is about a storage that only one game of an import is on.
    fn of_one_game(self) -> Self {
        match self {
            Self::End(ImportEnd::StorageFull, _) => Self::Skip(Reason::NotEnoughSpace),
            Self::Library(error) => {
                warn!(%error, "the storage of a game failed");
                Self::Skip(Reason::NotCopied)
            }
            failure => failure,
        }
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Library(error.into())
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Library(error)
    }
}

/// The digests of a file copied into a staging directory.
#[derive(Clone, Copy)]
pub(crate) struct Copied {
    pub sha256: [u8; 32],
    pub sha1: [u8; 20],
}

/// A game copied into its staging directory.
pub(crate) struct Staged {
    /// The SHA-256 of its data files, in their order.
    pub data: Vec<[u8; 32]>,
    /// Of its first data file, which the catalog knows it by.
    pub sha1: [u8; 20],
    pub cover: Option<ArtFormat>,
    pub staging: Staging,
    /// What its installer left, for a game that was installed.
    pub setup: Option<Setup>,
}

/// The game an installer left in its staging directory.
pub(crate) struct Setup {
    /// The path of its program below what the installer wrote.
    pub program: String,
    /// The name its installer gives it.
    pub title: Option<String>,
    /// Of all the installer wrote.
    pub size: u64,
}

impl Library {
    /// Imports `candidates`, found by [`Library::scan`], new games to `place`, until done or
    /// until `interrupt` is set, calling `on_event` as it goes. They are taken as they come:
    /// [`arrange`](crate::arrange) gives the order in which several for one game go
    /// together. Another import waits for this one to end; reads, updates and removals do
    /// not, but for the report of a game imported, which a removal waits for: it must not
    /// call [`Library::remove`].
    /// When the storage it writes to fails, the import ends there, and the candidates left
    /// are not imported for [`Reason::NotCopied`]; when that is a drive that went, it ends
    /// as when the one it reads does. The storage of a game that is elsewhere stops only
    /// what goes into that game.
    pub fn import(
        &self,
        candidates: &[Candidate],
        place: Place,
        interrupt: &Interrupt,
        mut on_event: impl FnMut(ImportEvent<'_>),
    ) -> ImportReport {
        let _import = lock(&self.import_lock);
        self.importing.store(true, Ordering::Relaxed);
        let mut catalog = Catalog::new(self.catalog_dir());
        // One time for all of them, so that they come by title among the last ones added.
        let added = SystemTime::now();
        let total = candidates
            .iter()
            .map(Candidate::size)
            .fold(0, u64::saturating_add);
        *lock(&self.import_left) = (place, total);
        let mut copied = 0u64;
        let mut kept = 0u64;
        let mut report = ImportReport {
            end: ImportEnd::Completed,
            imported: Vec::new(),
            updated: Vec::new(),
            already_on_console: 0,
            not_imported: Vec::new(),
        };
        let Some(root) = self.root_of(place) else {
            self.importing.store(false, Ordering::Relaxed);
            report.end = ImportEnd::Interrupted(Interruption::DriveRemoved);
            return report;
        };
        let mut steps = Steps::default();
        // Since a read last succeeded.
        let mut waited_for_removal = false;
        for (index, candidate) in candidates.iter().enumerate() {
            if let Some(interruption) = interrupt.get() {
                report.end = ImportEnd::Interrupted(interruption);
                break;
            }
            on_event(ImportEvent::Copying { index, candidate });
            let start = copied;
            let mut kept_here = 0;
            // What it is for may have come with this import.
            let into = match self.windows_games() {
                Ok(there) => {
                    let known = candidate.goes_into().filter(|game| self.is_away(game));
                    Self::destination(candidate, &there).or(known.copied())
                }
                Err(error) => {
                    warn!(%error, "cannot tell which game something is for");
                    candidate.goes_into().copied()
                }
            };
            if let Some(game) = into {
                on_event(ImportEvent::Updating(game));
            }
            let place_of_game = into.and_then(|game| self.place_of(&game).ok().flatten());
            let outcome = self.import_one(
                candidate,
                into.as_ref(),
                &root,
                &steps,
                added,
                &mut catalog,
                interrupt,
                &mut |bytes, there| {
                    copied = start.saturating_add(bytes);
                    kept_here = there;
                    waited_for_removal = false;
                    let left = total.saturating_sub(copied);
                    *lock(&self.import_left) = (place, left);
                    on_event(ImportEvent::Progress {
                        copied,
                        kept: kept + there,
                        total,
                    });
                },
            );
            let outcome = outcome.map_err(|failure| match place_of_game {
                Some(there) if there != place => failure.of_one_game(),
                _ => failure,
            });
            if let Some(game) = into
                && !matches!(outcome, Ok(Some(_)))
            {
                on_event(ImportEvent::Left(game));
            }
            kept += kept_here;
            copied = start.saturating_add(candidate.size());
            let not_imported = |reason| {
                warn!(?reason, "a game was not imported");
                let game = into.and_then(|id| self.game(&id).ok().flatten());
                NotImported {
                    game: game.map(|game| game.title),
                    ..NotImported::new(candidate.file_name(), reason)
                }
            };
            // A read error does not tell a damaged file from a drive that went: the shell
            // has the time to report the removal, once for files that fail in a row.
            let unreadable = matches!(outcome, Err(Failure::Skip(Reason::Unreadable)));
            if unreadable
                && !waited_for_removal
                && let Some(interruption) = interrupt.wait(REMOVAL_REPORTED_WITHIN)
            {
                report.end = ImportEnd::Interrupted(interruption);
                break;
            }
            waited_for_removal = unreadable;
            match outcome {
                Ok(Some((game, commit))) => {
                    on_event(if into.is_some() {
                        ImportEvent::Updated(&game)
                    } else {
                        ImportEvent::Imported(&game)
                    });
                    drop(commit);
                    if into.is_some() {
                        steps.note(game.id, true);
                        if !report.updated.contains(&game.id) {
                            report.updated.push(game.id);
                        }
                    } else {
                        report.imported.push(game.id);
                    }
                }
                Ok(None) => report.already_on_console += 1,
                Err(Failure::Skip(reason)) => {
                    if let Some(game) = into {
                        steps.note(game, false);
                    }
                    report.not_imported.push(not_imported(reason));
                }
                Err(Failure::Hold(hold)) => {
                    if let Some(game) = into {
                        steps.note(game, false);
                    }
                    let mut candidate = candidate.clone();
                    candidate.send_to(into);
                    on_event(ImportEvent::Held {
                        candidate: &candidate,
                        hold,
                    });
                }
                Err(Failure::End(end, reason)) => {
                    report.not_imported.extend(reason.map(not_imported));
                    report.end = end;
                    break;
                }
                Err(Failure::Library(error)) => {
                    if place != Place::Console
                        && let Some(interruption) = interrupt.wait(REMOVAL_REPORTED_WITHIN)
                    {
                        report.end = ImportEnd::Interrupted(interruption);
                        break;
                    }
                    error!(%error, "the storage of the games failed: the import ends");
                    let left = candidates[index..].iter().map(|candidate| {
                        NotImported::new(candidate.file_name(), Reason::NotCopied)
                    });
                    report.not_imported.extend(left);
                    break;
                }
            }
        }
        *lock(&self.import_left) = (place, 0);
        self.importing.store(false, Ordering::Relaxed);
        info!(
            end = ?report.end,
            imported = report.imported.len(),
            updated = report.updated.len(),
            already = report.already_on_console,
            failed = report.not_imported.len(),
            "import finished"
        );
        report
    }

    /// Bytes free at `place` for something new, [`STORAGE_RESERVE`] included on the console:
    /// neither what an import that runs has still to copy, nor what the transfers have still
    /// to write. None while its drive is away.
    pub fn free_space(&self, place: Place) -> Result<Option<u64>> {
        self.root_of(place)
            .map(|root| self.free_at(&root))
            .transpose()
    }

    pub(crate) fn free_at(&self, root: &Root) -> Result<u64> {
        let promised = self.promised(root.place)?;
        Ok(self.space_beside_import(root)?.saturating_sub(promised))
    }

    /// The same, with what the transfers have still to write. A copy cut short counts as
    /// free: it is given up when its room is needed.
    pub(crate) fn space_beside_import(&self, root: &Root) -> Result<u64> {
        let free = space(&root.path)?
            .free
            .saturating_add(self.kept_size(root)?);
        let (place, left) = *lock(&self.import_left);
        Ok(if place == root.place {
            free.saturating_sub(left)
        } else {
            free
        })
    }

    /// Whether a game of the library is on a drive that is away.
    fn is_away(&self, id: &GameId) -> bool {
        matches!(self.game(id), Ok(Some(game)) if game.files.is_none())
    }

    /// Imports one candidate, as a game or `into` one of the console: that game, with the lock
    /// that keeps a removal from it, or `None` when the console has it already. `progress`
    /// gets the bytes copied, and how many of them an earlier copy left.
    #[expect(clippy::too_many_arguments, reason = "each is a part of one import")]
    fn import_one(
        &self,
        candidate: &Candidate,
        into: Option<&GameId>,
        new_games: &Root,
        steps: &Steps,
        added: SystemTime,
        catalog: &mut Catalog,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Option<(Game, MutexGuard<'_, ()>)>, Failure> {
        let is_installer = matches!(candidate.source, Source::Installer { .. });
        let several = !is_installer && !candidate.files.is_empty();
        if into.is_some_and(|game| steps.has_failed(game)) {
            return Err(Failure::Skip(Reason::AfterAnother));
        }
        let over = into.map(|game| self.to_change(game)).transpose()?;
        let root = over.as_ref().map_or(new_games, |game| &game.root);
        if into.is_some_and(|game| self.is_open(game)) {
            return Err(Failure::Skip(Reason::GameOpen));
        }
        let staged = match candidate.source {
            Source::Installer { .. } => {
                let runner = self.installers.as_deref();
                self.stage_installer(
                    candidate,
                    over.as_ref(),
                    runner.ok_or(Failure::Skip(Reason::NotInstalled))?,
                    root,
                    || Staging::create(&root.incoming_dir(), COPY_STAGING),
                    interrupt,
                    &mut |bytes| progress(bytes, 0),
                )?
            }
            _ if several => {
                self.stage_several(candidate, over.as_ref(), root, interrupt, progress)?
            }
            _ => self.stage_one(candidate, root, added, interrupt, &mut |bytes| {
                progress(bytes, 0)
            })?,
        };
        let commit = lock(&self.commit_lock);
        let game = match &over {
            Some(game) => self.add_to(game, candidate, added, &staged, steps),
            None => self.install(candidate, root, added, catalog, staged),
        };
        // The copy left its staging directory, whatever the outcome.
        if several && let Err(error) = self.forget_kept() {
            warn!(%error, "the record of a copy that ended stays until the next start");
        }
        Ok(game?.map(|game| (game, commit)))
    }

    /// Checks that `size` bytes can be written under `root`, and gives up a copy kept if they need it.
    pub(crate) fn make_room(&self, root: &Root, size: u64) -> Result<(), Failure> {
        let needed = size.saturating_add(root.place.reserve());
        if space(&root.path)?.free < needed {
            self.discard_kept()?;
            if space(&root.path)?.free < needed {
                return Err(Failure::Skip(Reason::NotEnoughSpace));
            }
        }
        Ok(())
    }

    /// Copies a game of one file into its staging directory. The file is dated `added`,
    /// which a library that lost its database reads from it.
    fn stage_one(
        &self,
        candidate: &Candidate,
        root: &Root,
        added: SystemTime,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Staged, Failure> {
        self.make_room(
            root,
            candidate.size().saturating_add(self.promised(root.place)?),
        )?;
        let source = candidate.path();
        let fail = |failure: CopyFailure| failure.at(source);
        let mut archive = candidate
            .open_archive()
            .map_err(|error| fail(error.into()))?;
        let staging = Staging::create(&root.incoming_dir(), COPY_STAGING)?;
        let cover = install_cover(candidate, archive.as_mut(), &staging.path).map_err(fail)?;
        let game_file = staging
            .path
            .join(format!("game.{}", candidate.format.extension));
        let mut destination = File::create_new(game_file)?;
        let mut copy_from =
            |file: &mut dyn Read, size| copy(file, &mut destination, size, interrupt, progress);
        let copied = match (&candidate.source, &mut archive) {
            (
                Source::ZipEntry { entry: game, .. }
                | Source::Package {
                    package: Package { game, .. },
                    ..
                },
                Some(archive),
            ) => archive
                .by_index(game.index)
                .map_err(|error| package::from_zip(error).into())
                .and_then(|mut file| copy_from(&mut file, game.size)),
            _ => File::open(source)
                .map_err(CopyFailure::Read)
                .and_then(|mut file| copy_from(&mut file, candidate.size())),
        }
        .map_err(fail)?;
        destination
            .set_modified(added)
            .and_then(|()| destination.sync_all())
            .map_err(|error| fail(CopyFailure::Write(error)))?;
        Ok(Staged {
            data: vec![copied.sha256],
            sha1: copied.sha1,
            cover,
            staging,
            setup: None,
        })
    }

    /// Moves a game copied under `root` into the library: the game, or `None` when it is
    /// already there. A set of discs that completes a game takes its place, and so does a
    /// game whose drive is away: what that one holds goes once it is back. The caller holds
    /// `commit_lock`.
    pub(crate) fn install(
        &self,
        candidate: &Candidate,
        root: &Root,
        added: SystemTime,
        catalog: &mut Catalog,
        staged: Staged,
    ) -> Result<Option<Game>, Failure> {
        let Staged {
            data,
            sha1,
            cover,
            staging,
            setup,
        } = staged;
        let format = candidate.format;
        let own_title = match &candidate.source {
            Source::Package { package, .. } => Some(package.title.as_str()),
            Source::Installer { .. } => setup.as_ref().and_then(|setup| setup.title.as_deref()),
            Source::File { .. } | Source::Folder { .. } | Source::ZipEntry { .. } => None,
        };
        let (source_name, source_size) = candidate.source_key();
        let known = if format == GameFormat::SET {
            self.completed_by(&data)?
        } else {
            None
        };
        let digest = GameId::of_files(data.clone());
        // What once changed a game that is gone is that game.
        let changed = match format.system {
            SystemId::Pc => self.once_added_to(&digest)?,
            _ => None,
        };
        let (id, complete) = known.unwrap_or((changed.unwrap_or(digest), true));
        let recorded = self.game(&id)?;
        let is_there = recorded.as_ref().is_some_and(|game| game.files.is_some());
        if is_there && complete {
            self.add_source(&id, &source_name, source_size)?;
            return Ok(None);
        }
        let title = match (&recorded, own_title) {
            (Some(game), _) => game.title.clone(),
            (None, Some(title)) => title.to_owned(),
            (None, None) => catalog
                .title(format.system, &sha1)
                .unwrap_or_else(|| candidate.title().to_owned()),
        };
        let cover = match recorded.as_ref().and_then(|game| game.cover.as_deref()) {
            Some(kept) => staging.keep_cover(kept, cover)?,
            None => cover,
        };
        self.place_cover(&id, cover, root, &staging)?;
        let game = Installed {
            id,
            system: format.system,
            title: &title,
            extension: format.extension,
            entry: match &setup {
                Some(setup) => Some(&setup.program),
                None => candidate.files.first().map(|file| file.path.as_str()),
            },
            is_setup: setup.is_some(),
            cover,
            size: setup.as_ref().map_or(candidate.size(), |setup| setup.size),
            added,
            disc_files: if format.system == discs::SYSTEM {
                &data
            } else {
                &[]
            },
            program: None,
        };
        if recorded
            .as_ref()
            .is_some_and(|recorded| recorded.place == root.place)
        {
            info!(game = %id, "a set of discs completes a game");
            // Staged under the same names, the old content must not pass for this copy.
            self.forget_kept()?;
        }
        if setup.is_some() || changed.is_some() {
            let entry = game.entry.unwrap_or_default().to_owned();
            let mut state =
                Self::state_of_import(staging.path(), &title, entry, game.size, setup.is_some())?;
            if changed.is_some() {
                state.origin = Some(digest.to_string());
                state.additions.push(candidate.added(&digest, added));
            }
            state.write(staging.path())?;
        }
        // The name of its file is with what was added.
        let source = changed
            .is_none()
            .then_some((source_name.as_str(), source_size));
        Ok(Some(self.put_in_place(
            &game,
            source,
            root,
            staging,
            recorded.as_ref(),
        )?))
    }

    /// Moves the cover of a game staged for `root` to where the library keeps it, if that is
    /// not beside its files.
    pub(crate) fn place_cover(
        &self,
        id: &GameId,
        cover: Option<ArtFormat>,
        root: &Root,
        staging: &Staging,
    ) -> io::Result<()> {
        match (root.place, cover) {
            (Place::Drive(_), Some(art)) => staging.move_cover(art, &self.cover_path(id, art)),
            _ => Ok(()),
        }
    }

    /// Moves a game staged under `root` into the library and records it, with the file it
    /// came from. It takes the place of `recorded`, the game as the library has it. The
    /// caller holds `commit_lock`.
    pub(crate) fn put_in_place(
        &self,
        game: &Installed<'_>,
        source: Option<(&str, u64)>,
        root: &Root,
        staging: Staging,
        recorded: Option<&Game>,
    ) -> Result<Game> {
        let id = game.id;
        let dir = root.game_dir(&id);
        let old = match recorded {
            Some(recorded) if recorded.place == root.place => {
                staging.sync()?;
                let note = |db: &Connection| match source {
                    Some(source) => write_source(db, &id, source),
                    None => Ok(()),
                };
                return self.replace(game, note, root, || staging.exchange(&dir));
            }
            Some(recorded) => self.root_of(recorded.place),
            None => {
                self.record(game)?;
                None
            }
        };
        staging.commit(&dir, &root.incoming_dir())?;
        let installed = self.install_at(game, root.place, source)?;
        if let Some(old) = old
            && let Err(error) = self.delete_game_dir(&id, &old)
        {
            warn!(game = %id, %error, "what a game left at its old place stays for now");
        }
        if root.place == Place::Console {
            self.delete_cover(&id);
        }
        Ok(installed)
    }

    /// The game on discs that a set whose data files are `data` completes, one whose data
    /// files it holds all, and whether that game holds all of the set's already. Of
    /// several, a game already whole on the console comes first, then one with a save, then
    /// the one with the most files, then the one of the earliest disc.
    fn completed_by(&self, data: &[[u8; 32]]) -> Result<Option<(GameId, bool)>> {
        let set: HashSet<_> = data.iter().copied().collect();
        let games: Vec<_> = self
            .disc_games()?
            .into_iter()
            .filter(|(_, files)| files.is_subset(&set))
            .collect();
        if games.is_empty() {
            return Ok(None);
        }
        let saved: HashSet<_> = self.saves()?.into_iter().map(|save| save.game).collect();
        let mut best = None;
        for (id, files) in games {
            let complete = files.len() == set.len();
            let rank = (
                complete && self.has_files(&id)?,
                saved.contains(&id),
                files.len(),
                Reverse(data.iter().position(|digest| files.contains(digest))),
                *id.as_bytes(),
            );
            if best.as_ref().is_none_or(|(highest, _)| rank > *highest) {
                best = Some((rank, (id, complete)));
            }
        }
        Ok(best.map(|(_, game)| game))
    }
}

/// The staging directory of a game, deleted unless committed.
pub(crate) struct Staging {
    path: PathBuf,
    committed: bool,
}

impl Staging {
    /// The staging directory at `path`, filled already.
    pub(crate) fn of(path: PathBuf) -> Self {
        Self {
            path,
            committed: false,
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// An empty staging directory, in place of one of the same `name`.
    pub(crate) fn create(incoming: &Path, name: &str) -> io::Result<Self> {
        let path = incoming.join(name);
        if path.exists() {
            remove_tree(&path)?;
        }
        fs::create_dir(&path)?;
        Ok(Self::of(path))
    }

    fn sync(&self) -> io::Result<()> {
        sync_dir(&self.path)
    }

    /// Makes everything in the staging directory durable, with the rest of its file system.
    pub(crate) fn sync_all(&self) -> io::Result<()> {
        Ok(rustix::fs::syncfs(File::open(&self.path)?)?)
    }

    /// Copies `kept`, the cover of the game that this one completes, in place of `cover`,
    /// the one staged. One that cannot be opened leaves the game with the other.
    pub(crate) fn keep_cover(
        &self,
        kept: &Path,
        cover: Option<ArtFormat>,
    ) -> io::Result<Option<ArtFormat>> {
        let Some(art) = ArtFormat::of_path(kept) else {
            return Ok(cover);
        };
        let mut source = match File::open(kept) {
            Ok(source) => source,
            Err(error) => {
                warn!(cover = %kept.display(), %error, "cannot keep the cover of a game");
                return Ok(cover);
            }
        };
        if let Some(cover) = cover {
            fs::remove_file(self.path.join(cover.file_name()))?;
        }
        let mut copy = File::create_new(self.path.join(art.file_name()))?;
        io::copy(&mut source, &mut copy)?;
        copy.sync_all()?;
        Ok(Some(art))
    }

    /// Moves the cover staged to `destination`, on another file system.
    fn move_cover(&self, art: ArtFormat, destination: &Path) -> io::Result<()> {
        let staged = self.path.join(art.file_name());
        let partial = destination.with_extension(PARTIAL_COVER);
        fs::copy(&staged, &partial)?;
        File::open(&partial)?.sync_all()?;
        fs::rename(&partial, destination)?;
        fs::remove_file(staged)
    }

    /// Swaps the staging directory with `place`, in one step.
    pub(crate) fn exchange(&self, place: &Path) -> io::Result<()> {
        Ok(renameat_with(
            CWD,
            &self.path,
            CWD,
            place,
            RenameFlags::EXCHANGE,
        )?)
    }

    /// Syncs the staging directory and moves it to `destination` durably. A directory
    /// already there has no installed row (an earlier database was lost): it is replaced.
    pub(crate) fn commit(mut self, destination: &Path, incoming: &Path) -> io::Result<()> {
        sync_dir(&self.path)?;
        if destination.exists() {
            let replaced = incoming.join("replaced");
            if replaced.exists() {
                remove_tree(&replaced)?;
            }
            fs::rename(destination, &replaced)?;
            remove_tree(&replaced)?;
        }
        fs::rename(&self.path, destination)?;
        self.committed = true;
        if let Some(parent) = destination.parent() {
            sync_dir(parent)?;
        }
        Ok(())
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.committed
            && let Err(error) = remove_tree(&self.path)
        {
            warn!(path = %self.path.display(), %error, "cannot delete the staging directory");
        }
    }
}

/// Why a copy stopped, before the import knows whether the drive is still there.
pub(crate) enum CopyFailure {
    Interrupted(Interruption),
    /// The source could not be read.
    Read(io::Error),
    /// The source is malformed or not supported.
    Package(PackageError),
    /// The source gave fewer or more bytes than announced.
    Damaged,
    /// The console's storage refused the write.
    Write(io::Error),
    /// The library could not record the copy.
    Library(Error),
}

impl From<PackageError> for CopyFailure {
    fn from(error: PackageError) -> Self {
        Self::Package(error)
    }
}

impl CopyFailure {
    /// The failure of copying from `source`. A file that is gone went with its drive.
    pub(crate) fn at(self, source: &Path) -> Failure {
        match self {
            Self::Interrupted(interruption) => {
                Failure::End(ImportEnd::Interrupted(interruption), None)
            }
            Self::Read(error) => Self::Package(package::from_io(error)).at(source),
            Self::Package(PackageError::Unreadable) if matches!(source.try_exists(), Ok(false)) => {
                Failure::End(ImportEnd::Interrupted(Interruption::DriveRemoved), None)
            }
            Self::Package(error) => Failure::Skip(error.into()),
            Self::Damaged => Failure::Skip(Reason::Damaged),
            Self::Write(error) if is_storage_full(&error) => {
                Failure::End(ImportEnd::StorageFull, Some(Reason::NotEnoughSpace))
            }
            Self::Write(error) => Failure::Library(error.into()),
            Self::Library(error) => Failure::Library(error),
        }
    }
}

/// Copies `size` bytes from `reader` into `destination`, not synced, hashing them;
/// `progress` gets the bytes copied so far.
pub(crate) fn copy(
    reader: &mut dyn Read,
    destination: &mut dyn Write,
    size: u64,
    interrupt: &Interrupt,
    progress: &mut dyn FnMut(u64),
) -> Result<Copied, CopyFailure> {
    let mut sha256 = Sha256::new();
    let mut sha1 = Sha1::new();
    let mut buffer = vec![0; BUFFER];
    let mut copied = 0u64;
    loop {
        if let Some(interruption) = interrupt.get() {
            return Err(CopyFailure::Interrupted(interruption));
        }
        let read = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(CopyFailure::Read(error)),
        };
        let bytes = &buffer[..read];
        copied += bytes.len() as u64;
        if copied > size {
            return Err(CopyFailure::Damaged);
        }
        destination.write_all(bytes).map_err(CopyFailure::Write)?;
        sha256.update(bytes);
        sha1.update(bytes);
        progress(copied);
    }
    if copied != size {
        return Err(CopyFailure::Damaged);
    }
    Ok(Copied {
        sha256: sha256.finalize().into(),
        sha1: sha1.finalize().into(),
    })
}

/// Writes the candidate's cover into `staging`, reading it from `archive` when it is an
/// entry of it. A package's own cover must be valid; an image beside a game that cannot
/// be used is left out, and the game imported without it.
pub(crate) fn install_cover(
    candidate: &Candidate,
    archive: Option<&mut Archive>,
    staging: &Path,
) -> Result<Option<ArtFormat>, CopyFailure> {
    let Some(cover) = &candidate.cover else {
        return Ok(None);
    };
    let bytes = match cover.read(candidate.path(), archive) {
        Ok(bytes) => bytes,
        Err(error) if cover.declared => return Err(error.into()),
        Err(error) => {
            warn!(
                path = %candidate.path().display(),
                %error,
                "importing a game without the image beside it"
            );
            return Ok(None);
        }
    };
    let path = staging.join(cover.art.file_name());
    let mut file = File::create_new(path).map_err(CopyFailure::Write)?;
    file.write_all(&bytes).map_err(CopyFailure::Write)?;
    file.sync_all().map_err(CopyFailure::Write)?;
    Ok(Some(cover.art))
}

fn is_storage_full(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

/// The space of a file system.
pub(crate) struct Space {
    /// Bytes available to the session user.
    pub free: u64,
    /// The bytes used, and those available to the session user.
    pub total: u64,
    block: u64,
    /// Files that can still be created, where the file system has a limit.
    pub files: Option<u64>,
}

impl Space {
    /// Bytes that a file of `size` bytes takes.
    pub(crate) fn taken_by(&self, size: u64) -> u64 {
        size.checked_next_multiple_of(self.block).unwrap_or(size)
    }
}

/// The space of the file system holding `path`.
pub(crate) fn space(path: &Path) -> io::Result<Space> {
    let stats = statvfs(path)?;
    let used = stats.f_blocks.saturating_sub(stats.f_bfree);
    Ok(Space {
        free: stats.f_bavail.saturating_mul(stats.f_frsize),
        total: used
            .saturating_add(stats.f_bavail)
            .saturating_mul(stats.f_frsize),
        block: stats.f_frsize.max(1),
        files: (stats.f_files > 0).then_some(stats.f_favail),
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn a_replacement_that_fails_brings_the_old_content_back()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let library = Library::open(dir.path(), &dir.path().join("catalog"), Path::new("disc"))?;
        let game = |title| Installed {
            id: GameId::from_digest([1; 32]),
            system: SystemId::Ps1,
            title,
            extension: "chd",
            entry: None,
            is_setup: false,
            cover: None,
            size: 1,
            added: SystemTime::UNIX_EPOCH,
            disc_files: &[],
            program: None,
        };
        let old = library.install_at(&game("Old"), Place::Console, Some(("old.chd", 1)))?;

        // Without its directory, `games/` cannot be synced.
        let (games, aside) = (library.root().join("games"), dir.path().join("aside"));
        let swapped = Cell::new(false);
        let exchange = || {
            if swapped.replace(!swapped.get()) {
                fs::rename(&aside, &games)
            } else {
                fs::rename(&games, &aside)
            }
        };
        let replaced = library.replace(
            &game("New"),
            |db| write_source(db, &old.id, ("new.chd", 2)),
            &library.console(),
            exchange,
        );
        assert!(replaced.is_err());
        assert!(!swapped.get());
        assert_eq!(library.game(&old.id)?, Some(old));
        assert!(!library.has_source("new.chd", 2, &[])?);
        Ok(())
    }

    #[test]
    fn a_full_storage_ends_the_import() -> Result<(), io::Error> {
        let full = File::options()
            .write(true)
            .open("/dev/full")?
            .write_all(b"game");
        let Err(error) = full else {
            return Err(io::Error::other("/dev/full took a write"));
        };
        assert!(matches!(
            CopyFailure::Write(error).at(Path::new("game.gba")),
            Failure::End(ImportEnd::StorageFull, Some(Reason::NotEnoughSpace))
        ));
        Ok(())
    }
}
