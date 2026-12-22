//! Windows of a game that chooses their size: the picture of a small one is
//! enlarged on black, and a dialog sits over the window it belongs to.

use anyhow::ensure;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;

use crate::client::{Fill, WindowSpec};
use crate::expected::opaque;
use crate::harness::Compositor;
use crate::scenario::{
    GAME_A, GAME_B, check_boxes, connect_game, foreground_game, show_home, start_shell,
};

const OUTPUT: &str = "HDMI-A-1";
const BLACK: [u8; 3] = [0; 3];

fn start() -> anyhow::Result<Compositor> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:1920x1080")])?;
    compositor.wait_first_frame(OUTPUT)?;
    Ok(compositor)
}

#[test]
fn a_windowed_game_is_enlarged_on_black() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game
        .client
        .show(WindowSpec::opaque(GAME_A).windowed(720, 540))?;
    ensure!(!game.client.toplevel(&window).is_fullscreen());
    ensure!(game.client.toplevel(&window).size == (0, 0));

    foreground_game(&mut shell, "game-a")?;
    let frame =
        compositor.capture_until(OUTPUT, |frame| frame.pixel(960, 540) == opaque(GAME_A))?;
    check_boxes(&frame, &[(GAME_A, 240..1680, 0..1080)])
}

#[test]
fn a_dialog_is_centred_at_the_scale_of_its_game() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game
        .client
        .show(WindowSpec::opaque(GAME_A).windowed(960, 540))?;
    let dialog = game
        .client
        .show_dialog(&window, WindowSpec::opaque(GAME_B).windowed(200, 100))?;
    foreground_game(&mut shell, "game-a")?;
    game.client
        .wait_toplevel(&dialog, "the dialog to have focus", |t| t.is_activated())?;

    let frame =
        compositor.capture_until(OUTPUT, |frame| frame.pixel(960, 540) == opaque(GAME_B))?;
    check_boxes(
        &frame,
        &[(GAME_A, 0..1920, 0..1080), (GAME_B, 760..1160, 440..640)],
    )?;

    game.client.unmap(&window)?;
    compositor.capture_until(OUTPUT, |frame| frame.pixel(100, 540) == opaque(GAME_B))?;
    Ok(())
}

#[test]
fn a_window_that_belongs_to_no_other_is_a_main_window() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client
        .show(WindowSpec::opaque(GAME_B).windowed(200, 100))?;
    game.client
        .show(WindowSpec::opaque(GAME_A).windowed(960, 540))?;
    foreground_game(&mut shell, "game-a")?;
    let frame =
        compositor.capture_until(OUTPUT, |frame| frame.pixel(960, 540) == opaque(GAME_A))?;
    check_boxes(&frame, &[(GAME_A, 0..1920, 0..1080)])
}

#[test]
fn a_game_that_leaves_parts_transparent_is_on_black() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::new(Fill::Transparent))?;
    foreground_game(&mut shell, "game-a")?;
    compositor
        .capture_until(OUTPUT, |frame| frame.pixel(960, 540) == opaque(BLACK))?
        .check(|_, _| opaque(BLACK))
}

#[test]
fn windows_are_told_the_compositor_decorates_them() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game.client.create_window();
    let decoration = game.client.request_client_side_decoration(&window)?;
    game.client.map(&window, Fill::Opaque(GAME_A))?;
    ensure!(game.client.toplevel(&window).decoration == Some(Mode::ServerSide));
    decoration.destroy();
    Ok(())
}
