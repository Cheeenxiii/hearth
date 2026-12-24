//! `hearth_game_v1.set_display_height` and `count_frames`: a game is shown a smaller display
//! than the real one, which its picture still fills, and its pictures are counted.

use std::time::Instant;

use anyhow::ensure;

use crate::client::{Client, Fill, WindowSpec};
use crate::expected::opaque;
use crate::harness::{Compositor, TIMEOUT};
use crate::scenario::{
    GAME_A, GAME_ENGINE, HOME, check_boxes, connect_game, foreground_game, show_home, start_shell,
};

const TELEVISION: &str = "HDMI-A-1";
const PANEL: &str = "eDP-1";

#[test]
fn a_game_offered_a_smaller_display_fills_the_real_one() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["HDMI-A-1:3840x2160"])?;
    compositor.wait_first_frame(TELEVISION)?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;

    let socket = shell.create_game_socket(Some(GAME_ENGINE), Some("game-a"))?;
    let mut engine = Client::connect_to(socket.path())?;
    engine.bind_game()?;
    ensure!(engine.bind_outputs()?[0].current_mode == Some((3840, 2160)));
    ensure!(engine.state.display_size == Some((3840, 2160)));
    engine.set_display_height(1080)?;

    let mut game = Client::connect_to(socket.path())?;
    ensure!(game.bind_outputs()?[0].current_mode == Some((1920, 1080)));
    ensure!(
        game.count("zxdg_output_manager_v1") == 0,
        "the game can learn the real size"
    );
    let window = game.show(WindowSpec::opaque(GAME_A))?;
    ensure!(game.toplevel(&window).size == (1920, 1080));

    foreground_game(&mut shell, "game-a")?;
    let frame = compositor.capture_until(TELEVISION, |frame| {
        frame.pixel(1920, 1080) == opaque(GAME_A)
    })?;
    check_boxes(&frame, &[(GAME_A, 1..3839, 1..2159)])?;

    // Another game sees the display as it is.
    let mut other = connect_game(&mut shell, "game-b")?;
    ensure!(other.client.bind_outputs()?[0].current_mode == Some((3840, 2160)));
    ensure!(shell.count("zxdg_output_manager_v1") == 1);
    Ok(())
}

#[test]
fn a_display_that_is_small_or_turned_keeps_its_own_shape() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["eDP-1:1600x2560:right-side-up", "HDMI-A-1:1280x720"])?;
    compositor.wait_first_frame(PANEL)?;
    let mut shell = start_shell(&compositor)?;
    let socket = shell.create_game_socket(Some(GAME_ENGINE), Some("game-a"))?;
    let mut engine = Client::connect_to(socket.path())?;
    engine.bind_game()?;
    engine.set_display_height(1080)?;
    let modes: Vec<_> = Client::connect_to(socket.path())?
        .bind_outputs()?
        .into_iter()
        .map(|output| (output.name, output.current_mode))
        .collect();
    // The mode is that of the panel before it is turned.
    ensure!(
        modes
            == [
                (PANEL.to_owned(), Some((1080, 1728))),
                (TELEVISION.to_owned(), Some((1280, 720))),
            ],
        "{modes:?}"
    );
    Ok(())
}

#[test]
fn only_new_pictures_that_are_shown_are_counted() -> anyhow::Result<()> {
    let compositor = Compositor::start(&["HDMI-A-1:1920x1080"])?;
    compositor.wait_first_frame(TELEVISION)?;
    let mut shell = start_shell(&compositor)?;
    let home = show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_game()?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    ensure!(game.client.count_frames()? == 0, "a hidden game is counted");

    foreground_game(&mut shell, "game-a")?;
    let shown = game.client.count_frames()?;
    ensure!(shown == 1, "one picture is counted {shown} times");
    // The console draws, and the game does not.
    shell.draw(&home, Fill::Opaque(HOME))?;
    window.surface.commit();
    game.client.roundtrip()?;
    ensure!(game.client.count_frames()? == shown);

    for count in 1..=3 {
        game.client.draw(&window, Fill::Opaque(GAME_A))?;
        let deadline = Instant::now() + TIMEOUT;
        let mut frames = shown;
        while frames < shown + count {
            ensure!(Instant::now() < deadline, "picture {count} is not counted");
            frames = game.client.count_frames()?;
        }
        ensure!(frames == shown + count, "{frames} pictures are counted");
    }
    Ok(())
}
