//! Replays a controller recording through a virtual gamepad.
//!
//! The gamepad is a uinput device with the identity and capabilities that the
//! kernel's xpad driver gives a wired Xbox 360 controller, so the guest sees it
//! as it would see that controller plugged in. Level 3 scenarios use it to
//! drive the console with a controller alone.

mod pad;
mod recording;

use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use clap::Parser;

use crate::recording::Recording;

#[derive(Parser)]
struct Args {
    /// Recording to replay; see `recording.rs` for the format.
    recording: PathBuf,
    /// Times to replay the recording, back to back.
    #[arg(long, default_value_t = 1)]
    repeat: u32,
    /// Time between creating the gamepad and the first step, for the system to
    /// take the new controller.
    #[arg(long, value_parser = parse_millis, default_value = "2000")]
    settle: Duration,
}

fn parse_millis(value: &str) -> Result<Duration, std::num::ParseIntError> {
    value.parse().map(Duration::from_millis)
}

fn main() -> Result<()> {
    let args = Args::parse();
    let text = fs::read_to_string(&args.recording)
        .with_context(|| format!("reading {}", args.recording.display()))?;
    let recording =
        Recording::parse(&text).with_context(|| format!("parsing {}", args.recording.display()))?;

    let mut gamepad = pad::create().context("creating the virtual gamepad")?;
    println!("gamepad ready");
    thread::sleep(args.settle);

    let mut deadline = Instant::now();
    for pass in 1..=args.repeat {
        for step in recording.steps() {
            deadline += step.delay;
            thread::sleep(deadline.saturating_duration_since(Instant::now()));
            gamepad
                .emit(&step.events)
                .context("writing to the virtual gamepad")?;
        }
        println!("replay pass={pass} of={}", args.repeat);
    }
    println!("replay done");
    Ok(())
}
