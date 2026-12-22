//! Runs game and power effects, and stores the settings, one at a time, and
//! reports their outcome as [`Input`]s.
//!
//! The supervisor runs on its own thread with its own executor, so a slow
//! D-Bus call never blocks the UI thread. Commands arrive in the order the
//! state machine issued them, so a sleep follows the pause issued before
//! it. A start is answered by `GameStarted` or `GameStartFailed`; a pause
//! after the length of its session, by the game's exit if the game ended
//! instead, otherwise, like a resume,
//! only when it fails; a stop by the game's exit, or by `GameStopFailed`.
//! A kill is answered by the game's exit alone.
//! A stop that finds no game is not answered: the game already ended by
//! itself, and that exit was reported. A game whose end can no longer be
//! watched is stopped, or killed if it cannot be, then reported as
//! `GameLost`. A game's end is preceded by `Played`, its record in the
//! library, once its session is recorded.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use futures_util::future::{self, Either};
use hearth_games::{Engines, Exit, Game, GameId, Games, Launch, PausedSave, Recovered, SystemId};
use tracing::{error, info, warn};

use crate::library::Library;
use crate::logind::{self, Answer};
use crate::paths::Paths;
use crate::settings::Settings;
use crate::state::{Input, Memory, PowerRequest, RecoveredGame};

#[derive(Debug, Clone)]
pub enum Command {
    Start(hearth_library::Game),
    Pause,
    Resume,
    Stop,
    /// Kills the unit of a game whose stop failed.
    Kill,
    /// The game came to the front: its session counts as play.
    Shown,
    /// Asks logind for a sleep, a restart or a power off.
    Request(PowerRequest),
    /// Releases the inhibitor of sleep and shutdown: the system may go on.
    ReleaseInhibitor,
    /// Takes the inhibitor again.
    TakeInhibitor,
    /// Stores the mode of each external display.
    StoreDisplays(Memory),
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

/// The play time of the current game's session, recorded in the library
/// when the game ends if the game ever came to the front. Time spent paused
/// does not count.
#[derive(Debug)]
struct Session {
    game: GameId,
    shown: bool,
    played: Duration,
    running_since: Option<Instant>,
}

impl Session {
    fn new(game: GameId, running: bool) -> Self {
        Self {
            game,
            shown: false,
            played: Duration::ZERO,
            running_since: running.then(Instant::now),
        }
    }

    fn paused(&mut self) {
        if let Some(since) = self.running_since.take() {
            self.played += since.elapsed();
        }
    }

    fn resumed(&mut self) {
        self.running_since.get_or_insert_with(Instant::now);
    }

    fn length(&self) -> Duration {
        self.played
            + self
                .running_since
                .map_or(Duration::ZERO, |since| since.elapsed())
    }
}

pub struct Supervisor<R> {
    games: Games,
    library: Arc<hearth_library::Library>,
    engines: Engines,
    paths: Paths,
    settings: Settings,
    current: Option<Game>,
    session: Option<Session>,
    /// logind's delay inhibitor for sleep and shutdown, held while the console
    /// is awake.
    inhibitor: Option<zbus::OwnedFd>,
    report: R,
}

impl<R: Fn(Input)> Supervisor<R> {
    pub fn new(
        games: Games,
        library: Arc<hearth_library::Library>,
        engines: Engines,
        paths: Paths,
        settings: Settings,
        report: R,
    ) -> Self {
        Self {
            games,
            library,
            engines,
            paths,
            settings,
            current: None,
            session: None,
            inhibitor: None,
            report,
        }
    }

    /// Adopts the game a previous shell left running, if `games` lists it;
    /// others are stopped, since nothing could show them. A unit that
    /// cannot be read is logged and left to the next recovery. Reports
    /// `Recovered` once, whatever the outcome.
    pub async fn recover(&mut self, games: &Library) {
        let mut adopted = None;
        match self.games.recover().await {
            Ok(recovered) => {
                for recovered in recovered {
                    match recovered {
                        Recovered::Running(game) => {
                            adopted = adopted.or(self.recover_game(game, false, games).await);
                        }
                        Recovered::Paused(game, save) => {
                            log_paused_save(&game, save);
                            adopted = adopted.or(self.recover_game(game, true, games).await);
                        }
                        Recovered::Exited { game, engine, exit } => {
                            info!(%game, engine, ?exit, "a game ended while no shell ran");
                        }
                    }
                }
            }
            Err(error) => error!(%error, "cannot recover the game of a previous shell"),
        }
        (self.report)(Input::Recovered(adopted));
    }

    /// Adopts `game` if the shell can show it and has no game yet;
    /// otherwise stops it.
    async fn recover_game(
        &mut self,
        game: Game,
        paused: bool,
        games: &Library,
    ) -> Option<RecoveredGame> {
        let index = games
            .position(&game.id())
            .filter(|_| self.current.is_none());
        let Some(index) = index else {
            warn!(unit = %game.unit(), "stopping a game the shell cannot show");
            match game.stop().await {
                Ok(exit) => info!(unit = %game.unit(), ?exit, "stopped"),
                Err(error) => error!(unit = %game.unit(), %error, "cannot stop the game"),
            }
            return None;
        };
        info!(unit = %game.unit(), paused, "recovered a running game");
        let recovered = RecoveredGame {
            game: index,
            instance: game.unit().to_string(),
            paused,
        };
        self.session = Some(Session::new(game.id(), !paused));
        self.current = Some(game);
        Some(recovered)
    }

