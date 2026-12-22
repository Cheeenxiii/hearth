//! Controller focus: InputPlumber's intercept mode follows who has focus,
//! and its events reach the shell only while it does.

use std::time::{Duration, Instant};

use anyhow::ensure;
use tempfile::TempDir;

use crate::client::{Action, ButtonLabels, ShellEvent, SystemKey, WindowSpec};
use crate::expected::opaque;
use crate::harness::Compositor;
use crate::scenario::{
    DIM_FADE, GAME_A, capture_centre, connect_game, foreground_game, return_home, show_home,
    show_overlay, start_shell,
};
use hearth_test_inputplumber::{FakeInputPlumber, SystemBus};

/// `InterceptMode` while the shell has focus: only the gamepad reaches
/// the D-Bus target.
const SHELL_MODE: u32 = 3;
/// `InterceptMode` while a game has focus: events pass through to it.
const GAME_MODE: u32 = 1;
/// `InterceptMode` InputPlumber switches a device in `GAME_MODE` to when
/// Guide or Quick is pressed.
const CAPTURED_MODE: u32 = 2;
/// How long the compositor waits after such an event before writing the
/// mode its focus requires (ADR 0011).
const REASSERT_DELAY: Duration = Duration::from_millis(500);

/// A compositor on a private system bus with a fake InputPlumber and one
/// controller.
struct Rig {
    compositor: Compositor,
    plumber: FakeInputPlumber,
    controller: u32,
    _bus: SystemBus,
    _dir: TempDir,
}

impl Rig {
    fn start() -> anyhow::Result<Rig> {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let mut plumber = FakeInputPlumber::start(&bus)?;
        let controller = plumber.add_device()?;
        let compositor = Compositor::start_with_bus(&["HDMI-A-1:1920x1080"], &bus)?;
        compositor.wait_first_frame("HDMI-A-1")?;
        Ok(Rig {
            compositor,
            plumber,
            controller,
            _bus: bus,
            _dir: dir,
        })
    }

    fn wait_mode(&self, mode: u32) -> anyhow::Result<()> {
        self.plumber.wait_mode(self.controller, mode)
    }

    fn emit(&self, event: &str, value: f64) -> anyhow::Result<()> {
        self.plumber.emit_intercepted(self.controller, event, value)
    }

    /// Presses and releases a button; both reach the compositor.
    fn press(&self, event: &str) -> anyhow::Result<()> {
        self.emit(event, 1.0)?;
        self.emit(event, 0.0)
    }

    /// Presses and releases a button, which reaches the compositor only if
    /// the controller's mode intercepts it.
    fn press_unless_passed(&self, event: &str) -> anyhow::Result<()> {
        self.plumber.emit(self.controller, event, 1.0)?;
        self.plumber.emit(self.controller, event, 0.0)
    }
}

fn pressed(action: Action) -> ShellEvent {
    ShellEvent::Action {
        action,
        pressed: true,
    }
}

fn released(action: Action) -> ShellEvent {
    ShellEvent::Action {
        action,
        pressed: false,
    }
}

/// How many times the shell was told `event`.
fn count(shell: &crate::client::Client, event: &ShellEvent) -> usize {
    shell
        .state
        .shell_events
        .iter()
        .filter(|e| *e == event)
        .count()
}

/// How many times the shell was told that `action` was pressed.
fn presses(shell: &crate::client::Client, action: Action) -> usize {
    count(shell, &pressed(action))
}

#[test]
fn the_intercept_mode_follows_the_controller_focus() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;

    let overlay = show_overlay(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;
    shell.unmap(&overlay)?;
    rig.wait_mode(GAME_MODE)?;

    return_home(&mut shell, "game-a")?;
    rig.wait_mode(SHELL_MODE)
}

