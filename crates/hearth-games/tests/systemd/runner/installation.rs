//! The checks of installation units.

use std::cell::Cell;
use std::fs;
use std::future::{self, Future};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use hearth_games::{
    Engine, Error, Exit, Fetch, Installation, InstallerKind, Packed, Termination, Unpacking,
};

use super::{ENGINE_ID, Outcome, Run, fail, within};
use crate::installer::{FILES_SEEN, LOCALE_SEEN, PROGRESS};
use crate::server::{QUEST, Server};

/// More than an installation of the probe takes, start and end included.
const PATIENCE: Duration = Duration::from_secs(10);

/// What a server gave.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Given {
    File,
    Nothing,
    NoAnswer,
}

fn run(command: &mut Command) -> Outcome {
    let status = command.status().map_err(fail)?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{command:?} failed: {status}"))
    }
}

impl Run {
    pub(super) async fn installations(&mut self) {
        let outcome = self.installed().await;
        self.record("installation", outcome);
        let outcome = self.refused().await;
        self.record("installation-refused", outcome);
        let outcome = self.cancelled().await;
        self.record("installation-cancelled", outcome);
        let outcome = self.left_behind().await;
        self.record("installation-left-behind", outcome);
        let outcome = self.unpacked().await;
        self.record("unpacking", outcome);
        let outcome = self.unanswered().await;
        self.record("fetching-without-an-answer", outcome);
        let outcome = self.fetched().await;
        self.record("fetching", outcome);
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

    /// Has a download reach a server on this machine, which hangs up or says nothing.
    async fn unanswered(&self) -> Outcome {
        let directory = self.root.join("unanswered");
        fs::create_dir_all(&directory).map_err(fail)?;
        let file = directory.join("quest");
        for hangs_up in [true, false] {
            let server = TcpListener::bind("127.0.0.1:0").map_err(fail)?;
            let fetch = Fetch {
                url: &format!("https://{}/quest", server.local_addr().map_err(fail)?),
                file: &file,
                limit: 9,
            };
            let reached = blocking::unblock(move || server.accept());
            let mut client = None;
            let cancelled = async {
                client = reached.await.ok();
                if hangs_up {
                    client = None;
                    future::pending().await
                }
            };
            match within(PATIENCE, self.games.fetch(fetch, cancelled)).await? {
                Err(Error::Unreachable) if hangs_up => {}
                Err(Error::Cancelled) if !hangs_up => {}
                other => return Err(format!("hangs up: {hangs_up}, gave {other:?}")),
            }
            self.no_unit_left()?;
        }
        Ok(())
    }

    /// Downloads files from a server that the units trust.
    async fn fetched(&self) -> Outcome {
        let server = Server::start().map_err(fail)?;
        let directory = self.root.join("fetching");
        fs::create_dir_all(&directory).map_err(fail)?;
        let certificate = directory.join("certificate.pem");
        fs::write(&certificate, &server.certificate).map_err(fail)?;
        let trusted = format!("CURL_CA_BUNDLE={}", certificate.display());
        run(Command::new("systemctl").args(["--user", "set-environment", &trusted]))?;
        let outcome = self.fetched_from(&server, &directory).await;
        run(Command::new("systemctl").args(["--user", "unset-environment", "CURL_CA_BUNDLE"]))?;
        outcome
    }

    async fn fetched_from(&self, server: &Server, directory: &Path) -> Outcome {
        const LIMIT: u64 = QUEST.len() as u64;
        let file = &directory.join("quest");
        let whole = Some(QUEST);
        const RESUMED: Option<&str> = Some("THE quest");
        const START: Option<&str> = Some("THE ");
        // The address, what is there before, the limit, the outcome and what is there after.
        for (path, before, limit, expected, after) in [
            ("/quest", None, LIMIT, Given::File, whole),
            ("/moved", None, LIMIT, Given::File, whole),
            ("/quest", START, LIMIT, Given::File, RESUMED),
            ("/whole", START, LIMIT, Given::File, whole),
            ("/quest", Some("the lost quest"), LIMIT, Given::File, whole),
            // It is whole, and shorter than it may be.
            ("/quest", whole, LIMIT + 1, Given::File, whole),
            ("/whole", whole, LIMIT + 1, Given::File, whole),
            ("/quest", None, LIMIT - 1, Given::Nothing, None),
            ("/quest", START, LIMIT - 1, Given::Nothing, None),
            ("/endless", None, LIMIT, Given::Nothing, None),
            ("/plain", None, LIMIT, Given::Nothing, None),
            ("/missing", START, LIMIT, Given::Nothing, START),
            ("/nowhere", START, LIMIT, Given::Nothing, START),
            ("/nowhere", None, LIMIT, Given::Nothing, None),
            ("/explained", START, LIMIT, Given::Nothing, START),
            ("/explained", None, LIMIT, Given::Nothing, None),
            ("/busy", START, LIMIT, Given::NoAnswer, START),
            ("/cut", None, LIMIT, Given::NoAnswer, START),
        ] {
            let case = format!("{path} over {before:?}, of at most {limit} bytes");
            match before {
                Some(before) => fs::write(file, before).map_err(fail)?,
                None if file.exists() => fs::remove_file(file).map_err(fail)?,
                None => {}
            }
            let url = server.address(path);
            let fetch = Fetch {
                url: &url,
                file,
                limit,
            };
            let fetched = within(PATIENCE, self.games.fetch(fetch, future::pending())).await?;
            let given = match &fetched {
                Ok(()) => Given::File,
                Err(Error::NotGiven) => Given::Nothing,
                Err(Error::Unreachable) => Given::NoAnswer,
                Err(error) => return Err(format!("{case}: {error}")),
            };
            let there = fs::read_to_string(file).ok();
            if (given, there.as_deref()) != (expected, after) {
                return Err(format!("{case}: {fetched:?}, with {there:?} there"));
            }
            let left = fs::read_dir(directory).map_err(fail)?.count();
            if left != 1 + usize::from(after.is_some()) {
                return Err(format!("{case}: {left} files are in the directory"));
            }
            self.no_unit_left()?;
        }
        Ok(())
    }

    /// Runs the probe with `options` as an installer of two files, in a directory that holds
    /// a third, and gives `progress` what it says.
    async fn install(
        &self,
        options: &[&str],
        progress: impl FnMut(u32),
        cancelled: impl Future<Output = ()>,
    ) -> Result<PathBuf, Error> {
        let drive = self.root.join("drive");
        let staging_dir = self.root.join("staging");
        fs::create_dir_all(&drive)?;
        fs::create_dir_all(&staging_dir)?;
        let files = ["quest: 100%.msi", "quest.cab", "private.txt"].map(|name| drive.join(name));
        for file in &files {
            fs::write(file, "probe")?;
        }
        let engine = self.installing_engine(options)?;
        let installation = Installation {
            engine: &engine,
            kind: InstallerKind::Msi,
            installer: &files[0],
            files: &files[..2],
            staging_dir: &staging_dir,
        };
        self.games
            .install(installation, progress, cancelled)
            .await?;
        Ok(staging_dir)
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
        let manifest = format!("systems = [\"pc\"]\nexec = [{exe:?}]\ninstall = {install:?}\n");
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
        self.no_unit_left()
    }

    async fn refused(&self) -> Outcome {
        let install = async |status| {
            self.install(&["--exit", status], |_| (), future::pending())
                .await
        };
        match within(PATIENCE, install("3")).await? {
            Err(Error::InstallerRefused) => {}
            other => return Err(format!("a refusal gave {other:?}")),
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
