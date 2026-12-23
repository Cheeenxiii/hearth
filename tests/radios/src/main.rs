//! Drives a cable and Wi-Fi networks with the client of the shell, against the image's own
//! NetworkManager.
//!
//! Runs in the player's session, so it also proves what polkit and the D-Bus policies let
//! that session do. The radios are the kernel's simulated ones: `hostapd.conf` describes
//! the networks in range.
//!
//! Logs `check=<name>` after each check, then `done`; the first failure ends the run.

mod network;
mod service;

use std::process::ExitCode;

fn main() -> ExitCode {
    tracing_subscriber::fmt().without_time().init();
    match async_io::block_on(network::check()) {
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
