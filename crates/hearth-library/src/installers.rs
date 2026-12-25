//! Installers of Windows games: which files on a drive are one, running them, and the game
//! they leave ([ADR 0054](../../../docs/adr/0054-installers-of-windows-games.md)).

use std::cell::Cell;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::SystemTime;

use hearth_games::InstallerKind;
use tracing::{debug, info, warn};

use crate::catalog::Catalog;
use crate::cover::Cover;
use crate::files::{self, At, Found, GameFile};
use crate::format;
use crate::import::{self, Copied, CopyFailure, Failure, ImportEnd, Setup, Staged, Staging};
use crate::interrupt::{Interrupt, REMOVAL_REPORTED_WITHIN};
use crate::library::{Error, Game, Library, SETUP_DIR, lock};
use crate::package::{self, PackageError};
use crate::pe;
use crate::places::{Place, Root};
use crate::programs::NotInstalled;
use crate::scan::{Candidate, Reason, Source, size_of};
use crate::title;
use crate::transfers::{Hold, Need, TransferFailure};
use crate::windows::{self, Program};

/// Extension of the packages of Windows Installer.
const PACKAGE: &str = "msi";

/// Extension of the archives that hold the files of such a package.
const PACKAGE_ARCHIVE: &str = "cab";

/// Extension of the parts in which Inno Setup divides the files of a large game.
const PART: &str = "bin";

/// The first bytes of a compound file, which such a package is.
const COMPOUND_FILE: [u8; 8] = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];

/// Where Windows is, in what an installer leaves: no game is there.
const SYSTEM_DIR: &str = "drive_c/windows";

/// Where Proton notes the shortcuts that an installer makes, one in each file of this
/// extension.
const SHORTCUTS_DIR: &str = "drive_c/proton_shortcuts";
const SHORTCUT: &str = "desktop";

/// Most of a shortcut that is read. Those of Proton take less than a kilobyte.
const SHORTCUT_LIMIT: u64 = 1 << 16;

/// The staging directories of the installers that the player answers, each with its number:
/// the library may still keep the game of one as the next runs.
const ANSWERED_STAGING: &str = "answered";

/// Runs the installers of Windows games.
pub trait InstallerRunner: Send + Sync {
    /// Runs an installer to its end, unattended, and calls `progress` with how far it is, in
    /// thousandths. Ends it soon after `is_stopped` becomes true.
    fn run(
        &self,
        run: InstallerRun<'_>,
        progress: &mut dyn FnMut(u32),
        is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), InstallerFailed>;
}

/// An installer to run.
#[derive(Clone, Copy, Debug)]
pub struct InstallerRun<'a> {
    pub kind: InstallerKind,
    /// The installer, one of `files`.
    pub installer: &'a Path,
    /// The files it needs, all in one directory.
    pub files: &'a [PathBuf],
    /// Receives `setup/`, with everything the installer writes.
    pub staging_dir: &'a Path,
}

/// Why the installer did not install. What it left is worth nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstallerFailed {
    /// It waits for an answer.
    Asks,
    /// It ended with a failure.
    Failed,
    /// It was ended, or could not run.
    Ended,
}

/// The tool that made the installer at `path`; `None` for any other file.
pub(crate) fn kind_of(path: &Path) -> io::Result<Option<InstallerKind>> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match format::extension_of(&name).as_deref() {
        Some(PACKAGE) => {
            let mut start = Vec::new();
            File::open(path)?
                .take(COMPOUND_FILE.len() as u64)
                .read_to_end(&mut start)?;
            Ok((start == COMPOUND_FILE).then_some(InstallerKind::Msi))
        }
        Some(windows::PROGRAM_EXTENSION) => {
            let manifest = pe::manifest(&mut File::open(path)?)?;
            Ok(manifest.and_then(|manifest| {
                [
                    ("Nullsoft.NSIS.exehead", InstallerKind::Nsis),
                    ("JR.Inno.Setup", InstallerKind::InnoSetup),
                ]
                .into_iter()
                .find_map(|(name, kind)| manifest.contains(name).then_some(kind))
            }))
        }
        _ => Ok(None),
    }
}

/// Whether a file of this name may be the installer of a game.
pub(crate) fn may_be_installer(name: &str) -> bool {
    matches!(
        format::extension_of(name).as_deref(),
        Some(PACKAGE | windows::PROGRAM_EXTENSION)
    ) && !windows::is_no_installer(format::stem(name))
}

