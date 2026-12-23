//! What the failure screen asks of the system: to stop the games, to restart,
//! to erase everything. It also hears of a restart or a power off that
//! something else asks for, such as a long press of the power key.

use std::path::Path;

use async_channel::Receiver;
use async_io::Timer;
use futures_util::{StreamExt, future};
use hearth_games::{Games, Recovered};
use hearth_system::bus::{RECONNECT_AFTER, system, system_waiting};
use hearth_system::system_units;
use tracing::{error, info};
use zbus::Connection;

use crate::state::Input;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    StopGames,
    Restart,
    Reset,
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Login {
    fn reboot(&self, interactive: bool) -> zbus::Result<()>;

    #[zbus(signal)]
    fn prepare_for_shutdown(&self, start: bool) -> zbus::Result<()>;
}

/// Serves `commands`, each on its own, and follows logind, for as long as the
/// process lives. `player_data` is the directory that games have their part of.
pub async fn serve(player_data: &Path, commands: Receiver<Command>, report: impl Fn(Input)) {
    let report = &report;
    future::join(
        commands.for_each_concurrent(None, |command| async move {
            let answer = match command {
                Command::StopGames => {
                    if let Err(error) = stop_games(player_data).await {
                        error!(%error, "cannot stop the games");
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
            };
            if let Some(answer) = answer {
                report(answer);
            }
        }),
        watch_shutdown(report),
    )
    .await;
}

/// Stops the games that the shell left, played or suspended, and waits until
/// each has written its save.
async fn stop_games(player_data: &Path) -> hearth_games::Result<()> {
    for left in Games::connect(player_data).await?.recover().await? {
        if let Recovered::Running(game) | Recovered::Paused(game, _) = left {
            let exit = game.stop().await?;
            info!(unit = %game.unit(), ?exit, "game stopped");
        }
    }
    Ok(())
}

async fn restart() -> zbus::Result<()> {
    let interactive = false;
    LoginProxy::new(&system().await?)
        .await?
        .reboot(interactive)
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

/// Follows logind until the bus connection ends; `following` runs once it
/// does.
async fn follow_shutdown(
    bus: &Connection,
    report: &impl Fn(Input),
    following: impl FnOnce(),
) -> zbus::Result<()> {
    let login = LoginProxy::new(bus).await?;
    let mut announced = login.receive_prepare_for_shutdown().await?;
    following();
    while let Some(signal) = announced.next().await {
        report(if signal.args()?.start {
            Input::ShuttingDown
        } else {
            Input::ShutdownCancelled
        });
    }
    Ok(())
}
