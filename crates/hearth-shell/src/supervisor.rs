//! Runs game effects, changes the profiles, holds the inhibitor of sleep
//! and shutdown, and stores the settings, one at a time, and reports their
//! outcome as [`Input`]s.
//!
//! The supervisor runs on its own thread with its own executor, so a slow D-Bus
//! call never blocks the UI thread. Commands arrive in the order the state
//! machine issued them, so the inhibitor goes after the pause or the stop
//! issued before. A start is answered by `GameStarted` or `GameStartFailed`; a
//! stop that comes before its answer cancels it, and it is then answered once
//! the unit has ended. A pause is answered by the length of its session; a stop
//! by the game's exit, or by `GameStopFailed`. A kill is answered by the game's
//! exit alone. A pause, a resume or a change of the settings or of the disc is
//! answered by `GameEffectFailed` when it fails, or by the game's exit if the
//! game ended instead; a disc that the engine does not take, by `DiscNotTaken`.
//! Each time it has frozen a game, it reports `GameFrozen`. A stop that finds
//! no game is not answered: the game already ended by itself, and that exit was
//! reported. A game whose end can no longer be watched is stopped, or killed if
//! it cannot be, then reported as `GameLost`. While a game is open, `SaveError`
//! reports whether its saves reach the storage, and `Discs` which of its discs
//! is in the drive, at first and at each change. Each time a game stops
//! running, paused or ended, its play time is recorded and `Played` reports the
//! profile's new history of it, before the end if it ended.
//!
//! An installer that the player answers takes the place of a game: `GameStarted`
//! and what follows a pause, a resume or a stop answer for it too, but for its
//! end, `InstallerEnded`. The library then finishes the installation, and tells
//! what comes of its transfer.
//!
//! A change of the profiles is answered by its
//! [`profiles::Report`](crate::profiles::Report). It keeps its turn among the
//! starts and what follows them, so a game starts for a profile the library
//! already has as the current one. Only a stop that cancels a start goes
//! before the commands that wait for that start: the state asks for no change
//! of the current profile while a game's unit is left, and any other change
//! leaves the game alone.

use std::collections::VecDeque;
use std::pin::pin;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use futures_util::future::{self, Either};
use futures_util::stream::{self, BoxStream, Fuse};
use futures_util::{FutureExt, StreamExt};
use hearth_games::{
    App, ControllerHints, DiscDrive, Engines, Exit, Game, GameId, GameSettings, Games, Launch,
    OpenInstaller, PausedSave, ProfileId, ProgramSettings, Recovered, SaveError, Speed, SystemId,
};
use hearth_library::{Candidate, Interrupt, Place, TransferId};
use hearth_machine_report::Machine;
use hearth_recipe::{Kind, Recipe};
use tracing::{error, info, warn};

use crate::first_boot::{self, Step};
use crate::importer::{Report, clear_caches};
use crate::installers::{self, Opener};
use crate::library::Library;
use crate::logind::{self, Inhibit};
use crate::paths::Paths;
use crate::profiles;
use crate::settings::Settings;
use crate::state::{Discs, Input, RecoveredGame, TransferEvent, TransferRun, TransferStopped};

