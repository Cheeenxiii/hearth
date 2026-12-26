//! Misuse of a protocol ends the connection with the documented error and
//! leaves the compositor running.

use anyhow::ensure;
use wayland_client::backend::protocol::ProtocolError;
use wayland_client::protocol::{wl_shm, wl_subcompositor, wl_subsurface};

use crate::client::{ButtonLabels, Client, Role, WindowSpec};
use crate::harness::Compositor;
use crate::protocols::hearth_game::hearth_game_v1;
use crate::protocols::hearth_shell::hearth_shell_v1;
use crate::scenario::{GAME_A, connect_game, start_shell};

const OUTPUT: &str = "HDMI-A-1";

fn start() -> anyhow::Result<Compositor> {
    let compositor = Compositor::start(&[&format!("{OUTPUT}:1920x1080")])?;
    compositor.wait_first_frame(OUTPUT)?;
    Ok(compositor)
}

fn ensure_error(error: &ProtocolError, interface: &str, code: u32) -> anyhow::Result<()> {
    ensure!(
        error.object_interface == interface && error.code == code,
        "expected error {code} on {interface}, got {error:?}"
    );
    Ok(())
}

#[test]
fn a_second_shell_is_refused() -> anyhow::Result<()> {
    let compositor = start()?;
    let _shell = start_shell(&compositor)?;
    let mut second = Client::connect(compositor.runtime_dir())?;
    second.bind_shell()?;
    let error = second.expect_protocol_error()?;
    ensure_error(
        &error,
        "hearth_shell_v1",
        hearth_shell_v1::Error::AlreadyBound as u32,
    )?;
    compositor.check_alive()
}

#[test]
fn outputs_are_configured_only_with_the_output_policy() -> anyhow::Result<()> {
    let compositor = start()?;
    let shell = &mut start_shell(&compositor)?;
    let display = shell.display(OUTPUT)?.id;
    shell
        .shell()?
        .configure_outputs(1, display.to_ne_bytes().to_vec(), display);
    let error = shell.expect_protocol_error()?;
    ensure_error(
        &error,
        "hearth_shell_v1",
        hearth_shell_v1::Error::OutputPolicy as u32,
    )?;
    compositor.check_alive()
}

#[test]
fn an_array_that_holds_no_whole_display_ids_is_refused() -> anyhow::Result<()> {
    let compositor = start()?;
    let shell = &mut start_shell(&compositor)?;
    shell.take_output_policy()?;
    let display = shell.display(OUTPUT)?.id;
    shell.shell()?.configure_outputs(1, vec![1, 2, 3], display);
    let error = shell.expect_protocol_error()?;
    ensure_error(
        &error,
        "hearth_shell_v1",
        hearth_shell_v1::Error::OutputIds as u32,
    )?;
    compositor.check_alive()
}

#[test]
fn a_surface_takes_one_role_only() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let window = shell.create_window();
    shell.shell()?.set_role(&window.surface, Role::Home);
    shell.shell()?.set_role(&window.surface, Role::Overlay);
    let error = shell.expect_protocol_error()?;
    ensure_error(
        &error,
        "hearth_shell_v1",
        hearth_shell_v1::Error::Role as u32,
    )?;
    compositor.check_alive()
}

#[test]
fn a_role_comes_before_the_first_buffer() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let window = shell.show(WindowSpec::opaque(GAME_A))?;
    shell.shell()?.set_role(&window.surface, Role::Home);
    let error = shell.expect_protocol_error()?;
    ensure_error(
        &error,
        "hearth_shell_v1",
        hearth_shell_v1::Error::Role as u32,
    )?;
    compositor.check_alive()
}

#[test]
fn only_an_overlay_dims_the_outputs() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let window = shell.create_window();
    shell.shell()?.set_role(&window.surface, Role::Home);
    shell.shell()?.set_overlay_dim(&window.surface, 0.5);
    let error = shell.expect_protocol_error()?;
    ensure_error(
        &error,
        "hearth_shell_v1",
        hearth_shell_v1::Error::Role as u32,
    )?;
    compositor.check_alive()
}

#[test]
fn a_player_order_holds_whole_ids() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    shell.set_player_order_bytes(vec![0, 0, 0, 0, 1])?;
    let error = shell.expect_protocol_error()?;
    ensure_error(
        &error,
        "hearth_shell_v1",
        hearth_shell_v1::Error::PlayerOrder as u32,
    )?;
    compositor.check_alive()
}

