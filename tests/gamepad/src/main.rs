//! Replays a controller recording through a USB gamepad.
//!
//! The gamepad is a USB gadget on the guest's dummy host controller with the
//! descriptors of a wired Xbox 360 controller, so the kernel's xpad driver
//! binds it and InputPlumber takes it exactly as they take that controller
//! plugged into a USB port (see `gadget.rs`). Level 3 scenarios use it to
//! drive the console with a controller alone.

mod gadget;
mod recording;
mod xpad;

use std::{fs, path::PathBuf, thread, time::Instant};

use anyhow::{Context, Result};
use clap::Parser;

use crate::{gadget::Gadget, recording::Recording, xpad::Pad};

#[derive(Parser)]
struct Args {
    /// Recording to replay; see `recording.rs` for the format.
    recording: PathBuf,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let text = fs::read_to_string(&args.recording)
        .with_context(|| format!("reading {}", args.recording.display()))?;
    let recording =
        Recording::parse(&text).with_context(|| format!("parsing {}", args.recording.display()))?;

    let mut gadget = Gadget::connect().context("connecting the USB gamepad")?;
    println!("gamepad connected");
    let mut pad = Pad::default();
    let mut deadline = Instant::now();
    for step in recording.steps() {
        deadline += step.delay;
        thread::sleep(deadline.saturating_duration_since(Instant::now()));
        for event in &step.events {
            pad.apply(event);
        }
        gadget
            .send(&pad.report())
            .context("sending an input report")?;
    }
    println!("replay done");
    Ok(())
}
