//! Headphones in pairing mode, paired as the shell does, that then receive the session's sound.
//! They tell on the host that it reached them (`bluetooth.py`).

use std::io::Write;
use std::pin::pin;
use std::process::{Command as Process, Stdio};

use anyhow::{Context, Result, bail, ensure};
use futures_util::future::{self, Either};
use hearth_wireless::bluetooth::{Command, Event, Kind, serve};

use crate::service::Service;

/// Their name in `bluetooth.py`.
const HEADPHONES: &str = "Hearth Test Headphones";
const RATE: usize = 48_000;
/// Long enough for the session's sound to move to the headphones as they connect.
const SECONDS: usize = 15;
/// A square wave of 480 Hz, in frames.
const HALF_PERIOD: usize = 50;
const LEVEL: i16 = 8_000;

pub async fn check() -> Result<()> {
    let (commands, received) = async_channel::unbounded();
    let (reports, events) = async_channel::unbounded();
    let client = serve(received, |event| {
        let _ = reports.try_send(event);
    });
    let checks = pair(Service::new(commands, events));
    match future::select(pin!(checks), pin!(client)).await {
        Either::Left((result, _)) => result?,
        Either::Right(_) => bail!("the Bluetooth client stopped"),
    }
    play()
}

async fn pair(service: Service<Command, Event>) -> Result<()> {
    service.send(Command::StartSearch).await?;
    let headphones = service
        .wait("headphones-found", |event| match event {
            Event::Found(devices) => devices
                .iter()
                .find(|device| device.kind == Kind::Audio && device.name == HEADPHONES)
                .map(|device| device.id.clone()),
            _ => None,
        })
        .await?;
    service.send(Command::Pair(headphones.clone())).await?;
    service
        .wait("headphones-paired", |event| match event {
            Event::PairingEnded { device, result } if *device == headphones => Some(*result),
            _ => None,
        })
        .await??;
    service.send(Command::StopSearch).await
}

fn play() -> Result<()> {
    let mut player = Process::new("pw-cat")
        .args(["--playback", "--raw", "--format=s16", "--channels=2", "-"])
        .arg(format!("--rate={RATE}"))
        .stdin(Stdio::piped())
        .spawn()
        .context("failed to start pw-cat")?;
    let sound: Vec<u8> = (0..RATE * SECONDS)
        .flat_map(|frame| {
            let sample = if (frame / HALF_PERIOD).is_multiple_of(2) {
                LEVEL
            } else {
                -LEVEL
            };
            [sample; 2]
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