#[test]
fn actions_reach_the_shell_only_while_it_has_focus() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;

    rig.press("ui_accept")?;
    shell.wait_shell_event("accept at home", |event| *event == pressed(Action::Accept))?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;

    // Guide leaves the controller reporting every event until the game
    // mode is written back, so the accept press reaches the compositor,
    // which must keep it from the shell. Events of one controller arrive
    // in order: once the second guide has reached the shell, the accept
    // press before it would have too.
    rig.press("ui_guide")?;
    rig.press("ui_accept")?;
    rig.press("ui_guide")?;
    shell.wait_for("two guides during the game", |state| {
        state
            .shell_events
            .iter()
            .filter(|event| **event == pressed(Action::Guide))
            .count()
            == 2
    })?;
    ensure!(
        presses(&shell, Action::Accept) == 1,
        "accept reached the shell during the game: {:?}",
        shell.state.shell_events
    );

    let overlay = show_overlay(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;
    rig.press("ui_accept")?;
    shell.wait_for("accept over the game", |state| {
        state
            .shell_events
            .iter()
            .filter(|event| **event == pressed(Action::Accept))
            .count()
            == 2
    })?;
    shell.unmap(&overlay)
}

#[test]
fn a_controller_plugged_later_gets_the_intercept_mode() -> anyhow::Result<()> {
    let mut rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;

    let late = rig.plumber.add_device()?;
    rig.plumber.wait_mode(late, GAME_MODE)
}

#[test]
fn a_restarted_inputplumber_gets_the_intercept_mode_again() -> anyhow::Result<()> {
    let mut rig = Rig::start()?;
    rig.wait_mode(SHELL_MODE)?;
    let writes = rig.plumber.mode_writes(rig.controller).len();

    rig.plumber.restart()?;
    rig.plumber.wait_writes(rig.controller, writes + 1)?;
    rig.wait_mode(SHELL_MODE)
}

#[test]
fn guide_in_pass_mode_gets_the_game_mode_written_back() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;
    let writes = rig.plumber.mode_writes(rig.controller).len();

    let pressed_at = Instant::now();
    rig.press("ui_guide")?;
    ensure!(
        rig.plumber.mode(rig.controller) == CAPTURED_MODE,
        "guide in pass mode left mode {}",
        rig.plumber.mode(rig.controller)
    );
    shell.wait_shell_event("guide during the game", |event| {
        *event == pressed(Action::Guide)
    })?;

    rig.plumber.wait_writes(rig.controller, writes + 1)?;
    ensure!(
        pressed_at.elapsed() >= REASSERT_DELAY,
        "the mode was written back {:?} after guide",
        pressed_at.elapsed()
    );
    rig.wait_mode(GAME_MODE)?;
    ensure!(
        rig.plumber.mode(rig.controller) == GAME_MODE,
        "the controller is in mode {}",
        rig.plumber.mode(rig.controller)
    );

    rig.press_unless_passed("ui_accept")?;
    rig.press("ui_guide")?;
    shell.wait_for("a second guide during the game", |state| {
        state
            .shell_events
            .iter()
            .filter(|event| **event == pressed(Action::Guide))
            .count()
            == 2
    })?;
    ensure!(
        presses(&shell, Action::Accept) == 0,
        "accept reached the shell during the game: {:?}",
        shell.state.shell_events
    );
    Ok(())
}

#[test]
fn a_press_held_across_a_game_does_not_swallow_the_next_one() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;

    rig.emit("ui_accept", 1.0)?;
    shell.wait_shell_event("accept held at home", |event| {
        *event == pressed(Action::Accept)
    })?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;
    shell.wait_shell_event("accept released as focus left home", |event| {
        *event == released(Action::Accept)
    })?;

    // Guide leaves the controller reporting every event until the game
    // mode is written back: the accept release, and a new press, reach
    // the compositor during the game, which must keep them from the shell.
    // The second guide orders them before the check.
    rig.press("ui_guide")?;
    rig.emit("ui_accept", 0.0)?;
    rig.press("ui_accept")?;
    rig.press("ui_guide")?;
    shell.wait_for("two guides during the game", |state| {
        state
            .shell_events
            .iter()
            .filter(|event| **event == pressed(Action::Guide))
            .count()
            == 2
    })?;
    ensure!(
        presses(&shell, Action::Accept) == 1 && count(&shell, &released(Action::Accept)) == 1,
        "accept reached the shell during the game: {:?}",
        shell.state.shell_events
    );

    return_home(&mut shell, "game-a")?;
    rig.wait_mode(SHELL_MODE)?;
    rig.press("ui_accept")?;
    shell.wait_for("accept back at home", |state| {
        state
            .shell_events
            .iter()
            .filter(|event| **event == pressed(Action::Accept))
            .count()
            == 2
    })
}

