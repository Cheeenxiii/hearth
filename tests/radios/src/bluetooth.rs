//! The first controller of a console without any other input.

use anyhow::{Result, bail};
use futures_util::future::{self, Either};
use hearth_wireless::bluetooth::{Adapter, Command, Event, Kind, serve};
use std::pin::pin;

use crate::service::Service;

/// The name `gamepad.py` gives itself, and its address.
const GAMEPAD: &str = "Hearth Test Gamepad";
const ADDRESS: &str = "f0:f1:f2:f3:f4:f5";

pub async fn check() -> Result<()> {
    let (commands, received) = async_channel::unbounded();
    let (reports, events) = async_channel::unbounded();
    let client = serve(received, |event| {
        let _ = reports.try_send(event);
    });
    let checks = pair(Service::new(commands, events));
    match future::select(pin!(checks), pin!(client)).await {
        Either::Left((result, _)) => result,
        Either::Right(_) => bail!("the Bluetooth client stopped"),
    }
}

async fn pair(service: Service<Command, Event>) -> Result<()> {
    service
        .wait("bluetooth-adapter", |event| {
            matches!(event, Event::Adapter(Adapter::On)).then_some(())
        })
        .await?;
    service.send(Command::StartAutomaticPairing).await?;
    service
        .wait("gamepad-paired", |event| match event {
            Event::Paired(devices) => devices
                .iter()
                .any(|device| {
                    device.name == GAMEPAD
                        && device.address == ADDRESS
                        && device.kind == Kind::Gamepad
                        && device.connected
                })
                .then_some(()),
            _ => None,
        })
        .await?;
    service.send(Command::StopAutomaticPairing).await
}