#[test]
fn game_buttons_are_one_button_or_none_for_every_button() -> anyhow::Result<()> {
    for buttons in [[0; 11].as_slice(), [13; 12].as_slice()] {
        let compositor = start()?;
        let mut shell = start_shell(&compositor)?;
        shell.set_game_buttons(ButtonLabels::Xbox, buttons)?;
        let error = shell.expect_protocol_error()?;
        ensure_error(
            &error,
            "hearth_shell_v1",
            hearth_shell_v1::Error::GameButtons as u32,
        )?;
        compositor.check_alive()?;
    }
    Ok(())
}

#[test]
fn a_screen_above_one_is_refused() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let mut game = connect_game(&mut shell, "ds")?;
    game.client.bind_game()?;
    let window = game.client.create_window();
    game.client.set_screen(&window, 2)?;
    let error = game.client.expect_protocol_error()?;
    ensure_error(
        &error,
        "hearth_game_v1",
        hearth_game_v1::Error::InvalidScreen as u32,
    )?;
    compositor.check_alive()
}

#[test]
fn a_screen_is_taken_by_one_toplevel_only() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let mut game = connect_game(&mut shell, "ds")?;
    game.client.bind_game()?;
    let first = game.client.create_window();
    let second = game.client.create_window();
    game.client.set_screen(&first, 1)?;
    game.client.set_screen(&second, 1)?;
    let error = game.client.expect_protocol_error()?;
    ensure_error(
        &error,
        "hearth_game_v1",
        hearth_game_v1::Error::ScreenTaken as u32,
    )?;
    compositor.check_alive()
}

#[test]
fn a_commit_of_a_child_surface_does_not_configure_its_toplevel() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let mut game = connect_game(&mut shell, "ds")?;
    game.client.bind_game()?;
    let window = game.client.create_window();
    let _child = game.client.create_desynchronized_child(&window)?;
    ensure!(
        !game.client.toplevel(&window).configured,
        "the toplevel was configured before its first commit"
    );
    game.client.set_screen(&window, 1)?;
    window.surface.commit();
    game.client
        .wait_toplevel(&window, "the initial configure", |t| t.configured)
}

#[test]
fn a_screen_comes_before_the_first_commit() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let mut game = connect_game(&mut shell, "ds")?;
    game.client.bind_game()?;
    let window = game.client.create_window();
    window.surface.commit();
    game.client
        .wait_toplevel(&window, "the initial configure", |t| t.configured)?;
    game.client.set_screen(&window, 1)?;
    let error = game.client.expect_protocol_error()?;
    ensure_error(
        &error,
        "hearth_game_v1",
        hearth_game_v1::Error::AlreadyConfigured as u32,
    )?;
    compositor.check_alive()
}

#[test]
fn a_subsurface_is_not_placed_above_itself() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    let mut game = connect_game(&mut shell, "ds")?;
    let window = game.client.create_window();
    let child = game.client.create_desynchronized_child(&window)?;
    game.client.place_above_itself(&child);
    let error = game.client.expect_protocol_error()?;
    ensure_error(
        &error,
        "wl_subsurface",
        wl_subsurface::Error::BadSurface as u32,
    )?;
    shell.roundtrip()
}

#[test]
fn a_pool_of_shared_memory_is_never_resized_to_nothing() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    for size in [0, -1] {
        let mut game = connect_game(&mut shell, "ds")?;
        game.client.resize_pool(size)?;
        let error = game.client.expect_protocol_error()?;
        ensure_error(&error, "wl_shm_pool", wl_shm::Error::InvalidFd as u32)?;
        shell.roundtrip()?;
    }
    Ok(())
}

#[test]
fn subsurfaces_are_in_one_another_up_to_a_limit() -> anyhow::Result<()> {
    let compositor = start()?;
    let mut shell = start_shell(&compositor)?;
    for deepest_first in [false, true] {
        let mut game = connect_game(&mut shell, "ds")?;
        let window = game.client.create_window();
        game.client.nest_subsurfaces(&window, 32, deepest_first);
        game.client.roundtrip()?;
        let other = game.client.create_window();
        game.client.nest_subsurfaces(&other, 33, deepest_first);
        let error = game.client.expect_protocol_error()?;
        ensure_error(
            &error,
            "wl_subcompositor",
            wl_subcompositor::Error::BadParent as u32,
        )?;
        shell.roundtrip()?;
    }
    Ok(())
}
