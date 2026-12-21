//! Runs game and power effects, one at a time, and reports their outcome as
//! [`Input`]s.
//!
//! The supervisor runs on its own thread with its own executor, so a slow
//! D-Bus call never blocks the UI thread. Commands arrive in the order the
//! state machine issued them, so a sleep follows the pause issued before
//! it. A start is answered by `GameStarted` or `GameStartFailed`; a pause
//! by the game's exit if the game ended instead, otherwise, like a resume,
//! only when it fails; a stop by the game's exit, or by `GameStopFailed`.
//! A stop that finds no game is not answered: the game already ended by
//! itself, and that exit was reported.

use std::future::Future;
use std::pin::Pin;

use futures_util::future::{self, Either};
use hearth_games::{Engines, Exit, Game, Games, Launch, PausedSave, Recovered, SystemId};
use tracing::{error, info, warn};

use crate::library::{Library, Title};
use crate::paths::Paths;
use crate::settings::Settings;
use crate::state::Input;

#[derive(Debug, Clone)]
pub enum Command {
    Start(Title),
    Pause,
    Resume,
    Stop,
    /// logind `Suspend`.
    Suspend,
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error("a game is already running")]
    Busy,
    #[error("no engine runs {0}")]
    NoEngine(SystemId),
    #[error("cannot create the save directory: {0}")]
    SaveDir(#[from] std::io::Error),
    #[error(transparent)]
    Games(#[from] hearth_games::Error),
}

type Ended = Pin<Box<dyn Future<Output = hearth_games::Result<Exit>> + Send>>;

pub struct Supervisor<R> {
    games: Games,
    engines: Engines,
    paths: Paths,
    settings: Settings,
    current: Option<Game>,
    report: R,
}

impl<R: Fn(Input)> Supervisor<R> {
    pub async fn connect(
        engines: Engines,
        paths: Paths,
        settings: Settings,
        report: R,
    ) -> hearth_games::Result<Self> {
        Ok(Self {
            games: Games::connect().await?,
            engines,
            paths,
            settings,
            current: None,
            report,
        })
    }

    /// Adopts the game a previous shell left running, if it is still in the
    /// library; others are stopped, since nothing could show them. A unit
    /// that cannot be read is logged and left to the next recovery.
    pub async fn recover(&mut self, library: &Library) -> hearth_games::Result<()> {
        for recovered in self.games.recover().await? {
            match recovered {
                Recovered::Running(game) => self.recover_game(game, false, library).await,
                Recovered::Paused(game, save) => {
                    log_paused_save(&game, save);
                    self.recover_game(game, true, library).await;
                }
                Recovered::Exited { game, engine, exit } => {
                    info!(%game, engine, ?exit, "a game ended while no shell ran");
                }
            }
        }
        Ok(())
    }

    async fn recover_game(&mut self, game: Game, paused: bool, library: &Library) {
        let index = library
            .position(&game.id())
            .filter(|_| self.current.is_none());
        if let Err(error) = self.adopt_or_stop(game.clone(), index, paused).await {
            error!(unit = %game.unit(), %error, "cannot recover the game");
        }
    }

    async fn adopt_or_stop(
        &mut self,
        game: Game,
        index: Option<usize>,
        paused: bool,
    ) -> hearth_games::Result<()> {
        let Some(index) = index else {
            warn!(unit = %game.unit(), "stopping a game the shell cannot show");
            let exit = game.stop().await?;
            info!(unit = %game.unit(), ?exit, "stopped");
            return Ok(());
        };
        info!(unit = %game.unit(), paused, "recovered a running game");
        (self.report)(Input::Recovered {
            game: index,
            instance: game.unit().to_string(),
            paused,
        });
        self.current = Some(game);
        Ok(())
    }

    /// Serves commands until the channel closes, and reports a game that
    /// ends by itself.
    pub async fn run(mut self, commands: async_channel::Receiver<Command>) {
        let mut ended = self.watch();
        loop {
            match future::select(Box::pin(commands.recv()), ended).await {
                Either::Left((Ok(command), pending)) => {
                    ended = if self.execute(command).await {
                        self.watch()
                    } else {
                        pending
                    };
                }
                Either::Left((Err(_), _)) => return,
                Either::Right((result, _)) => {
                    self.current = None;
                    (self.report)(match result {
                        Ok(exit) => Input::GameExited(exit),
                        Err(error) => {
                            error!(%error, "lost track of the game unit");
                            Input::GameLost
                        }
                    });
                    ended = self.watch();
                }
            }
        }
    }

    /// Resolves when the current game ends by itself; never without one.
    fn watch(&self) -> Ended {
        match self.current.clone() {
            Some(game) => Box::pin(async move { game.ended().await }),
            None => Box::pin(future::pending()),
        }
    }

    /// Runs one command; returns whether the current game changed.
    async fn execute(&mut self, command: Command) -> bool {
        match command {
            Command::Start(title) => {
                let input = match self.start(&title).await {
                    Ok(game) => {
                        let instance = game.unit().to_string();
                        self.current = Some(game);
                        Input::GameStarted { instance }
                    }
                    Err(StartError::Games(hearth_games::Error::StartFailed(exit))) => {
                        Input::GameStartFailed(Some(exit))
                    }
                    Err(error) => {
                        error!(game = %title.id, %error, "cannot start the game");
                        Input::GameStartFailed(None)
                    }
                };
                (self.report)(input);
                self.current.is_some()
            }
            Command::Pause => self.pause().await,
            Command::Resume => {
                self.resume().await;
                false
            }
            Command::Suspend => {
                if let Err(error) = suspend().await {
                    error!(%error, "cannot put the console to sleep");
                }
                false
            }
            Command::Stop => {
                let Some(game) = &self.current else {
                    return false;
                };
                match game.stop().await {
                    Ok(exit) => {
                        self.current = None;
                        (self.report)(Input::GameExited(exit));
                        true
                    }
                    Err(error) => {
                        error!(unit = %game.unit(), %error, "cannot stop the game");
                        (self.report)(Input::GameStopFailed);
                        false
                    }
                }
            }
        }
    }

    /// Pauses the current game; returns whether it ended instead, as a game
    /// that cannot write its save does. That end is reported like any other.
    async fn pause(&mut self) -> bool {
        let Some(game) = &self.current else {
            (self.report)(Input::GameEffectFailed);
            return false;
        };
        match game.pause().await {
            Ok(save) => {
                log_paused_save(game, save);
                false
            }
            Err(hearth_games::Error::Ended(exit)) => {
                info!(unit = %game.unit(), ?exit, "the game ended instead of pausing");
                self.current = None;
                (self.report)(Input::GameExited(exit));
                true
            }
            Err(error) => {
                error!(unit = %game.unit(), %error, "cannot pause the game");
                (self.report)(Input::GameEffectFailed);
                false
            }
        }
    }

    async fn resume(&self) {
        let Some(game) = &self.current else {
            (self.report)(Input::GameEffectFailed);
            return;
        };
        if let Err(error) = game.resume().await {
            error!(unit = %game.unit(), %error, "cannot resume the game");
            (self.report)(Input::GameEffectFailed);
        }
    }

    async fn start(&self, title: &Title) -> Result<Game, StartError> {
        if self.current.is_some() {
            return Err(StartError::Busy);
        }
        let engine = self
            .engines
            .for_system(title.system)
            .ok_or(StartError::NoEngine(title.system))?;
        let save_dir = self.paths.save_dir(&title.id);
        let created = save_dir.clone();
        blocking::unblock(move || std::fs::create_dir_all(created)).await?;
        let game = self
            .games
            .start(Launch {
                engine,
                system: title.system,
                game: title.id,
                content: &title.content,
                save_dir: &save_dir,
                picture: self.settings.picture,
                vibration: self.settings.vibration,
            })
            .await?;
        Ok(game)
    }
}

/// Logs a pause that did not make the game's save durable; the game keeps
/// it in memory and writes it at its next save.
fn log_paused_save(game: &Game, save: PausedSave) {
    match save {
        PausedSave::Written | PausedSave::AlreadyPaused => {}
        PausedSave::Unwritten(error) => {
            warn!(unit = %game.unit(), ?error, "paused without writing the save");
        }
        PausedSave::Unanswered => {
            warn!(unit = %game.unit(), "paused without the engine reporting its save");
        }
    }
}

/// Asks logind to suspend the system, as the user of the active session.
async fn suspend() -> zbus::Result<()> {
    let bus = zbus::Connection::system().await?;
    bus.call_method(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1",
        Some("org.freedesktop.login1.Manager"),
        "Suspend",
        &(false,),
    )
    .await?;
    Ok(())
}
