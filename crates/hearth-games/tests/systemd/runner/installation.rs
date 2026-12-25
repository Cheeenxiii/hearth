//! The checks of installation units.

use std::cell::Cell;
use std::fs;
use std::future::{self, Future};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use hearth_games::{
    Engine, Error, Exit, Installation, InstallerKind, Packed, Termination, Unpacking,
};

use super::{ENGINE_ID, Outcome, Run, fail, within};
use crate::installer::{DISPLAY_REACHED, FILES_SEEN, GAME_FILE, GAME_SEEN, LOCALE_SEEN, PROGRESS};

/// More than an installation of the probe takes, start and end included.
const PATIENCE: Duration = Duration::from_secs(10);

fn run(command: &mut Command) -> Outcome {
    let status = command.status().map_err(fail)?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{command:?} failed: {status}"))
    }
}

/// An installer of the first two of `files`.
fn installation<'a>(
    engine: &'a Engine,
    files: &'a [PathBuf; 3],
    staging_dir: &'a Path,
) -> Installation<'a> {
    Installation {
        engine,
        kind: InstallerKind::Msi,
        installer: &files[0],
        files: &files[..2],
        staging_dir,
        content_dir: None,
    }
}

impl Run {
    pub(super) async fn installations(&mut self) {
        let outcome = self.installed().await;
        self.record("installation", outcome);
        let outcome = self.updated().await;
        self.record("installation-update", outcome);
        let outcome = self.refused().await;
        self.record("installation-refused", outcome);
        let outcome = self.cancelled().await;
        self.record("installation-cancelled", outcome);
        let outcome = self.left_behind().await;
        self.record("installation-left-behind", outcome);
        let outcome = self.opened().await;
        self.record("installation-opened", outcome);
        let outcome = self.unpacked().await;
        self.record("unpacking", outcome);
        self.clean_up();
    }

    /// Unpacks a tar archive and a file system, and refuses a file that is neither.
    async fn unpacked(&self) -> Outcome {
        const START: u64 = 4096;
        let packed = self.root.join("packed");
        let work = self.root.join("unpacking");
        fs::create_dir_all(&packed).map_err(fail)?;
        fs::create_dir_all(&work).map_err(fail)?;
        fs::write(packed.join("quest.dat"), "quest").map_err(fail)?;
        let (tar, squash_fs) = (work.join("quest.tar.xz"), work.join("quest.AppImage"));
        run(Command::new("bsdtar")
            .args(["--create", "--auto-compress", "--file"])
            .arg(&tar)
            .arg("--directory")
            .arg(&packed)
            .arg("."))?;
        run(Command::new("mksquashfs")
            .arg(&packed)
            .arg(&squash_fs)
            .args(["-quiet", "-no-progress", "-offset", &START.to_string()]))?;
        for (archive, format) in [
            (&tar, Packed::Archive),
            (&squash_fs, Packed::SquashFs { offset: START }),
        ] {
            let directory = archive.with_extension("d");
            fs::create_dir(&directory).map_err(fail)?;
            let unpacking = Unpacking {
                archive,
                format,
                directory: &directory,
            };
            let unpack = self.games.unpack(unpacking, future::pending());
            within(PATIENCE, unpack).await?.map_err(fail)?;
            if fs::read(directory.join("quest.dat")).map_err(fail)? != b"quest" {
                return Err(format!("{format:?} was not unpacked"));
            }
        }
        let unpacking = Unpacking {
            archive: &packed.join("quest.dat"),
            format: Packed::Archive,
            directory: &work,
        };
        let unpack = self.games.unpack(unpacking, future::pending());
        match within(PATIENCE, unpack).await? {
            Err(Error::InstallationFailed(_)) => self.no_unit_left(),
            other => Err(format!("a file that is no archive gave {other:?}")),
        }
    }

    /// Runs the probe with `options` as an installer of two files, in a directory that holds
    /// a third, and gives `progress` what it says.
    async fn install(
        &self,
        options: &[&str],
        progress: impl FnMut(u32),
        cancelled: impl Future<Output = ()>,
    ) -> Result<PathBuf, Error> {
        let (engine, files, staging_dir) = self.installer(options)?;
        let installation = installation(&engine, &files, &staging_dir);
        self.games
            .install(installation, progress, cancelled)
            .await?;
        Ok(staging_dir)
    }

    /// The probe as an engine that installs, with `options`, the files of its installer and
    /// its staging directory.
    fn installer(&self, options: &[&str]) -> Result<(Engine, [PathBuf; 3], PathBuf), Error> {
        let drive = self.root.join("drive");
        let staging_dir = self.root.join("staging");
        fs::create_dir_all(&drive)?;
        fs::create_dir_all(&staging_dir)?;
        let files = ["quest: 100%.msi", "quest.cab", "private.txt"].map(|name| drive.join(name));
        for file in &files {
            fs::write(file, "probe")?;
        }
        Ok((self.installing_engine(options)?, files, staging_dir))
    }

    /// An engine that runs no game, only the probe as an installer, with `options`.
    fn installing_engine(&self, options: &[&str]) -> Result<Engine, Error> {
        let exe = self.exe.display().to_string();
        let mut install = vec![exe.as_str(), "install"];
        install.extend(options);
        install.extend([
            "--kind",
            "{installer_kind}",
            "--staging-dir",
            "{staging_dir}",
            "{installer}",
        ]);
        let mut update = install.clone();
        update.extend(["--content-dir", "{content_dir}"]);
        let manifest = format!(
            "systems = [\"pc\"]\nexec = [{exe:?}]\ninstall = {install:?}\nupdate = {update:?}\n"
        );
        Engine::parse(ENGINE_ID, &manifest).map_err(|error| std::io::Error::other(error).into())
    }

