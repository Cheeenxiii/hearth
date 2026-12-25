//! Runs the installers of Windows games, and for recipes unpacks what they
//! download and prepares the player's files, each in a unit of its own, for
//! the library.

use std::path::Path;
use std::time::Duration;

use hearth_games::{Engine, Engines, Error, Games, Installation, Preparation, SystemId, Unpacking};
use hearth_library::{
    InstallerFailed, InstallerRun, InstallerRunner, PreparationFailed, Preparer, UnpackFailed,
    Unpacker,
};
use tracing::{error, info, warn};

/// Between two looks at whether the import still wants the installer.
const STOP_INTERVAL: Duration = Duration::from_millis(200);

/// The same for a program whose writes are measured each time.
const MEASURE_INTERVAL: Duration = Duration::from_millis(100);

/// Completes once `is_stopped` is true.
async fn once(is_stopped: &dyn Fn() -> bool, interval: Duration) {
    while !is_stopped() {
        async_io::Timer::after(interval).await;
    }
}

pub struct Unpackers(pub Games);

impl Unpacker for Unpackers {
    fn unpack(
        &self,
        unpacking: Unpacking<'_>,
        is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), UnpackFailed> {
        let stopped = once(is_stopped, MEASURE_INTERVAL);
        async_io::block_on(self.0.unpack(unpacking, stopped)).map_err(|error| {
            warn!(%error, "an archive was not unpacked");
            UnpackFailed
        })
    }
}

pub struct Preparers {
    games: Games,
    engine: Engine,
}

impl Preparers {
    /// None when the engine for native programs prepares nothing.
    pub fn new(games: Games, engines: &Engines) -> Option<Self> {
        let engine = engines.for_system(SystemId::Native)?;
        engine.prepares().then(|| Self {
            games,
            engine: engine.clone(),
        })
    }
}

impl Preparer for Preparers {
    fn prepare(
        &self,
        content: &Path,
        content_dir: &Path,
        progress: &mut dyn FnMut(u32),
        is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), PreparationFailed> {
        let preparation = Preparation {
            engine: &self.engine,
            content,
            content_dir,
        };
        let stopped = once(is_stopped, MEASURE_INTERVAL);
        async_io::block_on(self.games.prepare(preparation, progress, stopped)).map_err(|error| {
            warn!(%error, "a program did not prepare the player's files");
            match error {
                Error::PreparationRefused(output) => PreparationFailed::Refused(output),
                _ => PreparationFailed::Failed,
            }
        })
    }
}

pub struct Installers {
    games: Games,
    engine: Engine,
}

impl Installers {
    /// None when the engine for Windows games installs none.
    pub fn new(games: Games, engines: &Engines) -> Option<Self> {
        let engine = engines.shipped_for(SystemId::Pc)?;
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
        let stopped = once(is_stopped, STOP_INTERVAL);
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
