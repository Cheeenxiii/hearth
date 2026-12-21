//! Replays a controller recording through a virtual gamepad.
//!
//! The gamepad is a uinput device that the guest sees as a Bluetooth gamepad
//! connecting (see `pad.rs`). Level 3 scenarios use it to drive the console
//! with a controller alone.

mod pad;
mod recording;

use std::{fs, path::PathBuf, thread, time::Instant};

use anyhow::{Context, Result};
use clap::Parser;

use crate::recording::Recording;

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

    let mut gamepad = pad::create().context("creating the virtual gamepad")?;
    println!("gamepad connected");
    let mut deadline = Instant::now();
    for step in recording.steps() {
        deadline += step.delay;
        thread::sleep(deadline.saturating_duration_since(Instant::now()));
        gamepad
            .emit(&step.events)
            .context("writing to the virtual gamepad")?;
    }
    println!("replay done");
    Ok(())
}