/// The shell tells a press of HOME from a hold by the times of its two events.
#[test]
fn a_guide_held_during_a_game_is_released_when_the_button_is() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;
    let writes = rig.plumber.mode_writes(rig.controller).len();

    rig.emit("ui_guide", 1.0)?;
    shell.wait_shell_event("guide held during the game", |event| {
        *event == pressed(Action::Guide)
    })?;
    std::thread::sleep(REASSERT_DELAY + REASSERT_DELAY / 2);
    shell.roundtrip()?;
    ensure!(
        rig.plumber.mode_writes(rig.controller).len() == writes,
        "the mode was written while guide was held"
    );
    ensure!(
        count(&shell, &released(Action::Guide)) == 0,
        "guide was released while held: {:?}",
        shell.state.shell_events
    );

    // The menu of a hold maps while the button is down.
    let overlay = show_overlay(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;
    shell.roundtrip()?;
    ensure!(
        count(&shell, &released(Action::Guide)) == 0,
        "the menu released guide: {:?}",
        shell.state.shell_events
    );
    rig.emit("ui_guide", 0.0)?;
    shell.wait_shell_event("guide released under the menu", |event| {
        *event == released(Action::Guide)
    })?;

    shell.unmap(&overlay)?;
    rig.wait_mode(GAME_MODE)?;
    shell.roundtrip()?;
    ensure!(
        presses(&shell, Action::Guide) == 1 && count(&shell, &released(Action::Guide)) == 1,
        "one press and one release: {:?}",
        shell.state.shell_events
    );
    Ok(())
}

#[test]
fn a_held_guide_released_during_a_game_gets_the_game_mode_written_back() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;
    let writes = rig.plumber.mode_writes(rig.controller).len();

    rig.emit("ui_guide", 1.0)?;
    std::thread::sleep(REASSERT_DELAY + REASSERT_DELAY / 2);
    let released_at = Instant::now();
    rig.emit("ui_guide", 0.0)?;
    rig.plumber.wait_writes(rig.controller, writes + 1)?;
    ensure!(
        released_at.elapsed() >= REASSERT_DELAY,
        "the mode was written back {:?} after the release",
        released_at.elapsed()
    );
    rig.wait_mode(GAME_MODE)
}

#[test]
fn a_guide_released_after_returning_home_reaches_the_shell() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;

    rig.emit("ui_guide", 1.0)?;
    shell.wait_shell_event("guide held during the game", |event| {
        *event == pressed(Action::Guide)
    })?;
    return_home(&mut shell, "game-a")?;
    rig.wait_mode(SHELL_MODE)?;
    rig.emit("ui_guide", 0.0)?;
    shell.wait_shell_event("guide released at home", |event| {
        *event == released(Action::Guide)
    })
}

#[test]
fn a_shell_is_not_told_the_release_of_a_press_before_it() -> anyhow::Result<()> {
    let mut rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;
    drop(shell);
    rig.compositor.wait_log("shell gone")?;
    rig.emit("ui_accept", 1.0)?;
    // Found by the compositor after the press.
    let later = rig.plumber.add_device()?;
    rig.plumber.wait_mode(later, SHELL_MODE)?;

    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    rig.emit("ui_accept", 0.0)?;
    rig.press("ui_guide")?;
    shell.wait_shell_event("guide", |event| *event == released(Action::Guide))?;
    ensure!(
        count(&shell, &released(Action::Accept)) == presses(&shell, Action::Accept),
        "accept was released without a press"
    );
    Ok(())
}