#[derive(Debug, Clone)]
pub enum Command {
    /// Starts a game for the profile that plays it.
    Start {
        profile: ProfileId,
        game: hearth_library::Game,
        program: ProgramSettings,
    },
    /// Opens the installer of a transfer, for the player to answer.
    OpenInstaller {
        id: TransferId,
        run: TransferRun,
        candidate: Candidate,
        place: Place,
    },
    Pause,
    Resume,
    Stop,
    /// Kills the unit of a game whose stop failed.
    Kill,
    /// The game came to the front: its session counts as play.
    Shown,
    /// Tells the open game whether the console does work of its own from now on,
    /// which can hold it back.
    ConsoleBusy(bool),
    /// Puts the disc at this place in the discs of the open game in the drive.
    ChangeDisc(usize),
    /// Reports how long the open game has been played.
    ReadSession,
    /// Releases the inhibitor of sleep and shutdown: the system may go on.
    ReleaseInhibitor,
    /// Takes the inhibitor again.
    TakeInhibitor,
    /// Changes the profiles.
    Profile(profiles::Request),
    /// Gives the open game the buttons of the controller last used.
    TellController(ControllerHints),
    /// Stores the settings, and gives the open game those of games.
    StoreSettings(Settings),
    /// Records that the first boot is done up to a step.
    RecordFirstBoot(Step),
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error("a game is already running")]
    Busy,
    #[error("no engine runs {0}")]
    NoEngine(SystemId),
    #[error("the console has no profile {0}")]
    NoProfile(ProfileId),
    #[error(transparent)]
    Library(#[from] hearth_library::Error),
    #[error(transparent)]
    Games(#[from] hearth_games::Error),
}

/// What happens to the current game by itself.
enum Event {
    /// Why its last save failed, or none while its saves reach the storage.
    Save(zbus::Result<Option<SaveError>>),
    /// The disc drive of its console.
    Discs(zbus::Result<DiscDrive>),
    /// Whether the console keeps up with it, if its engine can tell.
    Speed(zbus::Result<Option<Speed>>),
    Ended(hearth_games::Result<Exit>),
    /// The installer that the player answers.
    InstallerEnded(hearth_games::Result<()>),
}

/// The play time of the current game's session, recorded in the library
/// each time the game stops running, paused or ended, if the game ever came
/// to the front. Time spent paused does not count.
#[derive(Debug)]
struct Session {
    profile: ProfileId,
    game: GameId,
    shown: bool,
    /// The whole session, up to the last pause.
    length: Duration,
    /// What the library does not hold yet, up to the last pause.
    played: Duration,
    /// Whether the game has run since the last record.
    ran: bool,
    running_since: Option<Instant>,
    /// Whether the console does work of its own meanwhile.
    console_busy: bool,
}

impl Session {
    fn new(profile: ProfileId, game: GameId, running: bool) -> Self {
        Self {
            profile,
            game,
            shown: false,
            length: Duration::ZERO,
            played: Duration::ZERO,
            ran: false,
            running_since: running.then(Instant::now),
            console_busy: false,
        }
    }

    fn paused(&mut self) {
        if let Some(since) = self.running_since.take() {
            let ran = since.elapsed();
            self.length += ran;
            self.played += ran;
            self.ran = true;
        }
    }

    /// What the session lasts by now.
    fn length(&self) -> Input {
        let running = self
            .running_since
            .map_or(Duration::ZERO, |since| since.elapsed());
        Input::SessionLength {
            length: self.length + running,
            unrecorded: self.played + running,
        }
    }

    fn is_paused(&self) -> bool {
        self.running_since.is_none()
    }

    fn resumed(&mut self) {
        self.running_since.get_or_insert_with(Instant::now);
    }

    /// The play time to record now, in whole seconds as the library counts
    /// it; none for a game that never came to the front or has not run since
    /// the last record.
    fn unrecorded(&self) -> Option<Duration> {
        (self.shown && self.ran).then(|| Duration::from_secs(self.played.as_secs()))
    }

    /// The library holds `length` more.
    fn recorded(&mut self, length: Duration) {
        self.played -= length;
        self.ran = false;
    }
}

/// What the open game may lack, and is given as it resumes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Owed {
    Nothing,
    /// The controller, or whether the console is busy, changed while it was
    /// paused, which does not thaw it.
    Change,
    /// Its engine did not take its settings, or a previous shell started it.
    Settings,
}

impl Owed {
    /// Once every setting was written, which the engine has `taken` or not.
    fn after(taken: bool) -> Self {
        if taken { Self::Nothing } else { Self::Settings }
    }
}

/// What has a unit that the shell shows.
enum Open {
    Game(Game),
    /// An installer that the player answers, for the library, which `interrupt` ends.
    Installer {
        installer: OpenInstaller,
        interrupt: Arc<Interrupt>,
    },
}

pub struct Supervisor<R> {
    games: Games,
    library: Arc<hearth_library::Library>,
    engines: Engines,
    paths: Paths,
    settings: Settings,
    controller: ControllerHints,
    owed: Owed,
    current: Option<Open>,
    session: Option<Session>,
    /// logind's delay inhibitor for sleep and shutdown, held while the console
    /// is awake.
    inhibitor: Option<zbus::OwnedFd>,
    report: R,
}