/// The game that the file at `path` installs, if it is an installer.
pub(crate) fn examine(
    path: PathBuf,
    cover: Option<Cover>,
) -> Result<Option<Candidate>, PackageError> {
    let Some(kind) = kind_of(&path).map_err(package::from_io)? else {
        return Ok(None);
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let stem = format::stem(&name);
    let mut files = Vec::new();
    for entry in fs::read_dir(path.parent().unwrap_or(&path)).map_err(package::from_io)? {
        let entry = entry.map_err(package::from_io)?;
        let beside = entry.file_name().to_string_lossy().into_owned();
        if (beside == name || is_part(&beside, stem, kind))
            && entry.file_type().map_err(package::from_io)?.is_file()
        {
            let metadata = entry.metadata().map_err(package::from_io)?;
            files.push(GameFile {
                path: beside,
                found: Found::on_drive(entry.path(), &metadata),
                data: true,
            });
        }
    }
    files.sort_by(|a, b| (a.path != name, &a.path).cmp(&(b.path != name, &b.path)));
    let files = files::distinct(files)?;
    Ok(Some(Candidate {
        title: title::of_installer(stem),
        size: size_of(0, &files),
        already_on_console: false,
        format: windows::FORMAT,
        files,
        cover,
        source: Source::Installer { path, kind },
    }))
}

/// Whether the file `name` holds data of the installer `stem`, beside it.
fn is_part(name: &str, stem: &str, kind: InstallerKind) -> bool {
    let extension = format::extension_of(name);
    match kind {
        InstallerKind::Msi => extension.as_deref() == Some(PACKAGE_ARCHIVE),
        InstallerKind::InnoSetup => {
            extension.as_deref() == Some(PART)
                && format::stem(name)
                    .strip_prefix(stem)
                    .and_then(|rest| rest.strip_prefix('-'))
                    .is_some_and(|number| number.starts_with(|c: char| c.is_ascii_digit()))
        }
        InstallerKind::Nsis => false,
    }
}

impl Library {
    /// Installs at `place` the game of an installer that the player answers, which `runner`
    /// runs: the game, or `None` when it is already there. An import may run meanwhile.
    /// Blocks for as long as the player takes: call it off the UI thread.
    pub fn install_answered(
        &self,
        candidate: &Candidate,
        place: Place,
        runner: &dyn InstallerRunner,
        interrupt: &Interrupt,
    ) -> Result<Option<Game>, NotInstalled> {
        let root = &self.root_of(place).ok_or(Error::DriveAway)?;
        let create_staging = || {
            // What a crash left goes under this lock, all of it.
            let _commit = lock(&self.commit_lock);
            let number = self.answered.fetch_add(1, Ordering::Relaxed);
            let name = format!("{ANSWERED_STAGING}-{number}");
            Staging::create(&root.incoming_dir(), &name)
        };
        let staged = self.stage_installer(
            candidate,
            runner,
            root,
            create_staging,
            interrupt,
            &mut |_| {},
        )?;
        let mut catalog = Catalog::new(self.catalog_dir());
        let _commit = lock(&self.commit_lock);
        Ok(self.install(candidate, root, SystemTime::now(), &mut catalog, staged)?)
    }

    /// Runs the installer of a game into a staging directory, and finds the game there.
    /// `progress` gets how many bytes of the installer are done.
    pub(crate) fn stage_installer(
        &self,
        candidate: &Candidate,
        runner: &dyn InstallerRunner,
        root: &Root,
        create_staging: impl FnOnce() -> io::Result<Staging>,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Staged, Failure> {
        let Source::Installer { path: source, kind } = &candidate.source else {
            return Err(Failure::Skip(Reason::NotInstalled));
        };
        self.make_room(
            root,
            candidate.size().saturating_add(self.promised(root.place)?),
        )?;
        let paths: Vec<_> = candidate
            .files
            .iter()
            .filter_map(|file| match &file.found.at {
                At::File(path) => Some(path.clone()),
                At::Entry(_) | At::Written(_) => None,
            })
            .collect();
        let staging = create_staging()?;
        let cover = import::install_cover(candidate, None, staging.path())
            .map_err(|failure| failure.at(source))?;

        let filled = Cell::new(false);
        let unread = AtomicBool::new(false);
        let is_stopped = || {
            let is_full =
                import::space(&root.path).is_ok_and(|space| space.free <= root.place.reserve());
            filled.set(filled.get() || is_full);
            is_full || unread.load(Ordering::Relaxed) || interrupt.get().is_some()
        };
        // Ends the digests when the installer has failed.
        let failed = AtomicBool::new(false);
        // At the same time, so that what one has read serves the other.
        let (installed, digests) = thread::scope(|scope| {
            let digests = scope.spawn(|| {
                let digests = digests_of(&candidate.files, &paths, || {
                    failed.load(Ordering::Relaxed) || interrupt.get().is_some()
                });
                unread.store(digests.is_err(), Ordering::Relaxed);
                digests
            });
            let run = InstallerRun {
                kind: *kind,
                installer: source,
                files: &paths,
                staging_dir: staging.path(),
            };
            let size = candidate.size();
            let installed = runner.run(
                run,
                &mut |thousandths| progress(size / 1000 * u64::from(thousandths.min(1000))),
                &is_stopped,
            );
            failed.store(installed.is_err(), Ordering::Relaxed);
            (installed, digests.join())
        });
        let digests = digests.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        if filled.get() {
            return Err(Failure::End(
                ImportEnd::StorageFull,
                Some(Reason::NotEnoughSpace),
            ));
        }
        if (installed.is_err() || digests.is_err())
            && let Some(interruption) = interrupt.wait(REMOVAL_REPORTED_WITHIN)
        {
            return Err(Failure::End(ImportEnd::Interrupted(interruption), None));
        }
        let digests = match (digests, installed) {
            (Ok(digests), Ok(())) => digests,
            (Ok(_) | Err(CopyFailure::Interrupted(_)), Err(InstallerFailed::Asks)) => {
                return Err(Failure::Hold(Hold::Needs(Need::Answer)));
            }
            (Ok(_) | Err(CopyFailure::Interrupted(_)), Err(InstallerFailed::Failed)) => {
                return Err(Failure::Hold(Hold::Failed(TransferFailure::NotInstalled)));
            }
            (Ok(_) | Err(CopyFailure::Interrupted(_)), _) => {
                return Err(Failure::Skip(Reason::NotInstalled));
            }
            (Err(failure), _) => return Err(failure.at(source)),
        };
        let Some(setup) = game_in(&staging.path().join(SETUP_DIR))? else {
            warn!(path = %source.display(), "an installer left no game");
            return Err(Failure::Skip(Reason::NotInstalled));
        };
        info!(
            program = setup.program,
            title = setup.title,
            "game installed"
        );
        progress(candidate.size());
        Ok(Staged {
            sha1: digests.first().map(|file| file.sha1).unwrap_or_default(),
            data: digests.iter().map(|file| file.sha256).collect(),
            cover,
            staging,
            setup: Some(setup),
        })
    }
}

/// The digests of the installer's files, which are at `paths`, unless `is_ended` becomes true.
fn digests_of(
    files: &[GameFile],
    paths: &[PathBuf],
    is_ended: impl Fn() -> bool,
) -> Result<Vec<Copied>, CopyFailure> {
    let interrupt = Interrupt::new();
    files
        .iter()
        .zip(paths)
        .map(|(file, path)| {
            let mut source = File::open(path).map_err(CopyFailure::Read)?;
            import::copy(
                &mut source,
                &mut io::sink(),
                file.found.size,
                &interrupt,
                &mut |_| {
                    if is_ended() {
                        interrupt.stop();
                    }
                },
            )
        })
        .collect()
}

/// The game in the directory `setup` that an installer wrote; `None` if there is none. Its
/// program is one that a shortcut starts, or else the one of the first folder that holds a
/// game, the folders nearest to the root first.
fn game_in(setup: &Path) -> io::Result<Option<Setup>> {
    let contents = Contents::read(setup)?;
    let started: Vec<_> = contents
        .programs
        .iter()
        .filter_map(|program| {
            let shortcut = contents
                .shortcuts
                .iter()
                .find(|shortcut| shortcut.starts(program))?;
            Some((program, shortcut))
        })
        .collect();
    let found = if started.is_empty() {
        let nearest = contents
            .programs
            .iter()
            .min_by_key(|program| (program.depth(), &program.path));
        nearest.and_then(|nearest| {
            let folder = nearest.folder();
            let beside = contents.programs.iter();
            let beside = beside.filter(|program| program.folder() == folder).cloned();
            let program = windows::main_program(beside.collect(), format::base_name(folder))?;
            Some((program.path, None))
        })
    } else {
        // Each by the name of its own shortcut, which is that of the game for one of them.
        let programs = started.iter().map(|(program, _)| (*program).clone());
        let folder = started
            .iter()
            .map(|(program, _)| format::base_name(program.folder()))
            .next()
            .unwrap_or_default();
        windows::main_program(programs.collect(), folder).map(|main| {
            let title = started
                .iter()
                .find(|(program, _)| program.path == main.path)
                .map(|(_, shortcut)| shortcut.name.clone());
            (main.path, title)
        })
    };
    Ok(found.map(|(program, title)| Setup {
        program,
        title,
        size: contents.size,
    }))
}

/// What an installer wrote.
#[derive(Default)]
struct Contents {
    size: u64,
    /// Those that may start a game, by their paths below the directory.
    programs: Vec<Program>,
    /// Those with the shortest names first: others say more, as in "Quest (safe mode)".
    shortcuts: Vec<Shortcut>,
}

impl Contents {
    /// Follows no link. What the installer made such that it cannot be read is no game's.
    fn read(setup: &Path) -> io::Result<Self> {
        let mut contents = Self::default();
        let mut pending = vec![(setup.to_owned(), String::new())];
        while let Some((dir, below)) = pending.pop() {
            let entries = match fs::read_dir(&dir).and_then(Iterator::collect::<io::Result<Vec<_>>>)
            {
                Err(error) if !below.is_empty() => {
                    debug!(dir = %dir.display(), %error, "passing over a folder of an installer");
                    continue;
                }
                entries => entries?,
            };
            let holds = |dir: &str| Path::new(&below).starts_with(dir);
            let is_system = holds(SYSTEM_DIR);
            let is_shortcuts = holds(SHORTCUTS_DIR);
            for entry in entries {
                let Ok(metadata) = entry.metadata() else {
                    continue;
                };
                // A game that such a name would lead to could not be recorded.
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if metadata.is_dir() {
                    pending.push((entry.path(), format!("{below}{name}/")));
                } else if metadata.is_file() {
                    contents.size += metadata.len();
                    if is_shortcuts {
                        contents.shortcuts.extend(Shortcut::read(&entry.path()));
                    } else if !is_system {
                        let program = windows::program(&entry, &name, &below);
                        contents.programs.extend(program.ok().flatten());
                    }
                }
            }
        }
        contents
            .shortcuts
            .sort_by_key(|shortcut| (shortcut.name.len(), shortcut.name.clone()));
        Ok(contents)
    }
}

/// A shortcut an installer made, as Proton notes it.
struct Shortcut {
    /// What the player reads under it.
    name: String,
    /// The file name of what it starts, lowercase.
    target: String,
    /// The folder it starts it in, below `setup/`, if it has one.
    folder: Option<String>,
}

impl Shortcut {
    fn read(path: &Path) -> Option<Self> {
        path.extension()
            .filter(|extension| *extension == SHORTCUT)?;
        let mut text = Vec::new();
        File::open(path)
            .and_then(|file| file.take(SHORTCUT_LIMIT).read_to_end(&mut text))
            .ok()?;
        Self::parse(&String::from_utf8_lossy(&text))
    }

    fn parse(text: &str) -> Option<Self> {
        let value = |key: &str| {
            text.lines()
                .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
        };
        Some(Self {
            name: title::sanitize(value("Name")?),
            target: value("StartupWMClass")?.to_lowercase(),
            folder: value("Path")
                .and_then(|path| Some(path.split_once("/drive_c/")?.1))
                .map(|below| format!("drive_c/{}", below.trim_end_matches('/'))),
        })
    }

    fn starts(&self, program: &Program) -> bool {
        format::base_name(&program.path).to_lowercase() == self.target
            && self
                .folder
                .as_ref()
                .is_none_or(|folder| Path::new(&program.path).starts_with(folder))
            && !self.name.is_empty()
    }
}
