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

    shell.make_primary(SECOND)?;
    game.client
        .wait_for("the game to move to the second output", |state| {
            state.surface_outputs(&screen.surface) == [SECOND]
        })?;
    let events = game.client.output_events(&screen.surface);
    ensure!(
        events == [enter(FIRST), leave(FIRST), enter(SECOND)],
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
        events == [enter(SECOND), leave(SECOND), enter(FIRST)],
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
fn a_surface_taken_out_of_the_tree_leaves_its_output() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_outputs()?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    let child = game
        .client
        .add_subsurface(&screen, (10, 10, 100, 100), GAME_B)?;
    let surface = game.client.detach_subsurface(child, &screen)?;
    ensure!(
        game.client.output_events(&surface) == [enter(FIRST), leave(FIRST)],
        "events: {:?}",
        game.client.output_events(&surface)
    );
    ensure!(game.client.state.surface_outputs(&screen.surface) == [FIRST]);
    Ok(())
}

#[test]
fn a_surface_moved_to_another_toplevel_stays_on_its_output() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_outputs()?;
    let first = game.client.show(WindowSpec::opaque(GAME_A))?;
    let second = game.client.show(WindowSpec::opaque(GAME_A))?;
    let child = game
        .client
        .add_subsurface(&first, (10, 10, 100, 100), GAME_B)?;
    let child = game
        .client
        .move_subsurface(child, &second, (10, 10, 100, 100), GAME_B)?;
    game.client.destroy_toplevel(&first)?;
    game.client.roundtrip()?;
    ensure!(
        game.client.output_events(&child.surface) == [enter(FIRST)],
        "events: {:?}",
        game.client.output_events(&child.surface)
    );
    Ok(())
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

#[test]
fn a_subsurface_wholly_past_the_placement_enters_no_output() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_outputs()?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    game.client
        .set_window_geometry(&screen, (0, 0, 1920, 1080))?;
    let beyond = game
        .client
        .add_subsurface(&screen, (2000, 10, 100, 100), GAME_B)?;
    game.client
        .wait_for("the game to enter its output", |state| {
            state.surface_outputs(&screen.surface) == [FIRST]
        })?;
    game.client.roundtrip()?;
    ensure!(
        game.client.output_events(&beyond.surface).is_empty(),
        "events: {:?}",
        game.client.output_events(&beyond.surface)
    );
    Ok(())
}

#[test]
fn a_subsurface_drawn_left_of_the_window_geometry_enters() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_outputs()?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    let left = game
        .client
        .add_subsurface(&screen, (-100, 10, 100, 100), GAME_B)?;
    game.client
        .set_window_geometry(&screen, (-100, 0, 2020, 1080))?;
    game.client.wait_for("the subsurface to enter", |state| {
        state.surface_outputs(&left.surface) == [FIRST]
    })
}

#[test]
fn a_game_leaves_its_output_when_its_toplevel_is_destroyed() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_outputs()?;
    let screen = game.client.show(WindowSpec::opaque(GAME_A))?;
    let child = game
        .client
        .add_subsurface(&screen, (10, 10, 100, 100), GAME_B)?;
    game.client
        .wait_for("the game to enter its output", |state| {
            state.surface_outputs(&child.surface) == [FIRST]
        })?;

    game.client.destroy_toplevel(&screen)?;
    game.client.wait_for("the game to leave", |state| {
        state.surface_outputs(&screen.surface).is_empty()
            && state.surface_outputs(&child.surface).is_empty()
    })
}

#[test]
fn home_leaves_its_output_while_no_shell_object_exists() -> anyhow::Result<()> {
    let compositor = start_two_outputs()?;
    let mut shell = start_shell(&compositor)?;
    shell.bind_outputs()?;
    let home = show_home(&mut shell)?;
    shell.wait_for("home to enter its output", |state| {
        state.surface_outputs(&home.surface) == [FIRST]
    })?;

    shell.destroy_shell()?;
    shell.wait_for("home to leave its output", |state| {
        state.surface_outputs(&home.surface).is_empty()
    })?;

    shell.bind_shell()?;
    shell.wait_for("home to enter its output again", |state| {
        state.surface_outputs(&home.surface) == [FIRST]
    })
}