#[test]
fn a_volume_key_held_across_a_focus_change_is_released() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;

    rig.emit("ui_volume_up", 1.0)?;
    shell.wait_shell_event("volume up held at home", |event| {
        *event
            == ShellEvent::SystemKey {
                key: SystemKey::VolumeUp,
                pressed: true,
            }
    })?;

    // In the game mode, InputPlumber no longer reports the key, so its
    // release would never come.
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;
    shell.wait_shell_event("volume up released", |event| {
        *event
            == ShellEvent::SystemKey {
                key: SystemKey::VolumeUp,
                pressed: false,
            }
    })
}

#[test]
fn quick_during_a_game_reaches_the_shell_and_gets_the_game_mode_written_back() -> anyhow::Result<()>
{
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;
    let writes = rig.plumber.mode_writes(rig.controller).len();

    let pressed_at = Instant::now();
    rig.press("ui_quick")?;
    ensure!(
        rig.plumber.mode(rig.controller) == CAPTURED_MODE,
        "quick in pass mode left mode {}",
        rig.plumber.mode(rig.controller)
    );
    shell.wait_shell_event_after(
        "quick pressed and released during the game",
        |event| *event == pressed(Action::Quick),
        |event| *event == released(Action::Quick),
    )?;

    rig.plumber.wait_writes(rig.controller, writes + 1)?;
    ensure!(
        pressed_at.elapsed() >= REASSERT_DELAY,
        "the mode was written back {:?} after quick",
        pressed_at.elapsed()
    );
    rig.wait_mode(GAME_MODE)?;

    rig.press_unless_passed("ui_accept")?;
    rig.press("ui_quick")?;
    shell.wait_for("a second quick during the game", |state| {
        state
            .shell_events
            .iter()
            .filter(|event| **event == pressed(Action::Quick))
            .count()
            == 2
    })?;
    ensure!(
        presses(&shell, Action::Accept) == 0,
        "accept reached the shell during the game: {:?}",
        shell.state.shell_events
    );
    Ok(())
}

/// The fake's controllers have no source devices, so their labels are
/// unknown: the shell is told `position` on bind and nothing more when
/// their input reaches it. Reading `HEARTH_BUTTON_LABELS` from udev needs
/// real devices and is verified at level 3 with the controller twin.
#[test]
fn a_controller_of_unknown_labels_keeps_position_glyphs() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;
    let position = ShellEvent::ButtonLabels(ButtonLabels::Position);
    ensure!(
        count(&shell, &position) == 1,
        "the shell was not told position labels once on bind: {:?}",
        shell.state.shell_events
    );

    rig.press("ui_accept")?;
    shell.wait_shell_event_after(
        "accept at home",
        |event| *event == pressed(Action::Accept),
        |event| *event == released(Action::Accept),
    )?;
    ensure!(
        count(&shell, &position) == 1,
        "the shell was told labels again: {:?}",
        shell.state.shell_events
    );
    Ok(())
}

#[test]
fn an_overlay_withdrawn_with_the_shell_gives_the_controller_back_to_the_game() -> anyhow::Result<()>
{
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    show_overlay(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;

    drop(shell);
    rig.wait_mode(GAME_MODE)
}

#[test]
fn an_overlay_is_withdrawn_when_a_connected_shell_destroys_its_object() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    let window = game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    show_overlay(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;

    shell.destroy_shell()?;
    rig.wait_mode(GAME_MODE)?;
    std::thread::sleep(DIM_FADE);
    capture_centre(&rig.compositor, "HDMI-A-1", opaque(GAME_A), 0)?;
    game.client
        .wait_toplevel(&window, "the game to be activated", |t| t.is_activated())
}
