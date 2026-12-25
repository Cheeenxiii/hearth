//! Installing a game, or a part of one, in a unit of its own.

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;

use futures_util::StreamExt;
use futures_util::future::{self, Either};

use crate::games::{AbandonedUnit, Error, Games, Result, UnitHandle, absolute_utf8};
use crate::manifest::InstallerKind;
use crate::security_context::ProgramKind;
use crate::unit::{
    InstallationPlan, RuntimePaths, Termination, UnitName, address_families, installer_path,
};
use crate::{Engine, Exit, SystemId};

/// Exit status of an engine whose installer failed, or whose program refused the player's
/// files.
const REFUSED: i32 = 3;

/// Exit status of an engine whose installer waits for an answer.
const ASKS: i32 = 5;

/// What to install.
#[derive(Clone, Copy, Debug)]
pub struct Installation<'a> {
    pub engine: &'a Engine,
    pub kind: InstallerKind,
    /// Absolute path of the installer, one of `files`.
    pub installer: &'a Path,
    /// Absolute paths of the files the installer reads, all in one directory. The unit sees
    /// nothing else of that directory.
    pub files: &'a [PathBuf],
    /// Absolute directory that receives what the installer writes.
    pub staging_dir: &'a Path,
    /// Absolute directory of what the installers of a game wrote, for one that updates it. The
    /// unit only reads it.
    pub content_dir: Option<&'a Path>,
}

/// What a recipe has its program do with the player's files.
#[derive(Clone, Copy, Debug)]
pub struct Preparation<'a> {
    pub engine: &'a Engine,
    /// Absolute path of the game's file, in `content_dir`.
    pub content: &'a Path,
    /// Absolute directory of what is installed. The unit writes only in its `setup/`, which
    /// is there and empty.
    pub content_dir: &'a Path,
}

/// The directory of a preparation, and the file in it that says why the program refused the
/// player's files.
const SETUP_DIR: &str = "setup";
const REFUSAL: &str = "output";

/// Most bytes read of that file.
const REFUSAL_LIMIT: u64 = 32 * 1024;

/// An archive to unpack.
#[derive(Clone, Copy, Debug)]
pub struct Unpacking<'a> {
    /// Absolute path of the archive.
    pub archive: &'a Path,
    pub format: Packed,
    /// Absolute path of the empty directory that receives what it holds.
    pub directory: &'a Path,
}

/// How an archive is packed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Packed {
    /// An archive `bsdtar` reads.
    Archive,
    /// A SquashFS file system, `offset` bytes from the start of the file.
    SquashFs { offset: u64 },
}

impl Packed {
    /// The command line that unpacks `archive` in `directory`, program first.
    fn command(self, archive: String, directory: String) -> Vec<String> {
        match self {
            Self::Archive => vec![
                "/usr/bin/bsdtar".to_owned(),
                "--extract".to_owned(),
                "--no-same-owner".to_owned(),
                "--no-acls".to_owned(),
                "--no-fflags".to_owned(),
                "--no-xattrs".to_owned(),
                "--file".to_owned(),
                archive,
                "--directory".to_owned(),
                directory,
            ],
            Self::SquashFs { offset } => vec![
                "/usr/bin/unsquashfs".to_owned(),
                "-force".to_owned(),
                "-no-progress".to_owned(),
                "-no-xattrs".to_owned(),
                "-offset".to_owned(),
                offset.to_string(),
                "-dest".to_owned(),
                directory,
                archive,
            ],
        }
    }
}

/// Calls `progress` with the thousandths that a unit reports.
fn tell(text: &str, progress: &mut impl FnMut(u32)) {
    if let Ok(thousandths) = text.parse() {
        progress(thousandths);
    }
}

