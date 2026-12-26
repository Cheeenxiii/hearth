//! Captures the sound of a unit: `capture-sound <unit> listen|take`.
//!
//! Standard output gets each block, in the byte order of the machine: its time and that of its
//! arrival, in nanoseconds of `CLOCK_MONOTONIC` (u64), whether it follows the one before (u32),
//! its frames (u32), then its samples (f32). A line `listen` or `take` on standard input changes
//! the mode, and its end ends the capture.

use std::io::{BufRead as _, Write as _, stdin, stdout};
use std::thread;

use anyhow::{Result, bail};
use hearth_capture::sound::{CHANNELS, Mode, Sound};
use rustix::time::{ClockId, clock_gettime};

fn mode(name: &str) -> Result<Mode> {
    match name {
        "listen" => Ok(Mode::Listen),
        "take" => Ok(Mode::Take),
        _ => bail!("unknown mode {name}"),
    }
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::DEBUG)
        .init();
    let mut arguments = std::env::args().skip(1);
    let (Some(unit), Some(first)) = (arguments.next(), arguments.next()) else {
        bail!("usage: capture-sound <unit> listen|take");
    };
    let (sound, mut blocks) = Sound::capture(&unit, mode(&first)?)?;
    let mut output = stdout().lock();
    thread::spawn(move || {
        for line in stdin().lock().lines() {
            line.map_err(anyhow::Error::from)
                .and_then(|line| Ok(sound.set_mode(mode(&line)?)?))?;
        }
        anyhow::Ok(())
    });
    while let Some(block) = blocks.next() {
        let now = clock_gettime(ClockId::Monotonic);
        let arrival = now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64;
        let mut bytes = Vec::with_capacity(24 + size_of_val(block.samples));
        bytes.extend((block.time.as_nanos() as u64).to_ne_bytes());
        bytes.extend(arrival.to_ne_bytes());
        bytes.extend(u32::from(block.follows).to_ne_bytes());
        bytes.extend(((block.samples.len() / CHANNELS) as u32).to_ne_bytes());
        bytes.extend(block.samples.iter().flat_map(|sample| sample.to_ne_bytes()));
        output.write_all(&bytes)?;
        output.flush()?;
    }
    Ok(())
}
