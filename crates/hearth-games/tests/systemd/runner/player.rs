//! An engine that the player brought, whose program knows nothing of Hearth.

use std::collections::HashMap;
use std::fs::{self, Permissions};
use std::future;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use hearth_games::{
    ENGINE_MANIFEST, Engines, Exit, Game, GameId, GameState, Games, Launch, PausedSave,
    PictureSettings, PlayerEngineDirs, PlayerEngines, Recovered, Termination,
};

use super::windows::{PLAY_LIMIT, START_LIMIT, wait_for};
use super::{Run, fail, finds_all, program_settings, within};

/// The id of the engine.
pub(super) const ENGINE_ID: &str = "runner";

/// What `catatonit` makes of the signal that ended the program: 128 and its number.
const CRASHED: Exit = Exit::Crashed(Termination::Status(139));

impl Run {
    pub(super) async fn player_engines(&mut self) {
        let engines = match self.install_player_engine() {
            Ok(engines) => engines,
            Err(error) => return self.record("player-engine-start", Err(error)),
        };

        match self.start_player_engine(&engines, "play").await {
            Ok((game, save_dir)) => {
                self.record("player-engine-start", Ok(()));
                let surroundings = finds_all(&save_dir.join("faults")).await;
                self.record("player-engine-surroundings", surroundings);
                let played = save_dir.join("played");
                let paused = async {
                    wait_for(&played).await?;
                    self.freeze_and_resume(&game, &played, PausedSave::Unanswered)
                        .await
                }
                .await;
                self.record("player-engine-pause", paused);
                let stopped = async {
                    let game = self.find_paused(&game).await?;
                    self.stop_normally(&game).await?;
                    match save_dir.join("told").exists() {
                        true => Ok(()),
                        false => Err("the program was not told to end".to_owned()),
                    }
                }
                .await;
                self.record("player-engine-stop", stopped);
            }
            Err(error) => {
                self.record("player-engine-start", Err(error));
                self.block(&[
                    "player-engine-surroundings",
                    "player-engine-pause",
                    "player-engine-stop",
                ]);
            }
        }
        self.clean_up();

        let crashed = async {
            let (game, _) = self.start_player_engine(&engines, "crash").await?;
            match within(PLAY_LIMIT, game.ended()).await?.map_err(fail)? {
                CRASHED => self.no_unit_left(),
                exit => Err(format!("exit {exit:?}")),
            }
        }
        .await;
        self.record("player-engine-crash", crashed);
        self.clean_up();
    }

    /// Puts the engine and another beside it where the console keeps them, and loads them.
    fn install_player_engine(&self) -> Result<Engines, String> {
        let dirs = PlayerEngineDirs {
            engines: self.root.join("engines"),
            data: self.root.join("engine-data"),
        };
        let install = || -> std::io::Result<()> {
            let engine = dirs.engines.join(ENGINE_ID);
            let program = engine.join("bin/run");
            fs::create_dir_all(engine.join("bin"))?;
            fs::write(
                engine.join(ENGINE_MANIFEST),
                include_str!("player/engine.toml"),
            )?;
            fs::write(&program, include_str!("player/run.sh"))?;
            fs::set_permissions(&program, Permissions::from_mode(0o755))?;
            fs::create_dir_all(dirs.engines.join("other"))?;
            fs::create_dir_all(dirs.data.join("other"))
        };
        install().map_err(fail)?;
        let shipped = Engines::default();
        let player = PlayerEngines::load(&dirs, &shipped, &[], HashMap::new()).map_err(fail)?;
        Ok(shipped.with_player_engines(player))
    }

    /// Starts a game that holds `content`: the game, and its save directory.
    async fn start_player_engine(
        &self,
        engines: &Engines,
        content: &str,
    ) -> Result<(Game, PathBuf), String> {
        let system = "x-example".parse().map_err(fail)?;
        let engine = engines
            .for_system(system)
            .ok_or_else(|| format!("refused: {:?}", engines.player_engines().refused()))?;
        let game = self.root.join(format!("player-{content}.exa"));
        let save_dir = self.root.join(format!("player-{content}-save"));
        fs::write(&game, content).map_err(fail)?;
        fs::create_dir(&save_dir).map_err(fail)?;
        let launch = Launch {
            engine,
            system,
            game: GameId::of_file(&game).map_err(fail)?,
            profile: self.profile,
            content: &game,
            content_dir: None,
            installed: false,
            save_dir: &save_dir,
            picture: PictureSettings::default(),
            vibration: true,
            gpu_power: None,
            program: &program_settings(),
            app: None,
        };
        let start = self.games.start(launch, future::pending());
        let game = within(START_LIMIT, start).await?.map_err(fail)?;
        Ok((game, save_dir))
    }

    /// Pauses `game`, then finds it again as a shell that starts does.
    async fn find_paused(&self, game: &Game) -> Result<Game, String> {
        self.pause_with(game, PausedSave::Unanswered).await?;
        let games = Games::connect(&self.player_data).await.map_err(fail)?;
        let recovered = within(START_LIMIT, games.recover()).await?.map_err(fail)?;
        let [Recovered::Paused(found, PausedSave::Unanswered)] = recovered.as_slice() else {
            return Err(format!("recovered {recovered:?}"));
        };
        self.expect_state(found, GameState::Frozen).await?;
        Ok(found.clone())
    }
}
