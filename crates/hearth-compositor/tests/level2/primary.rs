//! The primary output the shell chooses with `set_primary_output`: it hosts
//! home, game screen 0 and the overlay while it is connected.

use anyhow::ensure;

use crate::client::{Client, Fill, Role, ShellEvent, ToplevelInfo, WindowSpec};
use crate::expected::opaque;
use crate::harness::Compositor;
use crate::scenario::{
    GAME_A, HOME, capture_centre, connect_game, foreground_game, show_home, start_shell,
};

/// Colour of an opaque overlay.
const OVERLAY: [u8; 3] = [230, 200, 40];

const FIRST: &str = "HDMI-A-1";
const FIRST_SIZE: (i32, i32) = (1920, 1080);
const SECOND: &str = "DP-1";
const SECOND_SIZE: (i32, i32) = (1280, 720);
/// An output plugged in during a test.
const THIRD: &str = "DP-2";

fn start() -> anyhow::Result<Compositor> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080", "DP-1:1280x720"])?;
    compositor.wait_first_frame(FIRST)?;
    compositor.wait_first_frame(SECOND)?;
    Ok(compositor)
}

/// The shell, with every output bound so that it learns which is primary.
fn start_shell_with_outputs(compositor: &Compositor) -> anyhow::Result<Client> {
    let mut shell = start_shell(compositor)?;
    shell.bind_outputs()?;
    shell.wait_shell_event("the first output as primary", |event| {
        *event == ShellEvent::PrimaryOutput(FIRST.to_owned())
    })?;
    Ok(shell)
}

fn primary(name: &str) -> ShellEvent {
    ShellEvent::PrimaryOutput(name.to_owned())
}

/// Whether a toplevel has `size`, which tells the output it is on.
fn on(size: (i32, i32)) -> impl Fn(&ToplevelInfo) -> bool {
    move |toplevel| toplevel.size == size
}

#[test]
fn the_chosen_output_hosts_home_the_game_and_the_overlay_until_unplugged() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell_with_outputs(&compositor)?;
    let home = show_home(&mut shell)?;
    ensure!(
        shell.toplevel(&home).size == FIRST_SIZE,
        "home is {:?}",
        shell.toplevel(&home).size
    );

    shell.set_primary_output(Some(SECOND))?;
    shell.wait_shell_event("the chosen output as primary", |event| {
        *event == primary(SECOND)
    })?;
    shell.wait_toplevel(&home, "home to move to the chosen output", |t| {
        t.size == SECOND_SIZE && t.is_activated()
    })?;
    shell.draw(&home, Fill::Opaque(HOME))?;
    capture_centre(&compositor, SECOND, opaque(HOME), 0)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    ensure!(
        game.client.toplevel(&screen).size == SECOND_SIZE,
        "screen 0 is {:?}",
        game.client.toplevel(&screen).size
    );
    foreground_game(&mut shell, "game-a")?;
    capture_centre(&compositor, SECOND, opaque(GAME_A), 0)?;

    let overlay = shell.show(WindowSpec::opaque(OVERLAY).role(Role::Overlay))?;
    ensure!(
        shell.toplevel(&overlay).size == SECOND_SIZE,
        "the overlay is {:?}",
        shell.toplevel(&overlay).size
    );
    capture_centre(&compositor, SECOND, opaque(OVERLAY), 0)?;

    compositor.control_ok(&format!("disconnect {SECOND}"))?;
    shell.wait_shell_event_after(
        "the first output as primary again",
        |event| *event == primary(SECOND),
        |event| *event == primary(FIRST),
    )?;
    shell.wait_toplevel(&overlay, "the overlay to move back", |t| {
        t.size == FIRST_SIZE
    })?;
    shell.draw(&overlay, Fill::Opaque(OVERLAY))?;
    game.client
        .wait_toplevel(&screen, "screen 0 to move back", |t| t.size == FIRST_SIZE)?;
    game.client.draw(&screen, Fill::Opaque(GAME_A))?;
    capture_centre(&compositor, FIRST, opaque(OVERLAY), 0)?;

    shell.unmap(&overlay)?;
    capture_centre(&compositor, FIRST, opaque(GAME_A), 0)?;
    compositor.check_alive()
}

