//! Runs the installers of Windows games, each in a unit of its own, for the
//! library, which imports the games they leave.

use std::time::Duration;

use hearth_games::{Engine, Engines, Error, Games, Installation, SystemId};
use hearth_library::{InstallerFailed, InstallerRun, InstallerRunner};
use tracing::{error, info, warn};

/// Between two looks at whether the import still wants the installer.
const STOP_INTERVAL: Duration = Duration::from_millis(200);

pub struct Installers {
    games: Games,
    engine: Engine,
}

impl Installers {
    /// None when the engine for Windows games installs none.
    pub fn new(games: Games, engines: &Engines) -> Option<Self> {
        let engine = engines.for_system(SystemId::Pc)?;
        engine.installs().then(|| Self {
            games,
            engine: engine.clone(),
        })
    }
}

impl InstallerRunner for Installers {
    fn run(
        &self,
        run: InstallerRun<'_>,
        progress: &mut dyn FnMut(u32),
        is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), InstallerFailed> {
        let installation = Installation {
            engine: &self.engine,
            kind: run.kind,
            installer: run.installer,
            files: run.files,
            staging_dir: run.staging_dir,
        };
        let stopped = async {
            while !is_stopped() {
                async_io::Timer::after(STOP_INTERVAL).await;
            }
        };
        let installed = async_io::block_on(self.games.install(installation, progress, stopped));
        installed.map_err(|error| {
            match error {
                Error::Cancelled => info!("an installer was stopped"),
                Error::InstallerRefused => warn!("an installer failed, or asked for something"),
                error => error!(%error, "cannot run an installer"),
            }
            InstallerFailed
        })
    }
}
