//! Blocking client for `org.hearth.Game1`, as the shell uses it, to drive the
//! real engine binary's control socket from a level 2 test.

use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::Context;
use futures_util::StreamExt;
use zbus::connection::Builder;
use zbus::proxy;

#[proxy(
    interface = "org.hearth.Game1",
    default_service = "org.hearth.Game1",
    default_path = "/org/hearth/Game1"
)]
trait Game1 {
    fn pause(&self) -> zbus::Result<()>;
    fn resume(&self) -> zbus::Result<()>;
    #[zbus(property)]
    fn state(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn play_time(&self) -> zbus::Result<u64>;
}

/// A connection to an engine's control socket.
pub struct GameClient {
    proxy: Game1Proxy<'static>,
}

impl GameClient {
    /// Connects to the engine listening on `path`.
    pub fn connect(path: &Path) -> anyhow::Result<GameClient> {
        let stream = UnixStream::connect(path)
            .with_context(|| format!("cannot connect to {}", path.display()))?;
        let proxy = zbus::block_on(async {
            let connection = Builder::unix_stream(stream).p2p().build().await?;
            Game1Proxy::new(&connection).await
        })
        .context("cannot set up the D-Bus connection")?;
        Ok(GameClient { proxy })
    }

    /// Calls `Pause()`; returns when the engine has replied.
    pub fn pause(&self) -> anyhow::Result<()> {
        zbus::block_on(self.proxy.pause()).context("Pause() failed")
    }

    /// Calls `Resume()`; returns when the engine has replied.
    pub fn resume(&self) -> anyhow::Result<()> {
        zbus::block_on(self.proxy.resume()).context("Resume() failed")
    }

    /// Reads the `State` property: `"running"` or `"paused"`.
    pub fn state(&self) -> anyhow::Result<String> {
        zbus::block_on(self.proxy.state()).context("cannot read State")
    }

    /// Reads the `PlayTime` property, in seconds.
    pub fn play_time(&self) -> anyhow::Result<u64> {
        zbus::block_on(self.proxy.play_time()).context("cannot read PlayTime")
    }

    /// Starts listening for `PropertiesChanged` of `State`. Create the watch
    /// before the action that is expected to change the state, so that the
    /// change cannot be missed.
    pub fn watch_state(&self) -> anyhow::Result<StateWatch> {
        let mut changes = zbus::block_on(self.proxy.receive_state_changed());
        // The stream starts with the current value, which is not a change.
        zbus::block_on(changes.next()).context("the connection closed")?;
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            zbus::block_on(async {
                while let Some(change) = changes.next().await {
                    let Ok(state) = change.get().await else { break };
                    if sender.send(state).is_err() {
                        break;
                    }
                }
            });
        });
        Ok(StateWatch { changes: receiver })
    }
}

/// `PropertiesChanged` notifications of `State`, from [`GameClient::watch_state`].
pub struct StateWatch {
    changes: mpsc::Receiver<String>,
}

impl StateWatch {
    /// Waits up to `timeout` for the next change and returns the new state.
    pub fn next(&self, timeout: Duration) -> anyhow::Result<String> {
        self.changes
            .recv_timeout(timeout)
            .context("no State change announced")
    }
}