impl Installation<'_> {
    fn files(&self) -> Result<Vec<&str>> {
        self.files.iter().map(|file| absolute_utf8(file)).collect()
    }

    fn plan<'a>(
        &'a self,
        unit: &'a UnitName,
        files: &'a [&'a str],
        is_shown: bool,
        paths: &'a RuntimePaths,
    ) -> Result<InstallationPlan<'a>> {
        let staging_dir = absolute_utf8(self.staging_dir)?;
        let content_dir = self.content_dir.map(absolute_utf8).transpose()?;
        let installer = installer_path(absolute_utf8(self.installer)?);
        let engine = self.engine;
        let (program, command) = engine
            .install_command(self.kind, &installer, staging_dir, content_dir)
            .ok_or_else(|| Error::InstallsNothing(engine.id().to_owned()))?;
        Ok(InstallationPlan {
            unit,
            program,
            command,
            engine: Some(engine.id()),
            files,
            content_dir,
            staging_dir,
            address_families: address_families(SystemId::Pc),
            is_shown,
            paths,
        })
    }
}

/// What the end of an installer's unit means.
fn installed(exit: Exit) -> Result<()> {
    match exit {
        Exit::Normal => Ok(()),
        Exit::Crashed(Termination::Status(REFUSED)) => Err(Error::InstallerFailed),
        Exit::Crashed(Termination::Status(ASKS)) => Err(Error::InstallerAsks),
        exit => Err(Error::InstallationFailed(exit)),
    }
}

/// An installer that the player answers. Clones share its unit, which goes on when they are
/// dropped: [`close`](Self::close) ends it.
#[derive(Clone, Debug)]
pub struct OpenInstaller(Arc<UnitHandle>);

impl OpenInstaller {
    /// The unit's name, also the instance id of its Wayland security context.
    pub fn unit(&self) -> &UnitName {
        self.0.name()
    }

    /// Freezes it. [`Error::Ended`] if it ended instead.
    pub async fn pause(&self) -> Result<()> {
        self.0.freeze().await
    }

    /// Thaws it. [`Error::Ended`] if it ended instead.
    pub async fn resume(&self) -> Result<()> {
        self.0.thaw().await
    }

    /// Kills it, frozen or not; [`ended`](Self::ended) then tells when it has ended.
    pub async fn close(&self) -> Result<()> {
        self.0.kill().await
    }

    /// Waits until it ends: whether it installed the game.
    pub async fn ended(&self) -> Result<()> {
        installed(self.0.ended().await?)
    }
}

impl Games {
    /// Runs an installer to its end, unattended and without a display, and calls `progress`
    /// with how far it is, in thousandths. A game may run meanwhile, and comes first. When
    /// `cancelled` completes the unit is killed and this fails with [`Error::Cancelled`]; if
    /// the future is dropped, the unit is killed in the background. Whatever fails, what is
    /// in the staging directory is worth nothing.
    pub async fn install(
        &self,
        installation: Installation<'_>,
        mut progress: impl FnMut(u32),
        cancelled: impl Future<Output = ()>,
    ) -> Result<()> {
        let unit = UnitName::generate_installation();
        let files = installation.files()?;
        let exit = self
            .run_installation(
                installation.plan(&unit, &files, false, self.paths())?,
                |text| tell(text, &mut progress),
                cancelled,
            )
            .await?;
        installed(exit)
    }

    /// Runs an installer in front of the player, who answers it with a pointer, and returns
    /// once its unit runs. The shell keeps it apart from any game, of which one at most is in
    /// front. Whatever fails, what is in the staging directory is worth nothing.
    pub async fn open_installer(&self, installation: Installation<'_>) -> Result<OpenInstaller> {
        let unit = UnitName::generate_installation();
        let files = installation.files()?;
        let properties = installation
            .plan(&unit, &files, true, self.paths())?
            .properties();
        let context = self
            .security_context(ProgramKind::WithPointer, installation.engine, &unit)
            .await?;
        let mut abandoned = AbandonedUnit::new(self, &unit);
        let started = self.start_unit(&unit, &properties, Some(context)).await;
        if started.is_err() {
            self.end_unit(&unit).await;
        }
        abandoned.unit = None;
        Ok(OpenInstaller(Arc::new(started?)))
    }

