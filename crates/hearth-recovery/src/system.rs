//! What the failure screen asks of the system: to stop the games, to restart,
//! to erase everything. It also hears of a restart or a power off that
//! something else asks for, such as a long press of the power key, and holds it
//! back while a game writes its save.

use std::path::Path;

use async_channel::Receiver;
use async_io::Timer;
use futures_util::lock::Mutex;
use futures_util::{StreamExt, future, stream};
use hearth_games::{Game, Games, Recovered};
use hearth_system::bus::{RECONNECT_AFTER, system, system_waiting};
use hearth_system::system_units;
use tracing::{error, info, warn};
use zbus::{Connection, OwnedFd};

use crate::state::Input;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    ResumeGame,
    StopGames,
    Restart,
    Reset,
    AllowShutdown,
    DelayShutdown,
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Login {
    fn reboot(&self, interactive: bool) -> zbus::Result<()>;

    /// Holds `what` back until the descriptor is closed.
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<OwnedFd>;

    #[zbus(property(emits_changed_signal = "false"))]
    fn preparing_for_shutdown(&self) -> zbus::Result<bool>;

    #[zbus(signal)]
    fn prepare_for_shutdown(&self, start: bool) -> zbus::Result<()>;
}

/// Serves `commands`, each on its own, and follows logind, for as long as the
/// process lives. `player_data` is the directory that games have their part of.
pub async fn serve(player_data: &Path, commands: Receiver<Command>, report: impl Fn(Input)) {
    let report = &report;
    let games = &Mutex::new(GamesLeft::default());
    let delay = &Mutex::new(None);
    let commands = stream::once(future::ready(Command::DelayShutdown)).chain(commands);
    future::join(
        commands.for_each_concurrent(None, |command| async move {
            let answer = match command {
                Command::ResumeGame => {
                    if let Err(error) = games.lock().await.resume(player_data).await {
                        error!(%error, "cannot look for a paused game");
                    }
                    None
                }
                Command::StopGames => {
                    if let Err(error) = games.lock().await.stop(player_data).await {
                        error!(%error, "cannot look for the games to stop");
                    }
                    Some(Input::GamesStopped)
                }
                Command::Restart => match restart().await {
                    // logind announces it.
                    Ok(()) => None,
                    Err(error) => {
                        error!(%error, "cannot restart the console");
                        Some(Input::RequestRefused)
                    }
                },
                Command::Reset => Some(match reset().await {
                    // The bus goes away as the console restarts.
                    Ok(()) | Err(system_units::Error::Lost) => Input::ShuttingDown,
                    Err(error) => {
                        error!(%error, "cannot reset the console");
                        Input::RequestRefused
                    }
                }),
                Command::AllowShutdown => {
                    delay.lock().await.take();
                    None
                }
                Command::DelayShutdown => {
                    let mut delay = delay.lock().await;
                    if delay.is_none() {
                        *delay = delay_shutdown()
                            .await
                            .inspect_err(|error| error!(%error, "cannot delay a shutdown"))
                            .ok();
                    }
                    None
                }
            };
            if let Some(answer) = answer {
                report(answer);
            }
        }),
        watch_shutdown(report),
    )
    .await;
}

/// The games that the shell left. A handle keeps the display socket of its
/// game, so one that goes on keeps its handle.
#[derive(Default)]
struct GamesLeft(Vec<Game>);

impl GamesLeft {
    /// Lets the games that were paused go on. One that cannot is stopped.
    async fn resume(&mut self, player_data: &Path) -> hearth_games::Result<()> {
        for left in Games::connect(player_data).await?.recover().await? {
            let game = match left {
                Recovered::Running(game) => game,
                Recovered::Paused(game, _) => {
                    if let Err(error) = game.resume(None).await {
                        warn!(unit = %game.unit(), %error, "cannot resume the game, stopping it");
                        stop(&game).await;
                        continue;
                    }
                    info!(unit = %game.unit(), "game resumed");
                    game
                }
                Recovered::Exited { .. } => continue,
            };
            self.0.push(game);
        }
        Ok(())
    }

    /// Stops the games, played or suspended, and waits until each has written
    /// its save.
    async fn stop(&mut self, player_data: &Path) -> hearth_games::Result<()> {
        self.0.clear();
        for left in Games::connect(player_data).await?.recover().await? {
            if let Recovered::Running(game) | Recovered::Paused(game, _) = left {
                stop(&game).await;
            }
        }
        Ok(())
    }
}

async fn stop(game: &Game) {
    match game.stop().await {
        Ok(exit) => info!(unit = %game.unit(), ?exit, "game stopped"),
        Err(error) => error!(unit = %game.unit(), %error, "cannot stop the game"),
    }
}

async fn restart() -> zbus::Result<()> {
    let interactive = false;
    LoginProxy::new(&system().await?)
        .await?
        .reboot(interactive)
        .await
}

/// For logind's `InhibitDelayMaxSec` at most.
async fn delay_shutdown() -> zbus::Result<OwnedFd> {
    LoginProxy::new(&system().await?)
        .await?
        .inhibit(
            "shutdown",
            "Hearth",
            "Save the game before the console stops",
            "delay",
        )
        .await
}

/// Without a limit: a late answer would come after the player could choose
/// again.
async fn reset() -> Result<(), system_units::Error> {
    system_units::run(&system_waiting(None).await?, system_units::FACTORY_RESET).await
}

async fn watch_shutdown(report: impl Fn(Input)) {
    let mut lost = false;
    loop {
        let result = match system().await {
            Ok(bus) => follow_shutdown(&bus, &report, || lost = false).await,
            Err(error) => Err(error),
        };
        if !std::mem::replace(&mut lost, true) {
            let error = result.err().map(|error| error.to_string());
            error!(error, "cannot follow logind");
        }
        Timer::after(RECONNECT_AFTER).await;
    }
}

fn report_shutdown(under_way: bool, report: &impl Fn(Input)) {
    report(if under_way {
        Input::ShuttingDown
    } else {
        Input::ShutdownCancelled
    });
}

/// Follows logind until the bus connection ends; `following` runs once it
/// does.
async fn follow_shutdown(
    bus: &Connection,
    report: &impl Fn(Input),
    following: impl FnOnce(),
) -> zbus::Result<()> {
    let login = LoginProxy::new(bus).await?;
    let announced = login.receive_prepare_for_shutdown().await?;
    let started = login.inner().receive_owner_changed().await?;
    let mut events = stream::select(
        announced.map(Some),
        started.filter_map(|owner| future::ready(owner.map(|_| None))),
    );
    following();
    report_shutdown(login.preparing_for_shutdown().await?, report);
    while let Some(event) = events.next().await {
        let under_way = match event {
            Some(signal) => signal.args()?.start,
            None => login.preparing_for_shutdown().await?,
        };
        report_shutdown(under_way, report);
    }
    Ok(())
}