    /// Serves commands until the channel closes, and reports a game that
    /// ends by itself.
    pub async fn run(mut self, commands: async_channel::Receiver<Command>) {
        self.take_inhibitor().await;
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
                    let input = match result {
                        Ok(exit) => Input::GameExited(exit),
                        Err(error) => {
                            error!(%error, "lost track of the game unit");
                            self.end_lost().await;
                            Input::GameLost
                        }
                    };
                    self.ended(input).await;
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
                        self.session = Some(Session::new(game.id(), true));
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
            Command::Shown => {
                if let Some(session) = &mut self.session {
                    session.shown = true;
                }
                false
            }
            Command::Pause => self.pause().await,
            Command::Resume => {
                self.resume().await;
                false
            }
            Command::Request(request) => {
                self.request(request).await;
                false
            }
            Command::ReleaseInhibitor => {
                self.inhibitor = None;
                false
            }
            Command::TakeInhibitor => {
                self.take_inhibitor().await;
                false
            }
            Command::StoreDisplays(displays) => {
                self.settings.displays = displays;
                let settings = self.settings.clone();
                let file = self.paths.settings.clone();
                if let Err(error) = blocking::unblock(move || settings.store(&file)).await {
                    error!(%error, "cannot store the settings");
                }
                false
            }
            Command::Kill => {
                self.kill().await;
                false
            }
            Command::Stop => {
                let Some(game) = &self.current else {
                    return false;
                };
                match game.stop().await {
                    Ok(exit) => {
                        self.ended(Input::GameExited(exit)).await;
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

    /// Has systemd kill the game's unit, whose end is then reported like any
    /// other.
    async fn kill(&self) {
        let Some(game) = &self.current else {
            return;
        };
        if let Err(error) = game.kill().await {
            error!(unit = %game.unit(), %error, "cannot kill the game");
        }
    }

    /// Ends the game whose end can no longer be watched, so that it does not
    /// run on unseen once forgotten: a unit that cannot be stopped is killed.
    async fn end_lost(&self) {
        let Some(game) = &self.current else {
            return;
        };
        let unit = game.unit();
        let ended = match game.stop().await {
            Ok(exit) => Ok(exit),
            Err(error) => {
                error!(%unit, %error, "cannot stop the game lost track of");
                match game.kill().await {
                    Ok(()) => game.ended().await,
                    Err(error) => Err(error),
                }
            }
        };
        match ended {
            Ok(exit) => info!(%unit, ?exit, "ended the game lost track of"),
            Err(error) => {
                error!(%unit, %error, "cannot tell whether the game lost track of has ended")
            }
        }
    }

    /// Asks logind for `request`. What it accepts, it announces; the rest is
    /// reported here.
    async fn request(&self, request: PowerRequest) {
        match logind::request(request).await {
            Ok(Answer::Accepted) => {}
            Ok(Answer::Unavailable) => {
                (self.report)(Input::SleepAvailable(false));
                (self.report)(Input::RequestRefused(request));
            }
            Ok(Answer::UnderWay) => {
                info!(?request, "a sleep or power off is already under way");
                (self.report)(Input::RequestDropped);
            }
            Err(error) => {
                error!(?request, %error, "logind refused");
                (self.report)(Input::RequestRefused(request));
            }
        }
    }

    async fn take_inhibitor(&mut self) {
        if self.inhibitor.is_some() {
            return;
        }
        match logind::inhibit().await {
            Ok(fd) => self.inhibitor = Some(fd),
            Err(error) => {
                error!(%error, "cannot delay sleep and shutdown: games are not saved before them")
            }
        }
    }

    /// The current game ended. A session that came to the front is recorded
    /// in the library, whose new record reaches the state before the end.
    async fn ended(&mut self, input: Input) {
        self.current = None;
        if let Some(session) = self.session.take().filter(|session| session.shown) {
            let library = Arc::clone(&self.library);
            let length = session.length();
            let recorded = blocking::unblock(move || {
                library.record_session(&session.game, SystemTime::now(), length)?;
                library.game(&session.game)
            })
            .await;
            match recorded {
                Ok(Some(game)) => (self.report)(Input::Played(game)),
                Ok(None) => {}
                Err(error) => error!(%error, "cannot record the play session"),
            }
        }
        (self.report)(input);
    }

    /// Pauses the current game; returns whether it ended instead, as a game
    /// that cannot write its save does. That end is reported like any other.
    async fn pause(&mut self) -> bool {
        let Some(game) = &self.current else {
            return false;
        };
        if let Some(session) = &self.session {
            (self.report)(Input::SessionLength(session.length()));
        }
        match game.pause().await {
            Ok(save) => {
                log_paused_save(game, save);
                if let Some(session) = &mut self.session {
                    session.paused();
                }
                false
            }
            Err(hearth_games::Error::Ended(exit)) => {
                info!(unit = %game.unit(), ?exit, "the game ended instead of pausing");
                self.ended(Input::GameExited(exit)).await;
                true
            }
            Err(error) => {
                error!(unit = %game.unit(), %error, "cannot pause the game");
                (self.report)(Input::GameEffectFailed);
                false
            }
        }
    }

    async fn resume(&mut self) {
        let Some(game) = &self.current else {
            return;
        };
        match game.resume().await {
            Ok(()) => {
                if let Some(session) = &mut self.session {
                    session.resumed();
                }
            }
            Err(error) => {
                error!(unit = %game.unit(), %error, "cannot resume the game");
                (self.report)(Input::GameEffectFailed);
            }
        }
    }

    async fn start(&self, title: &hearth_library::Game) -> Result<Game, StartError> {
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
