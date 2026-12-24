//! Installing a game in a unit of its own.

use std::path::{Path, PathBuf};
use std::pin::pin;

use futures_util::StreamExt;
use futures_util::future::{self, Either};

use crate::games::{AbandonedUnit, Error, Games, Result, absolute_utf8};
use crate::manifest::InstallerKind;
use crate::unit::{InstallationPlan, Termination, UnitName, installer_path};
use crate::{Engine, Exit};

/// Exit status of an engine whose installer failed or waits for an answer.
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
        let unit = UnitName::generate_installation();
        let properties = InstallationPlan {
            unit: &unit,
            program,
            command,
            engine: engine.id(),
            files: &files,
            staging_dir,
            paths: self.paths(),
        }
        .properties();

        let mut abandoned = AbandonedUnit::new(self, &unit);
        let run = async {
            let handle = self.start_unit(&unit, &properties, None).await?;
            let mut texts = pin!(handle.status_texts().await?);
            let mut ended = pin!(handle.ended());
            loop {
                match future::select(texts.next(), ended.as_mut()).await {
                    Either::Left((Some(text), _)) => {
                        if let Ok(thousandths) = text.parse() {
                            progress(thousandths);
                        }
                    }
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
            self.end_unit(&unit).await;
        }
        abandoned.unit = None;
        match outcome? {
            Exit::Normal => Ok(()),
            Exit::Crashed(Termination::Status(REFUSED)) => Err(Error::InstallerRefused),
            exit => Err(Error::InstallationFailed(exit)),
        }
    }
}
