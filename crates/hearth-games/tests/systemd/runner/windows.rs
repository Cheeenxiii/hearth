//! Windows games, run by the engine of the image: `tests/windows/` says what the test game
//! writes.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hearth_games::{
    Engine, Engines, Exit, Game, GameId, GameState, Launch, PausedSave, PictureSettings, SystemId,
    Termination,
};

use super::{Outcome, Run, fail, program_settings, within};

/// Where the image has the manifests of its engines.
pub(super) const ENGINES_DIR: &str = "/usr/share/hearth/engines";

/// Time for a start; the first prepares the Windows environment.
pub(super) const START_LIMIT: Duration = Duration::from_secs(120);

/// Time for the game to draw its window and write its first saves.
pub(super) const PLAY_LIMIT: Duration = Duration::from_secs(60);

/// The status of `hearth-pc` after a crash.
const CRASHED: Exit = Exit::Crashed(Termination::Status(3));

/// The files of a started game.
struct Files {
    content_dir: PathBuf,
    save_dir: PathBuf,
}

impl Files {
    /// What the game wrote beside its program.
    fn picture(&self) -> PathBuf {
        hearth_test_save::windows_picture(&self.save_dir)
    }

    /// What the game wrote in the directory Windows gives programs for their data.
    fn data(&self, name: &str) -> PathBuf {
        hearth_test_save::windows_data(&self.save_dir, name)
    }
}

impl Run {
    pub(super) async fn windows_games(&mut self, program: &Path) {
        let engines = match Engines::load(Path::new(ENGINES_DIR)) {
            Ok(engines) => engines,
            Err(error) => return self.record("windows-start", Err(fail(error))),
        };
        let Some(engine) = engines.for_system(SystemId::Pc) else {
            let missing = format!("no engine for Windows games in {ENGINES_DIR}");
            return self.record("windows-start", Err(missing));
        };

        match self.start_windows(engine, program, "game.exe").await {
            Ok((game, files)) => {
                self.record("windows-start", Ok(()));
                let saves = async {
                    wait_for(&files.picture()).await?;
                    wait_for(&files.data("played")).await?;
                    let content = fs::read_dir(&files.content_dir).map_err(fail)?.count();
                    if content != 1 {
                        return Err(format!("{content} files beside the program"));
                    }
                    Ok(())
                }
                .await;
                self.record("windows-saves", saves);
                // Written before the window is there.
                let loopback = if files.data("loopback").exists() {
                    Ok(())
                } else {
                    Err("no message came back through the local address".to_owned())
                };
                self.record("windows-loopback", loopback);
                let paused = self
                    .freeze_and_resume(&game, &files.data("played"), PausedSave::Written)
                    .await;
                self.record("windows-pause", paused);
                let stopped = self.stop_normally(&game).await;
                self.record("windows-stop", stopped);
            }
            Err(error) => {
                self.record("windows-start", Err(error));
                self.block(&[
                    "windows-saves",
                    "windows-loopback",
                    "windows-pause",
                    "windows-stop",
                ]);
            }
        }
        self.clean_up();

        let crashed = async {
            let (game, _) = self.start_windows(engine, program, "crash.exe").await?;
            match within(PLAY_LIMIT, game.ended()).await?.map_err(fail)? {
                CRASHED => self.no_unit_left(),
                exit => Err(format!("exit {exit:?}")),
            }
        }
        .await;
        self.record("windows-crash", crashed);
        self.clean_up();
    }

    /// Starts a copy of `program` called `name`, alone in its directory.
    async fn start_windows(
        &self,
        engine: &Engine,
        program: &Path,
        name: &str,
    ) -> Result<(Game, Files), String> {
        let files = Files {
            content_dir: self.root.join(format!("windows-{name}")),
            save_dir: self.root.join(format!("windows-{name}-save")),
        };
        for directory in [&files.content_dir, &files.save_dir] {
            fs::create_dir(directory).map_err(fail)?;
        }
        let content = files.content_dir.join(name);
        fs::copy(program, &content).map_err(fail)?;
        let launch = Launch {
            engine,
            system: SystemId::Pc,
            game: GameId::of_file(&content).map_err(fail)?,
            profile: self.profile,
            content: &content,
            content_dir: Some(&files.content_dir),
            installed: false,
            save_dir: &files.save_dir,
            picture: PictureSettings::default(),
            vibration: true,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program_settings(),
            app: None,
        };
        let start = self.games.start(launch, std::future::pending());
        let game = within(START_LIMIT, start).await?.map_err(fail)?;
        Ok((game, files))
    }

    /// The freeze is the pause of a program: it plays no further, then goes on. It writes to
    /// the file `played` as it plays. The pause reports `save`.
    pub(super) async fn freeze_and_resume(
        &self,
        game: &Game,
        played: &Path,
        save: PausedSave,
    ) -> Outcome {
        let ticks = || Ok::<_, String>(fs::metadata(played).map_err(fail)?.len());
        self.pause_with(game, save).await?;
        self.expect_state(game, GameState::Frozen).await?;
        let paused_at = ticks()?;
        async_io::Timer::after(Duration::from_secs(2)).await;
        let now = ticks()?;
        if now != paused_at {
            return Err(format!("played from {paused_at} to {now} while paused"));
        }
        game.resume(None).await.map_err(fail)?;
        self.expect_state(game, GameState::Running).await?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while ticks()? == paused_at {
            if Instant::now() > deadline {
                return Err("the game did not go on".to_owned());
            }
            async_io::Timer::after(Duration::from_millis(100)).await;
        }
        Ok(())
    }
}

pub(super) async fn wait_for(path: &Path) -> Outcome {
    let deadline = Instant::now() + PLAY_LIMIT;
    while !path.exists() {
        if Instant::now() > deadline {
            return Err(format!("{} was not written", path.display()));
        }
        async_io::Timer::after(Duration::from_millis(200)).await;
    }
    Ok(())
}
