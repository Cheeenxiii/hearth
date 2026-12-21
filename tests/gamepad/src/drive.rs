//! Drives the console with the gamepad alone, as a player would, waiting
//! for what the shell and the game host log before each next press.

use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::controller::{Controller, Press};
use crate::journal::Journal;
use crate::recording::Recording;

const SHELL: &str = "hearth-shell";
const ENGINE: &str = "hearth-emu";
const COMPOSITOR: &str = "hearth-compositor";

/// The name InputPlumber gives the gamepad, which the compositor logs as the `name`
/// field of the controller it registers; another controller, such as a handheld's own,
/// may register at the same time.
const GAMEPAD_NAME: (&str, &str) = ("F_NAME", "Microsoft X-Box 360 pad");

/// Waits from power on, on an emulated machine without hardware acceleration.
const BOOT_TIMEOUT: Duration = Duration::from_secs(180);
/// Waits for a step the shell or the game host takes on a press.
const STEP_TIMEOUT: Duration = Duration::from_secs(60);

pub struct Driver {
    controller: Controller,
    journal: Journal,
}

impl Driver {
    /// Waits for home, then plugs the gamepad in and waits until the shell
    /// can be driven with it.
    pub fn start() -> Result<Self> {
        let mut journal = Journal::follow()?;
        journal.wait(SHELL, "home shown", BOOT_TIMEOUT)?;
        let controller = Controller::connect()?;
        journal.wait_with(
            COMPOSITOR,
            "controller registered",
            GAMEPAD_NAME,
            STEP_TIMEOUT,
        )?;
        Ok(Self {
            controller,
            journal,
        })
    }

    /// Starts the first game of the library from an empty recent row: A on the
    /// Library tile, then A on the first game.
    pub fn launch_first_game(&mut self) -> Result<()> {
        self.controller.press(Press::A)?;
        self.controller.press(Press::A)?;
        self.wait(SHELL, "game launched")?;
        println!("game launched");
        Ok(())
    }

    /// Replays `recording` over and over for `length`, then to its end.
    pub fn play(&mut self, recording: &Recording, length: Duration) -> Result<()> {
        let end = Instant::now() + length;
        while Instant::now() < end {
            self.controller.replay(recording)?;
        }
        println!("played for {}s", length.as_secs());
        Ok(())
    }

    /// From the game to home and back: HOME opens the menu over the paused
    /// game, Home in the menu shows home, and A on the suspended game resumes
    /// it.
    pub fn round_trip(&mut self) -> Result<()> {
        self.controller.press(Press::Home)?;
        // The controller's input reaches the shell only once the game has
        // paused; until then it may still reach the game.
        self.wait(ENGINE, "paused")?;
        self.controller.press(Press::Down)?;
        self.controller.press(Press::A)?;
        self.wait(SHELL, "home shown")?;
        self.controller.press(Press::A)?;
        self.wait(SHELL, "game resumed")?;
        self.wait(ENGINE, "resumed")?;
        Ok(())
    }

    /// Replays `recording` once.
    pub fn replay(&mut self, recording: &Recording) -> Result<()> {
        self.controller.replay(recording)
    }

    /// Waits for the next entry that `identifier` logs with exactly `message`, saying so
    /// first, so that the journal shows where a failed drive stopped.
    fn wait(&mut self, identifier: &str, message: &str) -> Result<()> {
        println!("waiting for {identifier}: {message}");
        self.journal.wait(identifier, message, STEP_TIMEOUT)?;
        Ok(())
    }

    /// Kills the shell as a crash would, and waits for its replacement.
    pub fn kill_shell(&mut self) -> Result<()> {
        let status = Command::new("systemctl")
            .args([
                "--user",
                "--machine=hearth@.host",
                "kill",
                "--signal=SIGKILL",
                "hearth-shell.service",
            ])
            .status()
            .context("running systemctl")?;
        if !status.success() {
            bail!("killing the shell failed with {status}");
        }
        println!("shell killed");
        self.wait(SHELL, "ready")?;
        Ok(())
    }
}
