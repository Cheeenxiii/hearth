//! Windows of a game that chooses their size: the picture of a small one is
//! enlarged on black, and a dialog sits over the window it belongs to.

use anyhow::ensure;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;

use crate::client::{Fill, WindowSpec};
use crate::expected::opaque;
use crate::harness::Compositor;
use crate::scenario::{
    GAME_A, GAME_B, HOME, check_boxes, connect_game, foreground_game, show_home, start_shell,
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

    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    for time in ["first", "second"] {
        let decoration = game.client.request_client_side_decoration(&window)?;
        game.client.wait_toplevel(
            &window,
            &format!("the {time} decoration of a window with a buffer to be told"),
            |t| t.decoration == Some(Mode::ServerSide),
        )?;
        decoration.destroy();
        window.surface.commit();
    }
    Ok(())
}

#[test]
fn a_window_given_a_parent_mapped_later_rises_above_it() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let dialog = game
        .client
        .show(WindowSpec::opaque(GAME_B).windowed(200, 100))?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    game.client
        .wait_toplevel(&window, "the game to have focus", |t| t.is_activated())?;

    dialog.toplevel.set_parent(Some(&window.toplevel));
    game.client
        .wait_toplevel(&dialog, "the dialog to have focus", |t| t.is_activated())?;
    let frame =
        compositor.capture_until(OUTPUT, |frame| frame.pixel(960, 540) == opaque(GAME_B))?;
    check_boxes(
        &frame,
        &[(GAME_A, 0..1920, 0..1080), (GAME_B, 860..1060, 490..590)],
    )
}

#[test]
fn a_main_window_mapped_again_stays_under_its_dialog() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    let dialog = game
        .client
        .show_dialog(&window, WindowSpec::opaque(GAME_B).windowed(200, 100))?;
    foreground_game(&mut shell, "game-a")?;

    game.client.unmap(&window)?;
    game.client.map(&window, Fill::Opaque(GAME_A))?;
    let frame = compositor.capture_until(OUTPUT, |frame| {
        frame.pixel(960, 540) == opaque(GAME_B) && frame.pixel(100, 540) == opaque(GAME_A)
    })?;
    check_boxes(
        &frame,
        &[(GAME_A, 0..1920, 0..1080), (GAME_B, 860..1060, 490..590)],
    )?;
    game.client
        .wait_toplevel(&dialog, "the dialog to have focus", |t| t.is_activated())
}

#[test]
fn a_dialog_of_a_fullscreen_game_ignores_the_launcher_behind() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let launcher = game
        .client
        .show(WindowSpec::opaque(GAME_B).windowed(480, 270))?;
    let window = game
        .client
        .show_dialog(&launcher, WindowSpec::opaque(GAME_A))?;
    game.client
        .show_dialog(&window, WindowSpec::opaque(GAME_B).windowed(200, 100))?;
    foreground_game(&mut shell, "game-a")?;
    let frame =
        compositor.capture_until(OUTPUT, |frame| frame.pixel(960, 540) == opaque(GAME_B))?;
    check_boxes(
        &frame,
        &[(GAME_A, 0..1920, 0..1080), (GAME_B, 860..1060, 490..590)],
    )
}

#[test]
fn a_viewport_gives_a_window_its_size() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game
        .client
        .show(WindowSpec::opaque(GAME_A).windowed(540, 540))?;
    game.client.set_viewport(&window, 720, 540)?;
    foreground_game(&mut shell, "game-a")?;
    let frame =
        compositor.capture_until(OUTPUT, |frame| frame.pixel(300, 540) == opaque(GAME_A))?;
    check_boxes(&frame, &[(GAME_A, 240..1680, 0..1080)])
}

#[test]
fn a_game_window_that_becomes_fullscreen_gets_the_size_of_the_output() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game
        .client
        .show(WindowSpec::opaque(GAME_A).windowed(200, 100))?;
    window.toplevel.set_fullscreen(None);
    game.client
        .wait_toplevel(&window, "the window to be fullscreen", |t| {
            t.is_fullscreen() && t.size == (1920, 1080)
        })?;
    window.toplevel.unset_fullscreen();
    game.client
        .wait_toplevel(&window, "the window to choose its size again", |t| {
            !t.is_fullscreen() && t.size == (0, 0)
        })
}