impl<R: Fn(Input) + Clone + Send + 'static> Supervisor<R> {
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
            controller: ControllerHints::default(),
            owed: Owed::Nothing,
            current: None,
            session: None,
            inhibitor: None,
            report,
        }
    }

    /// Adopts the game a previous shell left running, if `games` lists it and
    /// `player`, the current profile, plays it; others are stopped, since
    /// nothing could show them. A unit that cannot be read is logged and left
    /// to the next recovery. Reports the games that ended meanwhile, then
    /// `Recovered` once, whatever the outcome. Sleep and shutdown wait for the
    /// shell from here on.
    pub async fn recover(&mut self, games: &Library, player: ProfileId) {
        self.take_inhibitor().await;
        let mut adopted = None;
        match self.games.recover().await {
            Ok(recovered) => {
                for recovered in recovered {
                    match recovered {
                        Recovered::Running(game) => {
                            adopted =
                                adopted.or(self.recover_game(game, false, games, player).await);
                        }
                        Recovered::Paused(game, save) => {
                            log_paused_save(&game, save);
                            (self.report)(Input::GameFrozen);
                            adopted =
                                adopted.or(self.recover_game(game, true, games, player).await);
                        }
                        Recovered::Exited {
                            game,
                            profile,
                            engine,
                            exit,
                        } => {
                            info!(%game, %profile, engine, ?exit, "a game ended while no shell ran");
                            if let Some(game) = games.position(&game) {
                                (self.report)(Input::EndedUnwatched { game, exit });
                            }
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
        player: ProfileId,
    ) -> Option<RecoveredGame> {
        let index = games
            .position(&game.id())
            .filter(|_| self.current.is_none() && game.profile() == player);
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
        let library = Arc::clone(&self.library);
        let title = games.get(index).cloned();
        let recipe = blocking::unblock(move || library.recipe(&title?)).await;
        (self.report)(asks_for_keyboard(recipe.as_ref()));
        self.session = Some(Session::new(game.profile(), game.id(), !paused));
        self.current = Some(Open::Game(game));
        self.owed = Owed::Settings;
        Some(recovered)
    }

    /// Serves commands until the channel closes, and reports what happens to
    /// the game by itself: its saves failing or reaching the storage again,
    /// and its end.
    pub async fn run(mut self, commands: async_channel::Receiver<Command>) {
        let mut waiting = VecDeque::new();
        let mut events = self.watch().await;
        loop {
            if let Some(command) = waiting.pop_front() {
                if self.execute(command, &commands, &mut waiting).await {
                    events = self.watch().await;
                }
                continue;
            }
            let next = match future::select(pin!(commands.recv()), events.select_next_some()).await
            {
                Either::Left((command, _)) => Either::Left(command),
                Either::Right((event, _)) => Either::Right(event),
            };
            match next {
                Either::Left(Err(_)) => return,
                Either::Left(Ok(command)) => {
                    if self.execute(command, &commands, &mut waiting).await {
                        events = self.watch().await;
                    }
                }
                Either::Right(Event::Save(Ok(error))) => {
                    (self.report)(Input::SaveError(error));
                }
                Either::Right(Event::Save(Err(error))) => {
                    warn!(%error, "cannot read whether the game's saves reach the storage");
                }
                Either::Right(Event::Discs(Ok(drive))) => self.report_discs(drive).await,
                Either::Right(Event::Discs(Err(error))) => {
                    warn!(%error, "cannot read which disc is in the drive");
                }
                Either::Right(Event::Speed(Ok(None))) => {}
                Either::Right(Event::Speed(Ok(Some(speed)))) => self.record_speed(speed).await,
                Either::Right(Event::Speed(Err(error))) => {
                    warn!(%error, "cannot read whether the console keeps up with the game");
                }
                Either::Right(Event::Ended(result)) => {
                    let input = match result {
                        Ok(exit) => Input::GameExited(exit),
                        Err(error) => {
                            error!(%error, "lost track of the game unit");
                            self.end_lost().await;
                            Input::GameLost
                        }
                    };
                    self.ended(input).await;
                    events = self.watch().await;
                }
                Either::Right(Event::InstallerEnded(ended)) => {
                    info!(?ended, "the installer that the player answers ended");
                    if matches!(ended, Err(hearth_games::Error::ManagerGone)) {
                        self.end_lost().await;
                    }
                    self.ended(Input::InstallerEnded).await;
                    events = self.watch().await;
                }
            }
        }
    }

    /// What happens to the current game by itself; nothing without one.
    async fn watch(&self) -> Fuse<BoxStream<'static, Event>> {
        let game = match &self.current {
            Some(Open::Game(game)) => game.clone(),
            Some(Open::Installer { installer, .. }) => {
                let installer = installer.clone();
                let ended = async move { Event::InstallerEnded(installer.ended().await) };
                return ended.into_stream().boxed().fuse();
            }
            None => return stream::pending().boxed().fuse(),
        };
        let saves = game.save_errors().await.map(Event::Save);
        let discs = game.disc_drive().await.map(Event::Discs);
        let speed = game.speed().await.map(Event::Speed);
        let ended = async move { Event::Ended(game.ended().await) }.into_stream();
        stream::select(stream::select(saves, discs), stream::select(speed, ended))
            .boxed()
            .fuse()
    }

    /// Runs one command; returns whether the current game changed. The
    /// `commands` that a start leaves for later join those `waiting`.
    async fn execute(
        &mut self,
        command: Command,
        commands: &async_channel::Receiver<Command>,
        waiting: &mut VecDeque<Command>,
    ) -> bool {
        match command {
            Command::Start {
                profile,
                game: title,
                program,
            } => {
                self.controller = program.controller;
                let input = match self
                    .start(profile, &title, &program, stop_asked(commands, waiting))
                    .await
                {
                    Ok(game) => {
                        let instance = game.unit().to_string();
                        self.session = Some(Session::new(profile, game.id(), true));
                        self.owed = Owed::Nothing;
                        self.current = Some(Open::Game(game));
                        Input::GameStarted { instance }
                    }
                    Err(StartError::Games(hearth_games::Error::StartFailed(exit))) => {
                        Input::GameStartFailed(Some(exit))
                    }
                    Err(StartError::Games(hearth_games::Error::Cancelled)) => {
                        Input::GameStartFailed(None)
                    }
                    Err(error) => {
                        error!(game = %title.id, %error, "cannot start the game");
                        Input::GameStartFailed(None)
                    }
                };
                (self.report)(input);
                self.current.is_some()
            }
            Command::OpenInstaller {
                id,
                run,
                candidate,
                place,
            } => {
                let stopped = stop_asked(commands, waiting);
                self.current = self
                    .open_installer(id, run, candidate, place, stopped)
                    .await;
                (self.report)(match &self.current {
                    Some(Open::Installer { installer, .. }) => Input::GameStarted {
                        instance: installer.unit().to_string(),
                    },
                    _ => Input::GameStartFailed(None),
                });
                self.current.is_some()
            }
            Command::Shown => {
                if let Some(session) = &mut self.session {
                    session.shown = true;
                }
                false
            }
            Command::ConsoleBusy(busy) => {
                let Some(session) = &mut self.session else {
                    return false;
                };
                session.console_busy = busy;
                // Nothing is measured of a paused game, which learns it as it resumes.
                if session.is_paused() {
                    self.owed = self.owed.max(Owed::Change);
                    return false;
                }
                self.owed != Owed::Settings && self.configure().await
            }
            Command::ChangeDisc(place) => self.change_disc(place).await,
            Command::ReadSession => {
                self.report_session();
                false
            }
            Command::Pause => self.pause().await,
            Command::Resume => self.resume().await,
            Command::ReleaseInhibitor => {
                self.inhibitor = None;
                false
            }
            Command::TakeInhibitor => {
                self.take_inhibitor().await;
                false
            }
            Command::Profile(request) => {
                self.change_profiles(request).await;
                false
            }
            Command::TellController(controller) => self.tell_controller(controller).await,
            Command::StoreSettings(settings) => self.store(settings).await,
            Command::RecordFirstBoot(step) => {
                self.record_first_boot(step).await;
                false
            }
            Command::Kill => {
                self.kill().await;
                false
            }
            Command::Stop => {
                let stopped = match &self.current {
                    Some(Open::Game(game)) => game.stop().await.map(Input::GameExited),
                    Some(Open::Installer {
                        installer,
                        interrupt,
                    }) => {
                        interrupt.stop();
                        close(installer).await.map(|()| Input::InstallerEnded)
                    }
                    None => return false,
                };
                match stopped {
                    Ok(input) => {
                        self.ended(input).await;
                        true
                    }
                    Err(error) => {
                        error!(%error, "cannot stop what is open");
                        (self.report)(Input::GameStopFailed);
                        false
                    }
                }
            }
        }
    }

    async fn change_profiles(&self, request: profiles::Request) {
        let library = Arc::clone(&self.library);
        let report = blocking::unblock(move || {
            request.carry_out(&library).unwrap_or_else(|error| {
                error!(?request, %error, "cannot change the profiles");
                profiles::Report::Failed(request)
            })
        })
        .await;
        let is_removal = matches!(report, profiles::Report::Removed { .. });
        (self.report)(Input::Profile(report));
        if is_removal {
            let (library, caches) = (Arc::clone(&self.library), self.games.engines_cache());
            blocking::unblock(move || clear_caches(&library, &caches)).detach();
        }
    }

    /// Stores the settings and gives the open game its own; returns whether it
    /// ended instead. A game that did not take the last ones gets them only as
    /// it resumes, so that an engine that does not answer holds up nothing
    /// meanwhile.
    async fn store(&mut self, settings: Settings) -> bool {
        let stored = settings.clone();
        let file = self.paths.settings.clone();
        if let Err(error) = blocking::unblock(move || stored.store(&file)).await {
            error!(%error, "cannot store the settings");
        }
        let before = self.game_settings();
        self.settings = settings;
        before != self.game_settings() && self.owed != Owed::Settings && self.configure().await
    }

    /// Gives the open game the buttons of the controller, once it resumes if it
    /// is paused; returns whether it ended instead.
    async fn tell_controller(&mut self, controller: ControllerHints) -> bool {
        if std::mem::replace(&mut self.controller, controller) == controller {
            return false;
        }
        if self.session.as_ref().is_some_and(Session::is_paused) {
            self.owed = self.owed.max(Owed::Change);
            return false;
        }
        self.configure().await
    }

    async fn record_first_boot(&self, completed: Step) {
        let file = self.paths.first_boot.clone();
        match blocking::unblock(move || first_boot::record(&file, completed)).await {
            Ok(()) => info!(?completed, "first boot step"),
            Err(error) => error!(%error, "cannot record the first boot"),
        }
    }

    /// What an open game takes.
    fn game_settings(&self) -> GameSettings {
        GameSettings {
            picture: self.settings.preferences.picture,
            vibration: self.settings.preferences.vibration,
            controller: self.controller,
            console_busy: self
                .session
                .as_ref()
                .is_some_and(|session| session.console_busy),
        }
    }

    /// Records whether the console keeps up with the open game, whose page says
    /// when it does not.
    async fn record_speed(&self, speed: Speed) {
        let Some(game) = self.game().map(Game::id) else {
            return;
        };
        let slow = speed == Speed::Slow;
        let library = Arc::clone(&self.library);
        match blocking::unblock(move || library.set_slow(&game, slow)).await {
            Ok(()) => (self.report)(Input::Slow { game, slow }),
            Err(error) => error!(%error, "cannot record whether the console keeps up"),
        }
    }

    /// Gives the open game the settings; returns whether it ended instead.
    async fn configure(&mut self) -> bool {
        let Some(game) = self.game() else {
            return false;
        };
        match game.configure(self.game_settings()).await {
            Ok(taken) => {
                self.owed = Owed::after(taken);
                self.report_refrozen();
                false
            }
            Err(error) => self.out_of_control(error).await,
        }
    }

    /// Asks the open game for another disc; returns whether it ended instead.
    async fn change_disc(&mut self, place: usize) -> bool {
        let Some(game) = self.game() else {
            return false;
        };
        let disc = u32::try_from(place + 1).unwrap_or(u32::MAX);
        match game.change_disc(disc).await {
            Ok(taken) => {
                self.report_refrozen();
                if !taken {
                    (self.report)(Input::DiscNotTaken);
                }
                false
            }
            Err(error) => self.out_of_control(error).await,
        }
    }

    /// Reports that a paused game is frozen again, after a request thawed it.
    fn report_refrozen(&self) {
        if self.session.as_ref().is_some_and(Session::is_paused) {
            (self.report)(Input::GameFrozen);
        }
    }

    /// Reports the discs of the open game under the numbers they have in the
    /// library, unless it has no other to change to.
    async fn report_discs(&self, drive: DiscDrive) {
        let Some(game) = self.game().filter(|_| drive.discs > 1) else {
            return;
        };
        let library = Arc::clone(&self.library);
        let id = game.id();
        let numbers = blocking::unblock(move || {
            let Some(game) = library.game(&id)? else {
                return Ok(None);
            };
            Ok::<_, hearth_library::Error>(Some(game.reachable_files()?.disc_numbers()?))
        })
        .await;
        let places = 1..=drive.discs;
        let numbers = match numbers {
            Ok(Some(numbers)) if numbers.len() == places.clone().count() => numbers,
            Ok(_) => places.collect(),
            Err(error) => {
                error!(%error, "cannot read the numbers of the discs");
                places.collect()
            }
        };
        (self.report)(Input::Discs(Discs {
            numbers,
            current: usize::try_from(drive.disc.saturating_sub(1)).unwrap_or(usize::MAX),
            failed: drive.failed,
        }));
    }

    /// The current game could not be paused, resumed or changed; returns
    /// whether it is because it ended, which is then reported like any other
    /// end.
    async fn out_of_control(&mut self, error: hearth_games::Error) -> bool {
        if let hearth_games::Error::Ended(exit) = error {
            info!(?exit, "the game ended instead of answering");
            let input = match self.current {
                Some(Open::Installer { .. }) => Input::InstallerEnded,
                _ => Input::GameExited(exit),
            };
            self.ended(input).await;
            return true;
        }
        error!(%error, "cannot control the game");
        (self.report)(Input::GameEffectFailed);
        false
    }

    /// Has systemd kill the game's unit, whose end is then reported like any
    /// other.
    async fn kill(&self) {
        let killed = match &self.current {
            Some(Open::Game(game)) => game.kill().await,
            Some(Open::Installer { installer, .. }) => installer.close().await,
            None => return,
        };
        if let Err(error) = killed {
            error!(%error, "cannot kill what is open");
        }
    }

    /// Ends what is open and whose end can no longer be watched, so that it does not
    /// run on unseen once forgotten: a unit that cannot be stopped is killed.
    async fn end_lost(&self) {
        let game = match &self.current {
            Some(Open::Game(game)) => game,
            Some(Open::Installer { installer, .. }) => {
                if let Err(error) = installer.close().await {
                    error!(%error, "cannot tell whether the installer lost track of has ended");
                }
                return;
            }
            None => return,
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

    async fn take_inhibitor(&mut self) {
        if self.inhibitor.is_some() {
            return;
        }
        match logind::inhibit(Inhibit::Delay).await {
            Ok(fd) => self.inhibitor = Some(fd),
            Err(error) => {
                error!(%error, "cannot delay sleep and shutdown: games are not saved before them")
            }
        }
    }

    /// The current game ended. The profile's new history of it reaches the
    /// state before the end.
    async fn ended(&mut self, input: Input) {
        self.current = None;
        self.record_play().await;
        self.session = None;
        (self.report)(input);
    }

    /// The current game stopped running: records what it was played since
    /// the last record and reports the profile's new history of it.
    async fn record_play(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.paused();
        let Some(length) = session.unrecorded() else {
            return;
        };
        let library = Arc::clone(&self.library);
        let (profile, game) = (session.profile, session.game);
        let recorded = blocking::unblock(move || {
            library.record_session(&profile, &game, SystemTime::now(), length)
        })
        .await;
        match recorded {
            Ok(play) => {
                session.recorded(length);
                if let Some(play) = play {
                    (self.report)(Input::Played { game, play });
                }
            }
            Err(error) => error!(%error, "cannot record the play time"),
        }
    }

    fn report_session(&self) {
        if let Some(session) = &self.session {
            (self.report)(session.length());
        }
    }

    /// Pauses the current game; returns whether it ended instead, as a game
    /// that cannot write its save does. That end is reported like any other.
    async fn pause(&mut self) -> bool {
        if let Some(Open::Installer { installer, .. }) = &self.current {
            return match installer.pause().await {
                Ok(()) => false,
                Err(error) => self.out_of_control(error).await,
            };
        }
        let Some(game) = self.game() else {
            return false;
        };
        self.report_session();
        match game.pause().await {
            Ok(save) => {
                log_paused_save(game, save);
                (self.report)(Input::GameFrozen);
                self.record_play().await;
                false
            }
            Err(error) => self.out_of_control(error).await,
        }
    }

    /// Resumes the current game, with the settings it has yet to take; returns
    /// whether it ended instead.
    async fn resume(&mut self) -> bool {
        if let Some(Open::Installer { installer, .. }) = &self.current {
            return match installer.resume().await {
                Ok(()) => false,
                Err(error) => self.out_of_control(error).await,
            };
        }
        let Some(game) = self.game() else {
            return false;
        };
        let owed = (self.owed != Owed::Nothing).then(|| self.game_settings());
        match game.resume(owed).await {
            Ok(taken) => {
                self.owed = Owed::after(taken);
                if let Some(session) = &mut self.session {
                    session.resumed();
                }
                false
            }
            Err(error) => self.out_of_control(error).await,
        }
    }

    fn game(&self) -> Option<&Game> {
        match &self.current {
            Some(Open::Game(game)) => Some(game),
            Some(Open::Installer { .. }) | None => None,
        }
    }

    /// Has the library install the game of the installer `candidate`, which the player
    /// answers; none when it did not open, or was `cancelled` before. What becomes of the
    /// transfer `id` is reported apart, once the library is done.
    async fn open_installer(
        &self,
        id: TransferId,
        run: TransferRun,
        candidate: Candidate,
        place: Place,
        cancelled: impl Future<Output = ()>,
    ) -> Option<Open> {
        let stopped = {
            let report = self.report.clone();
            move |stopped| report(Input::Transfer(id, run, TransferEvent::Stopped(stopped)))
        };
        let engine = self.engines.for_system(SystemId::Pc).cloned();
        let (None, Some(engine)) = (&self.current, engine) else {
            stopped(TransferStopped::Closed);
            return None;
        };
        (self.report)(asks_for_keyboard(None));
        let interrupt = Arc::new(Interrupt::new());
        let (opened, opening) = async_channel::bounded(1);
        let spawned = thread::Builder::new().name("installer".into()).spawn({
            let (library, report) = (Arc::clone(&self.library), self.report.clone());
            let (interrupt, stopped) = (Arc::clone(&interrupt), stopped.clone());
            let games = self.games.clone();
            move || {
                let opener = Opener {
                    games,
                    engine,
                    opened,
                };
                match library.install_answered(&candidate, place, &opener, &interrupt) {
                    Ok(game) => {
                        if let Some(game) = game {
                            report(Input::Import(Report::Imported(game)));
                        }
                        report(Input::Transfer(id, run, TransferEvent::Done));
                    }
                    Err(end) => stopped(installers::stopped(end)),
                }
            }
        });
        if let Err(error) = spawned {
            error!(%error, "cannot open an installer");
            stopped(TransferStopped::Closed);
            return None;
        }
        let installer = match future::select(pin!(opening.recv()), pin!(cancelled)).await {
            Either::Left((opened, _)) => opened.ok()?,
            Either::Right(((), opening)) => {
                interrupt.stop();
                if let Ok(installer) = opening.await
                    && let Err(error) = close(&installer).await
                {
                    error!(%error, "cannot close an installer that opened too late");
                }
                return None;
            }
        };
        Some(Open::Installer {
            installer,
            interrupt,
        })
    }

    async fn start(
        &self,
        profile: ProfileId,
        title: &hearth_library::Game,
        program: &ProgramSettings,
        cancelled: impl Future<Output = ()>,
    ) -> Result<Game, StartError> {
        if self.current.is_some() {
            return Err(StartError::Busy);
        }
        let engine = self
            .engines
            .for_system(title.system)
            .ok_or(StartError::NoEngine(title.system))?;
        let files = title.reachable_files()?;
        let library = Arc::clone(&self.library);
        let game = title.clone();
        let (save_dir, recipe) = blocking::unblock(move || {
            library
                .create_save_dir(&profile, &game.id)
                .map(|save_dir| (save_dir, library.recipe(&game)))
        })
        .await?;
        let save_dir = save_dir.ok_or(StartError::NoProfile(profile))?;
        (self.report)(asks_for_keyboard(recipe.as_ref()));
        // Read at each start: it is written again when the compositor starts again.
        let machine = Machine::read().unwrap_or_else(|error| {
            warn!(%error, "nothing is known of the machine");
            Machine::default()
        });
        let game = self
            .games
            .start(
                Launch {
                    engine,
                    system: title.system,
                    game: title.id,
                    profile,
                    content: &files.content,
                    content_dir: files.content_dir.as_deref(),
                    installed: title.installed,
                    save_dir: &save_dir,
                    picture: self.settings.preferences.picture,
                    vibration: self.settings.preferences.vibration,
                    gpu: machine.gpu.as_deref(),
                    gpu_power: machine.gpu_power,
                    vulkan: machine.vulkan,
                    program,
                    network: recipe.as_ref().is_some_and(|recipe| recipe.network),
                    app: recipe
                        .filter(|recipe| recipe.kind == Kind::App)
                        .map(|recipe| App {
                            drives: recipe.drives,
                        }),
                },
                cancelled,
            )
            .await?;
        Ok(game)
    }
}

/// Ends an installer, whatever it installed.
async fn close(installer: &OpenInstaller) -> hearth_games::Result<()> {
    installer.close().await?;
    match installer.ended().await {
        Err(hearth_games::Error::ManagerGone) => Err(hearth_games::Error::ManagerGone),
        Ok(()) | Err(_) => Ok(()),
    }
}

fn asks_for_keyboard(recipe: Option<&Recipe>) -> Input {
    Input::AsksForKeyboard(recipe.is_some_and(|recipe| recipe.keyboard_on_request))
}

/// Resolves when a stop comes; the other commands until then are left in
/// `waiting`. Never once the shell closes: a game that starts then goes on,
/// for the next shell to adopt.
async fn stop_asked(commands: &async_channel::Receiver<Command>, waiting: &mut VecDeque<Command>) {
    while let Ok(command) = commands.recv().await {
        match command {
            Command::Stop => return,
            command => waiting.push_back(command),
        }
    }
    future::pending().await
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

#[cfg(test)]
mod tests {
    use hearth_games::InvalidGameId;

    use super::*;

    #[test]
    fn a_start_is_cancelled_by_a_stop_and_leaves_the_other_commands_in_order() {
        let (sender, commands) = async_channel::unbounded();
        let added = profiles::Request::Add {
            avatar: "cubes/fox",
        };
        let removed = profiles::Request::Remove(ProfileId::generate());
        for command in [
            Command::TakeInhibitor,
            Command::Profile(added.clone()),
            Command::Shown,
            Command::Profile(removed.clone()),
            Command::Stop,
            Command::ReleaseInhibitor,
        ] {
            assert!(sender.try_send(command).is_ok());
        }
        let mut waiting = VecDeque::new();
        async_io::block_on(stop_asked(&commands, &mut waiting));
        assert!(matches!(
            waiting.make_contiguous(),
            [
                Command::TakeInhibitor,
                Command::Profile(first),
                Command::Shown,
                Command::Profile(second),
            ] if (&*first, &*second) == (&added, &removed)
        ));
        assert!(matches!(commands.try_recv(), Ok(Command::ReleaseInhibitor)));

        drop(sender);
        let asked = stop_asked(&commands, &mut waiting).now_or_never();
        assert_eq!(asked, None, "a shell that closes cancels nothing");
    }

    #[test]
    fn play_time_is_recorded_once_and_keeps_its_fractions() -> Result<(), InvalidGameId> {
        let mut session = Session::new(ProfileId::generate(), format!("{:064x}", 1).parse()?, true);
        session.length = Duration::from_millis(1700);
        session.played = session.length;
        session.paused();
        assert_eq!(session.unrecorded(), None, "it never came to the front");

        session.shown = true;
        let first = Duration::from_secs(1);
        assert_eq!(session.unrecorded(), Some(first));
        assert_eq!(session.unrecorded(), Some(first), "until it is recorded");
        session.recorded(first);
        assert_eq!(session.unrecorded(), None, "it has not run since");
        assert!(session.length >= Duration::from_millis(1700));
        assert_eq!(session.length - session.played, first);

        session.resumed();
        session.played += Duration::from_millis(400);
        session.paused();
        assert_eq!(session.unrecorded(), Some(first));
        Ok(())
    }
}