    async fn installed(&self) -> Outcome {
        let locale = "fr_FR.UTF-8";
        self.games.set_locale(locale).await.map_err(fail)?;
        let install = self.install(&["--exit", "0"], |_| (), future::pending());
        let staging_dir = within(PATIENCE, install).await?.map_err(fail)?;
        let seen = fs::read_to_string(staging_dir.join(FILES_SEEN)).map_err(fail)?;
        if seen != "quest.cab\nquest: 100%.msi" {
            return Err(format!("the installer saw {seen:?}"));
        }
        let seen = fs::read_to_string(staging_dir.join(LOCALE_SEEN)).map_err(fail)?;
        if seen != locale {
            return Err(format!("the installer has the locale {seen:?}"));
        }
        if staging_dir.join(DISPLAY_REACHED).exists() {
            return Err("an unattended installer reaches the display".to_owned());
        }
        self.no_unit_left()
    }

    /// Runs the probe as an installer over a game, which it reads and cannot write.
    async fn updated(&self) -> Outcome {
        let content_dir = self.root.join("games/quest/setup");
        fs::create_dir_all(&content_dir).map_err(fail)?;
        fs::write(content_dir.join(GAME_FILE), "quest").map_err(fail)?;
        let (engine, files, staging_dir) = self.installer(&["--exit", "0"]).map_err(fail)?;
        let installation = Installation {
            content_dir: Some(&content_dir),
            ..installation(&engine, &files, &staging_dir)
        };
        let update = self.games.install(installation, |_| (), future::pending());
        within(PATIENCE, update).await?.map_err(fail)?;
        let seen = fs::read_to_string(staging_dir.join(GAME_SEEN)).map_err(fail)?;
        if seen != "quest" {
            return Err(format!("the installer saw {seen:?} of the game"));
        }
        self.no_unit_left()
    }

    async fn refused(&self) -> Outcome {
        let install = async |status| {
            self.install(&["--exit", status], |_| (), future::pending())
                .await
        };
        match within(PATIENCE, install("3")).await? {
            Err(Error::InstallerFailed) => {}
            other => return Err(format!("a refusal gave {other:?}")),
        }
        match within(PATIENCE, install("5")).await? {
            Err(Error::InstallerAsks) => {}
            other => return Err(format!("a question gave {other:?}")),
        }
        match within(PATIENCE, install("1")).await? {
            Err(Error::InstallationFailed(Exit::Crashed(Termination::Status(1)))) => {}
            other => return Err(format!("a failure gave {other:?}")),
        }
        self.no_unit_left()
    }

    /// Runs an installer that does not end, until `then` ends, which starts once the installer
    /// has said how far it is.
    async fn endless(&self, then: impl Future<Output = ()>) -> Result<Error, String> {
        let said = Cell::new(0);
        let cancelled = async {
            while said.get() == 0 {
                async_io::Timer::after(Duration::from_millis(50)).await;
            }
            then.await;
        };
        let install = self.install(&[], |thousandths| said.set(thousandths), cancelled);
        match within(PATIENCE, install).await? {
            Ok(_) => Err("an endless installer ended".to_owned()),
            Err(_) if said.get() != PROGRESS => Err(format!("progress {}", said.get())),
            Err(error) => Ok(error),
        }
    }

    /// Opens an installer that ends by itself, then one that is frozen and closed.
    async fn opened(&self) -> Outcome {
        let open = async |options: &[&str]| {
            let (engine, files, staging_dir) = self.installer(options)?;
            let installation = installation(&engine, &files, &staging_dir);
            let opened = self.games.open_installer(installation).await?;
            Ok::<_, Error>((opened, staging_dir))
        };
        let (opened, staging_dir) = within(PATIENCE, open(&["--exit", "0"]))
            .await?
            .map_err(fail)?;
        within(PATIENCE, opened.ended()).await?.map_err(fail)?;
        if !staging_dir.join(DISPLAY_REACHED).exists() {
            return Err("the installer reached no display".to_owned());
        }

        let (opened, _) = within(PATIENCE, open(&[])).await?.map_err(fail)?;
        for frozen in [true, false, true] {
            let done = if frozen {
                opened.pause().await
            } else {
                opened.resume().await
            };
            done.map_err(fail)?;
            if self.frozen(opened.unit()).await? != frozen {
                return Err(format!("the unit is not frozen={frozen}"));
            }
        }
        opened.close().await.map_err(fail)?;
        match within(PATIENCE, opened.ended()).await? {
            Err(Error::InstallationFailed(Exit::Crashed(Termination::Signal(_)))) => {
                self.no_unit_left()
            }
            other => Err(format!("a closed installer gave {other:?}")),
        }
    }

    async fn cancelled(&self) -> Outcome {
        match self.endless(future::ready(())).await? {
            Error::Cancelled => self.no_unit_left(),
            error => Err(fail(error)),
        }
    }

    /// A shell that starts ends the installation of the one before.
    async fn left_behind(&self) -> Outcome {
        let recovery = async {
            if let Err(error) = self.games.recover().await {
                println!("recovery failed: {error}");
            }
            future::pending().await
        };
        match self.endless(recovery).await? {
            Error::InstallationFailed(Exit::Crashed(Termination::Signal(_))) => self.no_unit_left(),
            error => Err(fail(error)),
        }
    }
}