#[test]
fn the_choice_ends_with_a_null_output_and_outlives_the_shell_object() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell_with_outputs(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;

    shell.set_primary_output(Some(SECOND))?;
    game.client
        .wait_toplevel(&screen, "screen 0 on the chosen output", on(SECOND_SIZE))?;
    shell.set_primary_output(None)?;
    shell.wait_shell_event_after(
        "the default primary output",
        |event| *event == primary(SECOND),
        |event| *event == primary(FIRST),
    )?;
    game.client
        .wait_toplevel(&screen, "screen 0 on the first output", on(FIRST_SIZE))?;

    shell.set_primary_output(Some(SECOND))?;
    game.client
        .wait_toplevel(&screen, "screen 0 on the chosen output", on(SECOND_SIZE))?;
    shell.destroy_shell()?;
    compositor.wait_log("shell gone")?;
    game.client.roundtrip()?;
    ensure!(
        game.client.toplevel(&screen).size == SECOND_SIZE,
        "screen 0 moved without the shell: {:?}",
        game.client.toplevel(&screen).size
    );

    shell.state.shell_events.clear();
    shell.bind_shell()?;
    shell.wait_shell_event("the foreground on bind", |event| {
        matches!(event, ShellEvent::Foreground(_))
    })?;
    ensure!(
        shell.state.shell_events.first() == Some(&primary(SECOND)),
        "the shell bound again was told {:?}",
        shell.state.shell_events
    );
    game.client.roundtrip()?;
    ensure!(
        game.client.toplevel(&screen).size == SECOND_SIZE,
        "screen 0 moved as the shell bound again: {:?}",
        game.client.toplevel(&screen).size
    );
    compositor.check_alive()
}

#[test]
fn a_chosen_output_plugged_in_again_is_not_chosen_again() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell_with_outputs(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    shell.set_primary_output(Some(SECOND))?;
    game.client
        .wait_toplevel(&screen, "screen 0 on the chosen output", on(SECOND_SIZE))?;

    compositor.control_ok(&format!("disconnect {SECOND}"))?;
    game.client
        .wait_toplevel(&screen, "screen 0 on the first output", on(FIRST_SIZE))?;
    compositor.control_ok(&format!("connect {SECOND}:1280x720"))?;
    compositor.wait_nth_first_frame(SECOND, 2)?;
    let plugged = shell.state.shell_events.len();
    let outputs = shell.bind_outputs()?;
    ensure!(
        outputs.iter().filter(|o| o.name == SECOND).count() == 2,
        "the shell has not bound {SECOND} plugged in again: {outputs:?}"
    );
    game.client.roundtrip()?;
    ensure!(
        !shell.state.shell_events[plugged..].contains(&primary(SECOND)),
        "the output plugged in again became primary: {:?}",
        &shell.state.shell_events[plugged..]
    );
    ensure!(
        game.client.toplevel(&screen).size == FIRST_SIZE,
        "screen 0 moved to the output plugged in again: {:?}",
        game.client.toplevel(&screen).size
    );

    shell.set_primary_output(Some(SECOND))?;
    shell.wait_for("the output chosen again as primary", |state| {
        state.shell_events[plugged..].contains(&primary(SECOND))
    })?;
    game.client.wait_toplevel(
        &screen,
        "screen 0 on the output chosen again",
        on(SECOND_SIZE),
    )?;
    compositor.check_alive()
}

#[test]
fn plugging_an_output_in_keeps_the_chosen_primary() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell_with_outputs(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    shell.set_primary_output(Some(SECOND))?;
    game.client
        .wait_toplevel(&screen, "screen 0 on the chosen output", on(SECOND_SIZE))?;
    foreground_game(&mut shell, "game-a")?;
    capture_centre(&compositor, SECOND, opaque(GAME_A), 0)?;

    let plugged = shell.state.shell_events.len();
    compositor.control_ok(&format!("connect {THIRD}:1024x768"))?;
    compositor.wait_first_frame(THIRD)?;
    shell.output_named(THIRD)?;
    game.client.roundtrip()?;
    let primaries: Vec<&ShellEvent> = shell.state.shell_events[plugged..]
        .iter()
        .filter(|event| matches!(event, ShellEvent::PrimaryOutput(_)))
        .collect();
    ensure!(
        primaries.is_empty(),
        "plugging {THIRD} in changed the primary output: {primaries:?}"
    );
    ensure!(
        game.client.toplevel(&screen).size == SECOND_SIZE,
        "screen 0 moved as {THIRD} was plugged in: {:?}",
        game.client.toplevel(&screen).size
    );
    capture_centre(&compositor, SECOND, opaque(GAME_A), 0)?;
    compositor.check_alive()
}

#[test]
fn the_wl_output_of_an_unplugged_output_means_the_default() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell_with_outputs(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    let unplugged = shell.output_named(SECOND)?;
    compositor.control_ok(&format!("disconnect {SECOND}"))?;
    compositor.control_ok(&format!("connect {SECOND}:1280x720"))?;
    compositor.wait_nth_first_frame(SECOND, 2)?;

    shell.set_primary_output(Some(SECOND))?;
    game.client.wait_toplevel(
        &screen,
        "screen 0 on the output plugged in again",
        on(SECOND_SIZE),
    )?;
    shell.set_primary_wl_output(Some(&unplugged))?;
    shell.wait_shell_event_after(
        "the default primary output",
        |event| *event == primary(SECOND),
        |event| *event == primary(FIRST),
    )?;
    game.client
        .wait_toplevel(&screen, "screen 0 on the first output", on(FIRST_SIZE))?;
    compositor.check_alive()
}
