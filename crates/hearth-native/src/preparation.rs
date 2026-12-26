//! What a recipe has its program do with the player's files, once, during the
//! installation ([ADR 0041](../../../docs/adr/0041-recipes.md)).
//!
//! What it writes is staged: a failure needs no care, and the service manager
//! may kill the engine at any time.

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead as _, BufReader, PipeReader, Read as _};
use std::process::{ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use hearth_engine::unit::{notify_progress, runtime_directory};
use hearth_program::child::signal_all;
use hearth_program::layers::{Mounts, Saves, remove_tree};
use hearth_program::{Exit, Failure, StatusContext as _, namespace};
use hearth_recipe::Command;
use rustix::io::Errno;
use rustix::process::{Signal, WaitOptions, waitpid};

use crate::layers::{Installed, PLAYER_LAYERS, SETUP};
use crate::{Prepare, program};

/// The program ended with another status than 0, or by a signal.
const REFUSED: u8 = 3;

/// Of its output, what is kept for the player: the last lines, and the bytes of
/// one.
const LINES_KEPT: usize = 20;
const LINE_LIMIT: u64 = 400;

/// The file in `setup/` that has these lines after a refusal.
const OUTPUT: &str = "output";

pub fn run(prepare: &Prepare) -> Result<u8, Failure> {
    namespace::enter().status(Exit::FAILURE)?;
    let recipe = program::read_recipe(&prepare.recipe).status(Exit::CONTENT)?;
    let installed = Installed::open(&prepare.content_dir, &["files"]).status(Exit::CONTENT)?;
    let command = recipe
        .preparation(installed.given())
        .context("the recipe prepares nothing")
        .status(Exit::CONTENT)?;
    let setup = prepare.content_dir.join(SETUP);
    let layers = Saves::open(&setup, PLAYER_LAYERS).status(Exit::FAILURE)?;
    let cache = setup.join("cache");

    let mut mounts = Mounts::default();
    let runtime = runtime_directory().status(Exit::FAILURE)?;
    installed
        .mount(&mut mounts, &layers, &cache)
        .and_then(|()| {
            [&prepare.content_dir, &runtime]
                .into_iter()
                .try_for_each(|directory| mounts.hide(directory))
        })
        .status(Exit::FAILURE)?;
    let (status, lines) = follow(&command)?;
    mounts
        .unmount()
        .and_then(|()| layers.remove_work())
        .and_then(|()| remove_tree(&cache))
        .status(Exit::FAILURE)?;
    if status.success() {
        tracing::info!("prepared");
        return Ok(0);
    }
    tracing::warn!(%status, "the preparation failed");
    fs::write(setup.join(OUTPUT), lines.join("\n")).status(Exit::FAILURE)?;
    Ok(REFUSED)
}

/// Runs `command` until its first process ends, and ends the others: its
/// status and the last lines of its output.
fn follow(command: &Command) -> Result<(ExitStatus, Vec<String>), Failure> {
    let (reader, writer) = std::io::pipe().status(Exit::FAILURE)?;
    let mut process = program::process(command)
        .context("the preparation starts nothing")
        .status(Exit::CONTENT)?;
    process
        .stdin(Stdio::null())
        .stdout(writer.try_clone().status(Exit::FAILURE)?)
        .stderr(writer);
    let mut first = program::spawn(&mut process)?;
    // It holds the end of the pipe that the program writes to.
    drop(process);
    let output = thread::spawn(|| {
        let mut progress = Progress::default();
        last_lines(reader, |thousandths| progress.tell(thousandths))
    });
    let status = first.wait().status(Exit::FAILURE)?;
    signal_all(Signal::KILL).status(Exit::FAILURE)?;
    while !matches!(waitpid(None, WaitOptions::empty()), Err(Errno::CHILD)) {}
    let lines = output
        .join()
        .map_err(|_| anyhow::anyhow!("the output of the preparation was not read"))
        .status(Exit::FAILURE)?;
    Ok((status, lines))
}

/// How far the program says it is, for the service manager, which hears no more
/// than a bar can show.
#[derive(Default)]
struct Progress(Option<(Instant, u32)>);

impl Progress {
    const INTERVAL: Duration = Duration::from_millis(100);

    fn tell(&mut self, thousandths: u32) {
        let is_old = self
            .0
            .is_none_or(|(at, last)| last != thousandths && at.elapsed() >= Self::INTERVAL);
        if is_old {
            notify_progress(thousandths);
            self.0 = Some((Instant::now(), thousandths));
        }
    }
}

/// Reads `output` to its end, and calls `progress` with how far the program
/// says it is, in thousandths.
fn last_lines(output: PipeReader, mut progress: impl FnMut(u32)) -> Vec<String> {
    let mut output = BufReader::new(output);
    let mut lines = VecDeque::new();
    let mut line = Vec::new();
    while let Ok(1..) = output
        .by_ref()
        .take(LINE_LIMIT)
        .read_until(b'\n', &mut line)
    {
        let text = shown(&String::from_utf8_lossy(&line));
        line.clear();
        if let Some(thousandths) = thousandths(&text) {
            progress(thousandths);
        } else if !text.is_empty() {
            tracing::info!("{text}");
            lines.push_back(text);
            if lines.len() > LINES_KEPT {
                lines.pop_front();
            }
        }
    }
    lines.into()
}

/// What a terminal would leave of a line.
fn shown(line: &str) -> String {
    let line = line.trim_end();
    let last = line.rsplit('\r').next().unwrap_or(line);
    last.chars().filter(|c| !c.is_control()).collect()
}

/// How far a line `progress <0 to 1>` says the program is.
fn thousandths(line: &str) -> Option<u32> {
    let done: f64 = line.strip_prefix("progress ")?.trim().parse().ok()?;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "from 0 to 1000"
    )]
    (0.0..=1.0)
        .contains(&done)
        .then(|| (done * 1000.0).round() as u32)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    #[test]
    fn progress_is_told_and_the_last_lines_are_kept() -> anyhow::Result<()> {
        let (reader, mut writer) = std::io::pipe()?;
        let mut text = "progress 0.25\nprogress 2\n1 %\r 2 %\rdone\n\n".to_owned();
        for number in 0..LINES_KEPT - 2 {
            text += &format!("line {number}\n");
        }
        text += "progress 1\nthe \u{1b}end";
        writer.write_all(text.as_bytes())?;
        drop(writer);
        let mut told = Vec::new();
        let lines = last_lines(reader, |thousandths| told.push(thousandths));
        assert_eq!(told, [250, 1000]);
        assert_eq!(lines.len(), LINES_KEPT);
        assert_eq!(lines[..2], ["done", "line 0"]);
        assert_eq!(lines[LINES_KEPT - 1], "the end");
        Ok(())
    }
}