#[test]
fn a_popup_is_shown_where_its_game_puts_it_and_at_its_scale() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.bind_outputs()?;
    let window = game
        .client
        .show(WindowSpec::opaque(GAME_A).windowed(960, 540))?;
    foreground_game(&mut shell, "game-a")?;

    let popup = game
        .client
        .show_popup(&window, (100, 50, 200, 100), GAME_B)?;
    let frame =
        compositor.capture_until(OUTPUT, |frame| frame.pixel(400, 200) == opaque(GAME_B))?;
    check_boxes(
        &frame,
        &[(GAME_A, 0..1920, 0..1080), (GAME_B, 200..600, 100..300)],
    )?;
    ensure!(!game.client.popup(&popup).dismissed);
    game.client
        .wait_for("the popup to enter the output", |state| {
            state.surface_outputs(&popup.surface) == [OUTPUT]
        })?;

    game.client.move_popup(&popup, (500, 300, 200, 100))?;
    let frame =
        compositor.capture_until(OUTPUT, |frame| frame.pixel(1200, 700) == opaque(GAME_B))?;
    check_boxes(
        &frame,
        &[(GAME_A, 0..1920, 0..1080), (GAME_B, 1000..1400, 600..800)],
    )?;

    let surface = popup.surface.clone();
    game.client.close_popup(popup)?;
    let frame =
        compositor.capture_until(OUTPUT, |frame| frame.pixel(1200, 700) == opaque(GAME_A))?;
    check_boxes(&frame, &[(GAME_A, 0..1920, 0..1080)])?;
    game.client
        .wait_for("the popup to leave the output", |state| {
            state.surface_outputs(&surface).is_empty()
        })
}

#[test]
fn a_popup_of_a_dialog_is_above_it_and_follows_its_place() -> anyhow::Result<()> {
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
    game.client
        .show_popup(&dialog, (150, 50, 100, 100), GAME_A)?;
    foreground_game(&mut shell, "game-a")?;
    let frame =
        compositor.capture_until(OUTPUT, |frame| frame.pixel(800, 460) == opaque(GAME_B))?;
    check_boxes(
        &frame,
        &[
            (GAME_A, 0..1920, 0..1080),
            (GAME_B, 760..1160, 440..640),
            (GAME_A, 1060..1260, 540..740),
        ],
    )
}

#[test]
fn the_last_popup_opened_is_on_top_and_goes_with_its_parent() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    let menu = game
        .client
        .show_popup(&window, (100, 100, 200, 200), GAME_B)?;
    let submenu = game
        .client
        .show_popup(&window, (250, 100, 200, 200), HOME)?;
    let list = game
        .client
        .show_nested_popup(&submenu, (100, 100, 200, 200), GAME_B)?;
    let frame =
        compositor.capture_until(OUTPUT, |frame| frame.pixel(500, 350) == opaque(GAME_B))?;
    check_boxes(
        &frame,
        &[
            (GAME_A, 0..1920, 0..1080),
            (GAME_B, 100..300, 100..300),
            (HOME, 250..450, 100..300),
            (GAME_B, 350..550, 200..400),
        ],
    )?;

    game.client.close_popup(submenu)?;
    let frame =
        compositor.capture_until(OUTPUT, |frame| frame.pixel(500, 350) == opaque(GAME_A))?;
    check_boxes(
        &frame,
        &[(GAME_A, 0..1920, 0..1080), (GAME_B, 100..300, 100..300)],
    )?;
    ensure!(game.client.popup(&list).dismissed);
    ensure!(!game.client.popup(&menu).dismissed);

    // Its window geometry, not its whole surface, is where the game put it.
    game.client.set_popup_geometry(&menu, (50, 20, 100, 100))?;
    let frame = compositor.capture_until(OUTPUT, |frame| frame.pixel(60, 90) == opaque(GAME_B))?;
    check_boxes(
        &frame,
        &[(GAME_A, 0..1920, 0..1080), (GAME_B, 50..250, 80..280)],
    )
}

#[test]
fn a_popup_goes_with_its_window() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    let popup = game
        .client
        .show_popup(&window, (100, 100, 200, 200), GAME_B)?;
    window.toplevel.destroy();
    game.client.roundtrip()?;
    ensure!(game.client.popup(&popup).dismissed);
    Ok(())
}

#[test]
fn a_popup_that_is_its_own_parent_is_dismissed() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let popup = game.client.create_popup_of_itself();
    popup.surface.commit();
    game.client.roundtrip()?;
    ensure!(game.client.popup(&popup).dismissed);
    game.client.close_popup(popup)?;
    shell.roundtrip()
}
