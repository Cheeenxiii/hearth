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
use zbus::proxy::CacheProperties;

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
    #[zbus(property)]
    fn save_error(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn picture(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn set_picture(&self, value: &str) -> zbus::Result<()>;
    #[zbus(property)]
    fn surround(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn set_surround(&self, value: &str) -> zbus::Result<()>;
    #[zbus(property)]
    fn fill_screen(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_fill_screen(&self, value: bool) -> zbus::Result<()>;
    #[zbus(property)]
    fn discs(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn disc(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn set_disc(&self, value: u32) -> zbus::Result<()>;
    #[zbus(property)]
    fn disc_error(&self) -> zbus::Result<bool>;
}

/// A connection to an engine's control socket.
pub struct GameClient {
    /// Reads every property from the engine, so that what a test reads does
    /// not depend on when the client processed an announcement.
    proxy: Game1Proxy<'static>,
    /// Caches the properties from the announcements, for [`GameClient::watch_state`].
    announced: Game1Proxy<'static>,
}

impl GameClient {
    /// Connects to the engine listening on `path`.
    pub fn connect(path: &Path) -> anyhow::Result<GameClient> {
        let stream = UnixStream::connect(path)
            .with_context(|| format!("cannot connect to {}", path.display()))?;
        let (proxy, announced) = zbus::block_on(async {
            let connection = Builder::unix_stream(stream).p2p().build().await?;
            let proxy = Game1Proxy::builder(&connection)
                .cache_properties(CacheProperties::No)
                .build()
                .await?;
            Ok::<_, zbus::Error>((proxy, Game1Proxy::new(&connection).await?))
        })
        .context("cannot set up the D-Bus connection")?;
        Ok(GameClient { proxy, announced })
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

    /// Reads the `SaveError` property: `""`, `"no-space"` or `"failed"`.
    pub fn save_error(&self) -> anyhow::Result<String> {
        zbus::block_on(self.proxy.save_error()).context("cannot read SaveError")
    }

    /// Reads the `Picture` property: `"sharp"`, `"soft"` or `"original"`.
    pub fn picture(&self) -> anyhow::Result<String> {
        zbus::block_on(self.proxy.picture()).context("cannot read Picture")
    }

    /// Writes `Picture`; returns when the engine has committed a frame drawn
    /// with the value, or refused it.
    pub fn set_picture(&self, value: &str) -> zbus::Result<()> {
        zbus::block_on(self.proxy.set_picture(value))
    }

    /// Reads the `Surround` property: `"black"` or `"blurred"`.
    pub fn surround(&self) -> anyhow::Result<String> {
        zbus::block_on(self.proxy.surround()).context("cannot read Surround")
    }

    /// Writes `Surround`; returns when the engine has committed a frame drawn
    /// with the value, or refused it.
    pub fn set_surround(&self, value: &str) -> zbus::Result<()> {
        zbus::block_on(self.proxy.set_surround(value))
    }

    /// Reads the `FillScreen` property.
    pub fn fill_screen(&self) -> anyhow::Result<bool> {
        zbus::block_on(self.proxy.fill_screen()).context("cannot read FillScreen")
    }

    /// Writes `FillScreen`; returns when the engine has committed a frame drawn
    /// with the value.
    pub fn set_fill_screen(&self, value: bool) -> zbus::Result<()> {
        zbus::block_on(self.proxy.set_fill_screen(value))
    }

    /// Reads the `Discs` property.
    pub fn discs(&self) -> anyhow::Result<u32> {
        zbus::block_on(self.proxy.discs()).context("cannot read Discs")
    }

    /// Reads the `Disc` property.
    pub fn disc(&self) -> anyhow::Result<u32> {
        zbus::block_on(self.proxy.disc()).context("cannot read Disc")
    }

    /// Writes `Disc`; returns when the engine has recorded the choice.
    pub fn set_disc(&self, value: u32) -> zbus::Result<()> {
        zbus::block_on(self.proxy.set_disc(value))
    }

    /// Reads the `DiscError` property.
    pub fn disc_error(&self) -> anyhow::Result<bool> {
        zbus::block_on(self.proxy.disc_error()).context("cannot read DiscError")
    }

    /// Starts listening for `PropertiesChanged` of `State`. Create the watch
    /// before the action that is expected to change the state, so that the
    /// change cannot be missed.
    pub fn watch_state(&self) -> anyhow::Result<StateWatch> {
        let mut changes = zbus::block_on(self.announced.receive_state_changed());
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
