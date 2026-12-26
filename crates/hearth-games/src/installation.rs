//! Installing a game, or a part of one, in a unit of its own.

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::pin::pin;

use futures_util::StreamExt;
use futures_util::future::{self, Either};

use crate::games::{AbandonedUnit, Error, Games, Result, absolute_utf8};
use crate::manifest::InstallerKind;
use crate::unit::{
    InstallationPlan, Network, Termination, UnitName, address_families, installer_path,
};
use crate::{Engine, Exit, SystemId};

/// Exit status of an engine whose installer failed or waits for an answer, or whose program
/// refused the player's files.
const REFUSED: i32 = 3;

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
        let Installation {
            engine,
            kind,
            installer,
            files,
            staging_dir,
        } = installation;
        let staging_dir = absolute_utf8(staging_dir)?;
        let files = files
            .iter()
            .map(|file| absolute_utf8(file))
            .collect::<Result<Vec<_>>>()?;
        let installer = installer_path(absolute_utf8(installer)?);
        let (program, command) = engine
            .install_command(kind, &installer, staging_dir)
            .ok_or_else(|| Error::InstallsNothing(engine.id().to_owned()))?;
        let termination = self
            .run_installation(
                InstallationPlan {
                    unit: &UnitName::generate_installation(),
                    program,
                    command,
                    engine: Some(engine.id()),
                    files: &files,
                    content_dir: None,
                    staging_dir,
                    network: Network::Apart(address_families(SystemId::Pc)),
                    file_limit: None,
                    paths: self.paths(),
                },
                |text| tell(text, &mut progress),
                cancelled,
            )
            .await?;
        match Exit::from(termination) {
            Exit::Normal => Ok(()),
            Exit::Crashed(Termination::Status(REFUSED)) => Err(Error::InstallerRefused),
            exit => Err(Error::InstallationFailed(exit)),
        }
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
        let termination = self
            .run_installation(
                InstallationPlan {
                    unit: &UnitName::generate_installation(),
                    program,
                    command,
                    engine: None,
                    files: &[],
                    content_dir: Some(content_dir),
                    staging_dir: absolute_utf8(&setup)?,
                    network: Network::Apart(address_families(SystemId::Native)),
                    file_limit: None,
                    paths: self.paths(),
                },
                |text| tell(text, &mut progress),
                cancelled,
            )
            .await?;
        match Exit::from(termination) {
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
        let termination = self
            .run_installation(
                InstallationPlan {
                    unit: &UnitName::generate_installation(),
                    program: command[0].clone().as_str(),
                    command,
                    engine: None,
                    files: &[archive],
                    content_dir: None,
                    staging_dir: directory,
                    network: Network::Apart(&["AF_UNIX"]),
                    file_limit: None,
                    paths: self.paths(),
                },
                |_| {},
                cancelled,
            )
            .await?;
        match Exit::from(termination) {
            Exit::Normal => Ok(()),
            exit => Err(Error::InstallationFailed(exit)),
        }
    }

    /// Runs an installation unit to its end, and calls `status` with each text it reports.
    pub(crate) async fn run_installation(
        &self,
        plan: InstallationPlan<'_>,
        mut status: impl FnMut(&str),
        cancelled: impl Future<Output = ()>,
    ) -> Result<Termination> {
        let unit = plan.unit;
        let properties = plan.properties();
        let mut abandoned = AbandonedUnit::new(self, unit);
        let run = async {
            let handle = self.start_unit(unit, &properties, None).await?;
            let mut texts = pin!(handle.status_texts().await?);
            let mut terminated = pin!(handle.terminated());
            loop {
                match future::select(texts.next(), terminated.as_mut()).await {
                    Either::Left((Some(text), _)) => status(&text),
                    Either::Left((None, _)) => return Err(Error::ManagerGone),
                    Either::Right((termination, _)) => return termination,
                }
            }
        };
        let outcome = match future::select(pin!(run), pin!(cancelled)).await {
            Either::Left((termination, _)) => termination,
            Either::Right(_) => Err(Error::Cancelled),
        };
        if outcome.is_err() {
            self.end_unit(unit).await;
        }
        abandoned.unit = None;
        outcome
    }
}
