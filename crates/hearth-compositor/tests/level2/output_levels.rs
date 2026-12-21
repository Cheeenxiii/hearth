//! Output levels (ADR 0017): the shell dims outputs, turns them off and on,
//! and a destroyed shell object leaves every output at level 1.

use std::time::{Duration, Instant};

use anyhow::{Context, ensure};

use crate::client::{Client, ShellEvent};
use crate::expected::{self, dimmed, opaque};
use crate::harness::Compositor;
use crate::scenario::{BLEND_TOLERANCE, HOME, capture_centre, show_home, start_shell};

const OUTPUT: &str = "HDMI-A-1";
const OTHER: &str = "DP-1";

const BLACK: [u8; 4] = [0, 0, 0, 255];

fn start() -> anyhow::Result<(Compositor, Client)> {
    let compositor =
        Compositor::start(&[&format!("{OUTPUT}:1280x720"), &format!("{OTHER}:800x600")])?;
    compositor.wait_first_frame(OUTPUT)?;
    compositor.wait_first_frame(OTHER)?;
    let mut shell = start_shell(&compositor)?;
    shell.bind_outputs()?;
    show_home(&mut shell)?;
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;
    Ok((compositor, shell))
}

/// The `output_level` events of `output` the shell has received, in order.
fn levels(shell: &Client, output: &str) -> Vec<f64> {
    shell
        .state
        .shell_events
        .iter()
        .filter_map(|event| match event {
            ShellEvent::OutputLevel { output: o, level } if o == output => Some(*level),
            _ => None,
        })
        .collect()
}

/// Waits for the `count`-th `output_level` event of `output` and returns
/// its level.
fn wait_level(shell: &mut Client, output: &str, count: usize) -> anyhow::Result<f64> {
    let name = output.to_owned();
    shell.wait_for(&format!("output_level #{count} of {output}"), |state| {
        state
            .shell_events
            .iter()
            .filter(|e| matches!(e, ShellEvent::OutputLevel { output, .. } if *output == name))
            .count()
            >= count
    })?;
    levels(shell, output)
        .get(count - 1)
        .copied()
        .context("the event disappeared")
}

/// The capture of `rgb` shown at `level`.
fn at_level(rgb: [u8; 3], level: f64) -> [u8; 4] {
    dimmed(rgb, 1.0 - level as f32)
}

#[test]
fn an_output_fades_dims_turns_off_and_on() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;

    let requested = Instant::now();
    shell.set_output_level(OUTPUT, 0.3, 200)?;
    let level = wait_level(&mut shell, OUTPUT, 1)?;
    ensure!(
        requested.elapsed() >= Duration::from_millis(200),
        "output_level came after {:?}, before the fade ended",
        requested.elapsed()
    );
    ensure!((level - 0.3).abs() < 0.01, "reached level {level}");
    let want = at_level(HOME, level);
    let frame = capture_centre(&compositor, OUTPUT, want, BLEND_TOLERANCE)?;
    ensure!(
        expected::near(frame.pixel(0, 0), want, BLEND_TOLERANCE),
        "the corner of the dimmed output shows {:?}, expected {want:?}",
        frame.pixel(0, 0)
    );
    capture_centre(&compositor, OTHER, expected::BG_BASE, 0)?;

    shell.set_output_level(OUTPUT, 0.0, 0)?;
    ensure!(wait_level(&mut shell, OUTPUT, 2)? == 0.0);
    compositor.wait_log("output off")?;
    compositor.capture(OUTPUT)?.check(|_, _| BLACK)?;

    shell.set_output_level(OUTPUT, 1.0, 0)?;
    ensure!(wait_level(&mut shell, OUTPUT, 3)? == 1.0);
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?.check(|_, _| opaque(HOME))?;
    ensure!(
        levels(&shell, OTHER).is_empty(),
        "the other output reported a level"
    );
    compositor.check_alive()
}

#[test]
fn a_destroyed_shell_object_returns_every_output_to_level_one() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    shell.set_output_level(OUTPUT, 0.5, 0)?;
    shell.set_output_level(OTHER, 0.0, 0)?;
    wait_level(&mut shell, OUTPUT, 1)?;
    wait_level(&mut shell, OTHER, 1)?;
    compositor.capture(OTHER)?.check(|_, _| BLACK)?;

    shell.destroy_shell()?;
    compositor.wait_log("shell gone")?;
    for output in [OUTPUT, OTHER] {
        capture_centre(&compositor, output, expected::BG_BASE, 0)?;
    }
    Ok(())
}

#[test]
fn a_shell_bound_during_a_fade_is_told_the_level_it_fades_to() -> anyhow::Result<()> {
    let (compositor, mut shell) = start()?;
    shell.set_output_level(OUTPUT, 0.0, 0)?;
    ensure!(wait_level(&mut shell, OUTPUT, 1)? == 0.0);
    compositor.wait_log("output off")?;

    shell.state.shell_events.clear();
    shell.rebind_shell()?;
    let on_bind = wait_level(&mut shell, OUTPUT, 1)?;
    ensure!(
        on_bind == 1.0,
        "the new shell object was told level {on_bind}, not the target of the fade"
    );
    let foreground = shell
        .state
        .shell_events
        .iter()
        .position(|e| matches!(e, ShellEvent::Foreground(_)))
        .context("no foreground on bind")?;
    let level = shell
        .state
        .shell_events
        .iter()
        .position(|e| matches!(e, ShellEvent::OutputLevel { .. }))
        .context("no output_level on bind")?;
    ensure!(
        level < foreground,
        "output_level came after foreground: {:?}",
        shell.state.shell_events
    );
    ensure!(
        levels(&shell, OTHER).is_empty(),
        "an output at level 1 was reported on bind"
    );
    ensure!(wait_level(&mut shell, OUTPUT, 2)? == 1.0);
    capture_centre(&compositor, OUTPUT, opaque(HOME), 0)?;
    Ok(())
}
