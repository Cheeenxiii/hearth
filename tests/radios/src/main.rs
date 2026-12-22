//! Pairs a Bluetooth gamepad and joins Wi-Fi networks as the shell does, with the same
//! client, against the image's own BlueZ and NetworkManager.
//!
//! Runs in the player's session, so it also proves what polkit and the D-Bus policies let
//! that session do. The radios are the kernel's simulated ones: `hostapd.conf` describes
//! the networks in range, and `gamepad.py` is the gamepad.
//!
//! Logs `check=<name>` after each check, then `done`; the first failure ends the run.

mod bluetooth;
mod network;
mod service;

use std::process::ExitCode;

use anyhow::Result;

fn main() -> ExitCode {
    tracing_subscriber::fmt().without_time().init();
    match async_io::block_on(run()) {
        Ok(()) => {
            println!("done");
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("failed: {error:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<()> {
    bluetooth::check().await?;
    network::check().await
}
