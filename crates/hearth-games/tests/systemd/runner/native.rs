//! Native programs, run by the installed `hearth-native`.

use std::fs::{self, Permissions};
use std::future;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use hearth_games::{
    App, Engine, Engines, Error, Exit, Game, GameId, Launch, PictureSettings, Preparation,
    SystemId, Termination,
};

use super::windows::{ENGINES_DIR, PLAY_LIMIT, START_LIMIT, wait_for};
use super::{Outcome, Run, fail, program_settings, within};

/// What the image offers to programs.
const OFFERS: &str = include_str!("../../../../../protocols/recipe-offers.txt");

/// The status of `hearth-native` after a crash.
const CRASHED: Exit = Exit::Crashed(Termination::Status(3));

impl Run {
    /// `on_image` also checks what the image offers to programs.
    pub(super) async fn native_programs(&mut self, on_image: bool) {
        let engines = match Engines::load(Path::new(ENGINES_DIR)) {
            Ok(engines) => engines,
            Err(error) => return self.record("native-start", Err(fail(error))),
        };
        let Some(engine) = engines.for_system(SystemId::Native) else {
            let missing = format!("no engine for native programs in {ENGINES_DIR}");
            return self.record("native-start", Err(missing));
        };

        let program = include_str!("native/program.sh");
        match self.start_native(engine, "native", program, on_image).await {
            Ok((game, save_dir)) => {
                self.record("native-start", Ok(()));
                let surroundings = finds_all(&save_dir.join("home/faults")).await;
                self.record("native-surroundings", surroundings);
                let played = save_dir.join("program/played");
                let paused = async {
                    wait_for(&played).await?;
                    self.freeze_and_resume(&game, &played).await
                }
                .await;
                self.record("native-pause", paused);
                let stopped = self.stop_normally(&game).await;
                self.record("native-stop", stopped);
            }
            Err(error) => {
                self.record("native-start", Err(error));
                self.block(&["native-surroundings", "native-pause", "native-stop"]);
            }
        }
        self.clean_up();

        let crash = "#!/bin/sh\nsleep 1\nkill -s SEGV $$\n";
        let crashed = async {
            let (game, _) = self
                .start_native(engine, "native-crash", crash, false)
                .await?;
            match within(PLAY_LIMIT, game.ended()).await?.map_err(fail)? {
                CRASHED => self.no_unit_left(),
                exit => Err(format!("exit {exit:?}")),
            }
        }
        .await;
        self.record("native-crash", crashed);
        let prepared = self.prepared(engine).await;
        self.record("native-preparation", prepared);
        self.clean_up();
    }

    /// Has a program prepare a file it can only read, then refuse it.
    async fn prepared(&self, engine: &Engine) -> Outcome {
        let content_dir = self.root.join("native-preparation");
        let recipe = content_dir.join("recipe.toml");
        let setup = content_dir.join("setup");
        let prepare = async |script: &str| {
            let install = || -> std::io::Result<()> {
                install(&content_dir, script)?;
                fs::create_dir_all(content_dir.join("files/given"))?;
                fs::write(content_dir.join("files/given/original.exa"), "original")?;
                fs::create_dir(&setup)
            };
            install().map_err(fail)?;
            let preparation = Preparation {
                engine,
                content: &recipe,
                content_dir: &content_dir,
            };
            let prepare = self.games.prepare(preparation, |_| (), future::pending());
            within(START_LIMIT, prepare).await
        };
        let script = "#!/bin/sh\necho changed 2> /dev/null > \"$1\"\ncat \"$1\" > ~/prepared\n";
        prepare(script).await?.map_err(fail)?;
        let prepared = fs::read_to_string(setup.join("home/prepared")).map_err(fail)?;
        if prepared != "original" {
            return Err(format!("the program prepared {prepared:?}"));
        }
        fs::remove_dir_all(&setup).map_err(fail)?;
        match prepare("#!/bin/sh\necho 'not this file'\nexit 1\n").await? {
            Err(Error::PreparationRefused(why)) if why == "not this file" => self.no_unit_left(),
            other => Err(format!("a refusal gave {other:?}")),
        }
    }

    /// Installs the script `program` in the directory `name` and starts it: the
    /// game, and its save directory.
    async fn start_native(
        &self,
        engine: &Engine,
        name: &str,
        program: &str,
        on_image: bool,
    ) -> Result<(Game, PathBuf), String> {
        let content_dir = self.root.join(name);
        let save_dir = self.root.join(format!("{name}-save"));
        let recipe = content_dir.join("recipe.toml");
        let install = || -> std::io::Result<()> {
            install(&content_dir, program)?;
            fs::create_dir_all(&save_dir)?;
            if on_image {
                fs::write(content_dir.join("content/program/offers"), OFFERS)?;
            }
            Ok(())
        };
        install().map_err(fail)?;
        let launch = Launch {
            engine,
            system: SystemId::Native,
            game: GameId::of_file(&recipe).map_err(fail)?,
            profile: self.profile,
            content: &recipe,
            content_dir: Some(&content_dir),
            installed: false,
            save_dir: &save_dir,
            picture: PictureSettings::default(),
            vibration: true,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program_settings(),
            network: false,
            app: on_image.then_some(App { drives: true }),
        };
        let start = self.games.start(launch, future::pending());
        let game = within(START_LIMIT, start).await?.map_err(fail)?;
        Ok((game, save_dir))
    }
}

/// Puts the recipe and the script `program` in `content_dir`.
fn install(content_dir: &Path, program: &str) -> std::io::Result<()> {
    let program_dir = content_dir.join("content/program");
    for directory in [&program_dir, &content_dir.join("content/home")] {
        fs::create_dir_all(directory)?;
    }
    fs::write(
        content_dir.join("recipe.toml"),
        include_str!("native/recipe.toml"),
    )?;
    fs::write(program_dir.join("program"), program)?;
    fs::set_permissions(program_dir.join("program"), Permissions::from_mode(0o755))
}

/// Fails with what the program found wrong, one fault a line.
async fn finds_all(faults: &Path) -> Outcome {
    wait_for(faults).await?;
    let faults = fs::read_to_string(faults).map_err(fail)?;
    match faults.trim() {
        "" => Ok(()),
        faults => Err(faults.replace('\n', "; ")),
    }
}
