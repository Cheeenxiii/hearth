//! The USB gamepad as a player holds it: recordings replayed on time, and
//! single presses.

use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use evdev::{AbsoluteAxisCode, EventType, InputEvent, KeyCode};

use crate::gadget::Gadget;
use crate::recording::Recording;
use crate::xpad::Pad;

/// How long a press is held, and the pause after it, so that each report
/// travels through InputPlumber before the next.
const PRESS_TIME: Duration = Duration::from_millis(100);
/// How long a hold lasts: more than the 500 ms after which the shell opens the menu.
const HOLD_TIME: Duration = Duration::from_secs(1);

/// A control pressed and released, as the shell's actions name them.
#[derive(Clone, Copy, Debug)]
pub enum Press {
    A,
    Home,
    Up,
    Down,
    Right,
}

impl Press {
    fn event(self, pressed: bool) -> InputEvent {
        let value = i32::from(pressed);
        match self {
            Self::A => InputEvent::new(EventType::KEY.0, KeyCode::BTN_SOUTH.0, value),
            Self::Home => InputEvent::new(EventType::KEY.0, KeyCode::BTN_MODE.0, value),
            Self::Up => {
                InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0Y.0, -value)
            }
            Self::Down => {
                InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0Y.0, value)
            }
            Self::Right => {
                InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_HAT0X.0, value)
            }
        }
    }
}

fn udevadm(arguments: &[&str]) -> Result<String> {
    let output = Command::new("udevadm")
        .args(arguments)
        .output()
        .context("running udevadm")?;
    ensure!(
        output.status.success(),
        "udevadm {} failed with {}",
        arguments.join(" "),
        output.status
    );
    String::from_utf8(output.stdout).context("reading udevadm's answer")
}

pub struct Controller {
    gadget: Gadget,
    pad: Pad,
}

impl Controller {
    pub fn connect() -> Result<Self> {
        Ok(Self {
            gadget: Gadget::connect().context("connecting the USB gamepad")?,
            pad: Pad::default(),
        })
    }

    /// Fails if udev gives the player's session the gamepad itself, whose input games must get
    /// from InputPlumber alone.
    pub fn check_out_of_reach(&self) -> Result<()> {
        let node = self.gadget.event_node()?;
        udevadm(&["settle"])?;
        let tags = udevadm(&[
            "info",
            "--query=property",
            "--property=CURRENT_TAGS",
            "--value",
            &node,
        ])?;
        ensure!(
            !tags.split(':').any(|tag| tag.trim() == "uaccess"),
            "the player's session can read {node}, the physical gamepad"
        );
        Ok(())
    }

    /// Replays `recording` from now, keeping its timing.
    pub fn replay(&mut self, recording: &Recording) -> Result<()> {
        let mut deadline = Instant::now();
        for step in recording.steps() {
            deadline += step.delay;
            thread::sleep(deadline.saturating_duration_since(Instant::now()));
            for event in &step.events {
                self.pad.apply(event);
            }
            self.send()?;
        }
        Ok(())
    }

    pub fn press(&mut self, press: Press) -> Result<()> {
        self.press_for(press, PRESS_TIME)
    }

    pub fn hold(&mut self, press: Press) -> Result<()> {
        self.press_for(press, HOLD_TIME)
    }

    fn press_for(&mut self, press: Press, length: Duration) -> Result<()> {
        for (pressed, pause) in [(true, length), (false, PRESS_TIME)] {
            self.pad.apply(&press.event(pressed));
            self.send()?;
            thread::sleep(pause);
        }
        Ok(())
    }

    fn send(&mut self) -> Result<()> {
        self.gadget
            .send(&self.pad.report())
            .context("sending an input report")
    }
}
