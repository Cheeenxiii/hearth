//! Headphones in pairing mode, paired from the player's session, that then receive its sound.
//! They tell on the host that it reached them (`bluetooth.py`).
//!
//! BlueZ is asked directly: the shell runs its own Bluetooth client, and a second one would
//! contend with it for the adapter's switches.

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use async_io::Timer;
use zbus::fdo::{ManagedObjects, ObjectManagerProxy};
use zbus::{Connection, OwnedObjectPath, Proxy};

use crate::service::TIMEOUT;

/// Their name in `bluetooth.py`.
const HEADPHONES: &str = "Hearth Test Headphones";
const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const POLL_INTERVAL: Duration = Duration::from_millis(500);

const RATE: usize = 48_000;
const SECONDS: usize = 5;
/// A square wave of 480 Hz, in frames.
const HALF_PERIOD: usize = 50;
const LEVEL: i16 = 8_000;

pub async fn check() -> Result<()> {
    let bus = Connection::system().await?;
    let objects = ObjectManagerProxy::new(&bus, BLUEZ, "/").await?;

    let adapter = until("bluetooth-searching", async || {
        let adapter = objects
            .get_managed_objects()
            .await?
            .into_iter()
            .find_map(|(path, interfaces)| interfaces.contains_key(ADAPTER).then_some(path))
            .context("no adapter")?;
        let adapter = Proxy::new(&bus, BLUEZ, adapter, ADAPTER).await?;
        adapter.call_method("StartDiscovery", &()).await?;
        Ok(adapter)
    })
    .await?;
    let headphones = until("headphones-found", async || {
        named(objects.get_managed_objects().await?, HEADPHONES).context("not in range")
    })
    .await?;
    adapter.call_method("StopDiscovery", &()).await?;

    let headphones = Proxy::new(&bus, BLUEZ, headphones, DEVICE).await?;
    headphones.call_method("Pair", &()).await?;
    println!("check=headphones-paired");
    headphones.set_property("Trusted", true).await?;
    until("headphones-connected", async || {
        Ok(headphones.call_method("Connect", &()).await.map(drop)?)
    })
    .await?;
    until("sound-moved-to-headphones", async || {
        default_sink_is(HEADPHONES)
    })
    .await?;
    play()
}

/// The device called `name`.
fn named(objects: ManagedObjects, name: &str) -> Option<OwnedObjectPath> {
    objects.into_iter().find_map(|(path, interfaces)| {
        let called = interfaces.get(DEVICE)?.get("Name")?;
        (called.downcast_ref::<&str>().ok()? == name).then_some(path)
    })
}

/// Tries `step` until it succeeds.
async fn until<T>(what: &str, mut step: impl AsyncFnMut() -> Result<T>) -> Result<T> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match step().await {
            Ok(done) => {
                println!("check={what}");
                return Ok(done);
            }
            Err(error) if Instant::now() >= deadline => return Err(error).context(what.to_owned()),
            Err(_) => Timer::after(POLL_INTERVAL).await,
        };
    }
}

fn default_sink_is(name: &str) -> Result<()> {
    let sink = Command::new("wpctl")
        .args(["inspect", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .context("failed to start wpctl")?;
    let sink = String::from_utf8_lossy(&sink.stdout);
    if !sink.contains(&format!("node.description = \"{name}\"")) {
        bail!("another output is in use: {sink}");
    }
    Ok(())
}

fn play() -> Result<()> {
    let mut player = Command::new("pw-cat")
        .args(["--playback", "--raw", "--format=s16", "--channels=2", "-"])
        .arg(format!("--rate={RATE}"))
        .stdin(Stdio::piped())
        .spawn()
        .context("failed to start pw-cat")?;
    let sound: Vec<u8> = (0..RATE * SECONDS)
        .flat_map(|frame| {
            let high = (frame / HALF_PERIOD).is_multiple_of(2);
            [if high { LEVEL } else { -LEVEL }; 2]
        })
        .flat_map(i16::to_le_bytes)
        .collect();
    player
        .stdin
        .take()
        .context("pw-cat has no input")?
        .write_all(&sound)?;
    let status = player.wait()?;
    ensure!(status.success(), "pw-cat ended with {status}");
    println!("check=sound-played");
    Ok(())
}