    /// Has the program of a recipe prepare the player's files. `progress`, `cancelled` and a
    /// failure are those of [`install`](Self::install), but for a program that refuses the
    /// files, with [`Error::PreparationRefused`].
    pub async fn prepare(
        &self,
        preparation: Preparation<'_>,
        mut progress: impl FnMut(u32),
        cancelled: impl Future<Output = ()>,
    ) -> Result<()> {
        let Preparation {
            engine,
            content,
            content_dir,
        } = preparation;
        let setup = content_dir.join(SETUP_DIR);
        let content_dir = absolute_utf8(content_dir)?;
        let (program, command) = engine
            .prepare_command(absolute_utf8(content)?, content_dir)
            .ok_or_else(|| Error::PreparesNothing(engine.id().to_owned()))?;
        let exit = self
            .run_installation(
                InstallationPlan {
                    unit: &UnitName::generate_installation(),
                    program,
                    command,
                    engine: None,
                    files: &[],
                    content_dir: Some(content_dir),
                    staging_dir: absolute_utf8(&setup)?,
                    address_families: address_families(SystemId::Native),
                    is_shown: false,
                    paths: self.paths(),
                },
                |text| tell(text, &mut progress),
                cancelled,
            )
            .await?;
        match exit {
            Exit::Normal => Ok(()),
            Exit::Crashed(Termination::Status(REFUSED)) => {
                let mut output = Vec::new();
                File::open(setup.join(REFUSAL))?
                    .take(REFUSAL_LIMIT)
                    .read_to_end(&mut output)?;
                let output = String::from_utf8_lossy(&output).into_owned();
                Err(Error::PreparationRefused(output))
            }
            exit => Err(Error::InstallationFailed(exit)),
        }
    }

    /// Unpacks an archive in a unit that sees nothing else, with the programs of the image.
    /// `cancelled` and a failure are those of [`install`](Self::install).
    pub async fn unpack(
        &self,
        unpacking: Unpacking<'_>,
        cancelled: impl Future<Output = ()>,
    ) -> Result<()> {
        let Unpacking {
            archive,
            format,
            directory,
        } = unpacking;
        let archive = absolute_utf8(archive)?;
        let directory = absolute_utf8(directory)?;
        let command = format.command(installer_path(archive), directory.to_owned());
        let exit = self
            .run_installation(
                InstallationPlan {
                    unit: &UnitName::generate_installation(),
                    program: command[0].clone().as_str(),
                    command,
                    engine: None,
                    files: &[archive],
                    content_dir: None,
                    staging_dir: directory,
                    address_families: &["AF_UNIX"],
                    is_shown: false,
                    paths: self.paths(),
                },
                |_| {},
                cancelled,
            )
            .await?;
        match exit {
            Exit::Normal => Ok(()),
            exit => Err(Error::InstallationFailed(exit)),
        }
    }

    /// Runs an installation unit to its end, and calls `status` with each text it reports.
    async fn run_installation(
        &self,
        plan: InstallationPlan<'_>,
        mut status: impl FnMut(&str),
        cancelled: impl Future<Output = ()>,
    ) -> Result<Exit> {
        let unit = plan.unit;
        let properties = plan.properties();
        let mut abandoned = AbandonedUnit::new(self, unit);
        let run = async {
            let handle = self.start_unit(unit, &properties, None).await?;
            let mut texts = pin!(handle.status_texts().await?);
            let mut ended = pin!(handle.ended());
            loop {
                match future::select(texts.next(), ended.as_mut()).await {
                    Either::Left((Some(text), _)) => status(&text),
                    Either::Left((None, _)) => return Err(Error::ManagerGone),
                    Either::Right((exit, _)) => return exit,
                }
            }
        };
        let outcome = match future::select(pin!(run), pin!(cancelled)).await {
            Either::Left((exit, _)) => exit,
            Either::Right(_) => Err(Error::Cancelled),
        };
        if outcome.is_err() {
            self.end_unit(unit).await;
        }
        abandoned.unit = None;
        outcome
    }
}
