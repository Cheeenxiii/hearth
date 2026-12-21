//! `wl_surface.enter` and `leave`: a mapped surface, subsurfaces included,
//! is on the output it is placed on, whether or not it is the foreground.

use anyhow::ensure;

use crate::client::{Role, SurfaceOutputEvent, WindowSpec};
use crate::harness::Compositor;
use crate::scenario::{
    GAME_A, GAME_B, HOME, connect_game, foreground_game, show_home, start_shell,
};

const FIRST: &str = "HDMI-A-1";
const SECOND: &str = "DP-1";

fn start_two_outputs() -> anyhow::Result<Compositor> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080", "DP-1:1280x720"])?;
    compositor.wait_first_frame(FIRST)?;
    compositor.wait_first_frame(SECOND)?;
    Ok(compositor)
}

fn enter(output: &str) -> SurfaceOutputEvent {
    SurfaceOutputEvent::Enter(output.to_owned())
}

fn leave(output: &str) -> SurfaceOutputEvent {
    SurfaceOutputEvent::Leave(output.to_owned())
}

#[test]
fn a_game_enters_its_output_before_it_is_the_foreground() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080"])?;
    compositor.wait_first_frame(FIRST)?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_outputs()?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    game.client
        .wait_for("the game to enter its output", |state| {
            state.surface_outputs(&screen.surface) == [FIRST]
        })?;
    game.client
        .wait_toplevel(&screen, "the game to be hidden", |t| {
            t.is_suspended() && !t.is_activated()
        })
}

#[test]
fn a_game_enters_only_the_output_it_is_placed_on() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_outputs()?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    game.client.roundtrip()?;
    ensure!(
        game.client.output_events(&screen.surface) == [enter(FIRST)],
        "events: {:?}",
        game.client.output_events(&screen.surface)
    );
    Ok(())
}

#[test]
fn the_screens_of_a_dual_screen_game_enter_their_own_outputs() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let mut game = connect_game(&mut shell, "ds")?;
    game.client.bind_game()?;
    game.client.bind_outputs()?;
    let top = game.client.show(WindowSpec::opaque(GAME_A).screen(0))?;
    let bottom = game.client.show(WindowSpec::opaque(GAME_B).screen(1))?;
    game.client.roundtrip()?;
    ensure!(game.client.output_events(&top.surface) == [enter(FIRST)]);
    ensure!(game.client.output_events(&bottom.surface) == [enter(SECOND)]);
    Ok(())
}

#[test]
fn a_game_leaves_the_output_it_moves_from_and_enters_the_one_it_moves_to() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    shell.bind_outputs()?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_outputs()?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;

    shell.set_primary_output(Some(SECOND))?;
    game.client
        .wait_for("the game to move to the second output", |state| {
            state.surface_outputs(&screen.surface) == [SECOND]
        })?;
    let events = game.client.output_events(&screen.surface);
    ensure!(
        events.contains(&leave(FIRST)) && events.contains(&enter(SECOND)),
        "events: {events:?}"
    );
    Ok(())
}

#[test]
fn unplugging_an_output_moves_the_screen_on_it_to_the_remaining_one() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let mut game = connect_game(&mut shell, "ds")?;
    game.client.bind_game()?;
    game.client.bind_outputs()?;
    let top = game.client.show(WindowSpec::opaque(GAME_A).screen(0))?;
    let bottom = game.client.show(WindowSpec::opaque(GAME_B).screen(1))?;

    compositor.control_ok("disconnect DP-1")?;
    game.client
        .wait_for("the second screen to move to the first output", |state| {
            state.surface_outputs(&bottom.surface) == [FIRST]
        })?;
    let events = game.client.output_events(&bottom.surface);
    ensure!(
        events.len() == 3 && events[0] == enter(SECOND) && events.contains(&leave(SECOND)),
        "events: {events:?}"
    );
    ensure!(game.client.state.surface_outputs(&top.surface) == [FIRST]);
    Ok(())
}

#[test]
fn home_enters_the_output_it_is_shown_on() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    shell.bind_outputs()?;
    let first = shell.show(WindowSpec::opaque(HOME).role(Role::Home))?;
    let second = shell.show(WindowSpec::opaque(HOME).role(Role::Home).on_output(SECOND))?;
    shell.wait_for("each home to enter its output", |state| {
        state.surface_outputs(&first.surface) == [FIRST]
            && state.surface_outputs(&second.surface) == [SECOND]
    })
}

#[test]
fn subsurfaces_enter_with_their_toplevel() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    shell.bind_outputs()?;
    let home = show_home(&mut shell)?;
    let home_child = shell.add_subsurface(&home, (10, 10, 100, 100), GAME_B)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_outputs()?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    let game_child = game
        .client
        .add_subsurface(&screen, (10, 10, 100, 100), GAME_B)?;

    shell.wait_for("the home subsurface to enter", |state| {
        state.surface_outputs(&home_child.surface) == [FIRST]
    })?;
    game.client
        .wait_for("the game subsurface to enter", |state| {
            state.surface_outputs(&game_child.surface) == [FIRST]
        })
}

#[test]
fn a_subsurface_past_the_placement_does_not_enter_the_next_output() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_outputs()?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    let edge = game
        .client
        .add_subsurface(&screen, (1900, 10, 100, 100), GAME_B)?;
    foreground_game(&mut shell, "game-a")?;
    game.client.roundtrip()?;
    ensure!(
        game.client.output_events(&edge.surface) == [enter(FIRST)],
        "events: {:?}",
        game.client.output_events(&edge.surface)
    );
    ensure!(
        game.client.output_events(&screen.surface) == [enter(FIRST)],
        "events: {:?}",
        game.client.output_events(&screen.surface)
    );
    Ok(())
}
