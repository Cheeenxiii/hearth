//! Controller focus: InputPlumber's intercept mode follows who has focus,
//! and its events reach the shell only while it does.

use std::time::{Duration, Instant};

use anyhow::ensure;
use tempfile::TempDir;

use crate::client::{Action, ButtonLabels, Client, ConfirmChoice, Role, ShellEvent, WindowSpec};
use crate::expected::opaque;
use crate::harness::Compositor;
use crate::scenario::{
    GAME_A, Game, capture_centre, connect_game, connect_with_pointer, foreground_game, return_home,
    show_home, show_overlay, start_shell,
};
use hearth_test_inputplumber::{DEFAULT_PROFILE, FakeInputPlumber, ProfileLoad, SystemBus};

/// `InterceptMode` while the shell has focus: only the gamepad reaches
/// the D-Bus target.
const SHELL_MODE: u32 = 3;
/// `InterceptMode` while a game has focus: events pass through to it.
const GAME_MODE: u32 = 1;
/// How long the compositor waits before writing the mode its focus requires
/// after a Guide press, on which InputPlumber switches a device in
/// `GAME_MODE` to `SHELL_MODE` (ADR 0011).
const REASSERT_DELAY: Duration = Duration::from_millis(500);

/// The buttons of `set_game_buttons` with south and east exchanged.
const SOUTH_AND_EAST_EXCHANGED: [u32; 12] = [1, 0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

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
        self.send(&[(event, 1.0), (event, 0.0)]).map(drop)
    }

    /// Sends events that all reach the compositor, before any mode it writes
    /// in answer to one of them; returns the mode they leave.
    fn send(&self, events: &[(&str, f64)]) -> anyhow::Result<u32> {
        self.plumber.emit_sequence(self.controller, events)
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

    let keyboard = shell.show(WindowSpec::opaque(GAME_A).role(Role::Keyboard))?;
    rig.wait_mode(SHELL_MODE)?;
    shell.unmap(&keyboard)?;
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
    rig.send(&[
        ("ui_guide", 1.0),
        ("ui_guide", 0.0),
        ("ui_accept", 1.0),
        ("ui_accept", 0.0),
        ("ui_guide", 1.0),
        ("ui_guide", 0.0),
    ])?;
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
fn a_mode_write_that_fails_is_made_again() -> anyhow::Result<()> {
    let mut rig = Rig::start()?;
    rig.wait_mode(SHELL_MODE)?;

    rig.plumber.fail_mode_writes(2);
    let late = rig.plumber.add_device()?;
    rig.compositor.wait_log("cannot set the intercept mode")?;
    rig.plumber.wait_mode(late, SHELL_MODE)
}

#[test]
fn a_mode_write_made_again_writes_the_mode_required_by_then() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    let writes = rig.plumber.mode_writes(rig.controller).len();

    // The write for the game and the one for home both fail, so the one
    // recorded is made again.
    rig.plumber.fail_mode_writes(2);
    foreground_game(&mut shell, "game-a")?;
    rig.compositor.wait_log("cannot set the intercept mode")?;
    return_home(&mut shell, "game-a")?;
    rig.plumber.wait_writes(rig.controller, writes + 1)?;
    ensure!(
        rig.plumber.mode_writes(rig.controller)[writes..] == [SHELL_MODE],
        "written since the game took focus: {:?}",
        &rig.plumber.mode_writes(rig.controller)[writes..]
    );
    Ok(())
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
    let mode = rig.send(&[("ui_guide", 1.0), ("ui_guide", 0.0)])?;
    ensure!(mode == SHELL_MODE, "guide in pass mode left mode {mode}");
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
fn an_action_held_as_a_game_takes_focus_is_released_though_the_mode_write_fails()
-> anyhow::Result<()> {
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
    rig.plumber.fail_mode_writes(u32::MAX);
    foreground_game(&mut shell, "game-a")?;
    shell.wait_shell_event("accept released as focus left home", |event| {
        *event == released(Action::Accept)
    })?;

    // The controller still reports every event: the accept release and a new
    // press reach the compositor, which must keep them from the shell. Guide
    // orders them before the check.
    let mode = rig.send(&[
        ("ui_accept", 0.0),
        ("ui_accept", 1.0),
        ("ui_accept", 0.0),
        ("ui_guide", 1.0),
        ("ui_guide", 0.0),
    ])?;
    ensure!(mode == SHELL_MODE, "the controller got mode {mode}");
    shell.wait_shell_event("guide during the game", |event| {
        *event == released(Action::Guide)
    })?;
    ensure!(
        presses(&shell, Action::Accept) == 1 && count(&shell, &released(Action::Accept)) == 1,
        "accept reached the shell during the game: {:?}",
        shell.state.shell_events
    );

    rig.plumber.fail_mode_writes(0);
    rig.wait_mode(GAME_MODE)?;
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
fn quick_during_a_game_reaches_the_shell_and_leaves_the_game_mode() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;

    let mode = rig.send(&[("ui_quick", 1.0), ("ui_quick", 0.0)])?;
    ensure!(mode == GAME_MODE, "quick in pass mode left mode {mode}");
    shell.wait_shell_event_after(
        "quick pressed and released during the game",
        |event| *event == pressed(Action::Quick),
        |event| *event == released(Action::Quick),
    )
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
fn the_bottom_button_confirms_without_labels_whatever_the_choice() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;
    for choice in [ConfirmChoice::Bottom, ConfirmChoice::Follow] {
        shell.set_confirm_button(choice)?;
        shell.roundtrip()?;
        shell.state.shell_events.clear();
        rig.press("ui_accept")?;
        shell.wait_shell_event_after(
            "accept at home",
            |event| *event == pressed(Action::Accept),
            |event| *event == released(Action::Accept),
        )?;
        ensure!(
            !shell
                .state
                .shell_events
                .iter()
                .any(|event| matches!(event, ShellEvent::ConfirmButton(_))),
            "the shell was told of a button that did not change: {:?}",
            shell.state.shell_events
        );
    }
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
    capture_centre(&rig.compositor, "HDMI-A-1", opaque(GAME_A), 0)?;
    game.client
        .wait_toplevel(&window, "the game to be activated", |t| t.is_activated())
}

#[test]
fn a_game_sees_other_buttons_only_while_it_has_focus() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;
    shell.set_game_buttons(ButtonLabels::Position, &SOUTH_AND_EAST_EXCHANGED)?;

    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;
    let in_game = rig.plumber.wait_profile_load(rig.controller, 1)?;
    ensure!(
        in_game.mode == SHELL_MODE,
        "events reached the game before its buttons did: {in_game:?}"
    );
    ensure!(
        in_game.yaml.contains("name: LeftTop") && in_game.yaml.contains("button: South"),
        "the buttons did not join the profile: {in_game:?}"
    );

    return_home(&mut shell, "game-a")?;
    let at_home = rig.plumber.wait_profile_load(rig.controller, 2)?;
    ensure!(
        at_home
            == ProfileLoad {
                yaml: DEFAULT_PROFILE.to_owned(),
                mode: SHELL_MODE,
            },
        "the shell did not get the first profile back: {at_home:?}"
    );
    Ok(())
}

#[test]
fn buttons_in_place_load_no_profile() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    shell.set_game_buttons(ButtonLabels::Xbox, &SOUTH_AND_EAST_EXCHANGED)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;
    return_home(&mut shell, "game-a")?;
    rig.wait_mode(SHELL_MODE)?;
    let loads = rig.plumber.profile_loads(rig.controller);
    ensure!(loads.is_empty(), "profiles were loaded: {loads:?}");
    Ok(())
}

#[test]
fn buttons_chosen_during_a_game_apply_at_once() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.wait_mode(GAME_MODE)?;
    shell.set_game_buttons(ButtonLabels::Position, &SOUTH_AND_EAST_EXCHANGED)?;
    let load = rig.plumber.wait_profile_load(rig.controller, 1)?;
    ensure!(load.mode == GAME_MODE, "loaded outside the game: {load:?}");
    Ok(())
}

#[test]
fn the_shell_decides_whether_controllers_vibrate() -> anyhow::Result<()> {
    let mut rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    shell.set_vibration(false)?;
    rig.wait_mode(SHELL_MODE)?;
    rig.plumber.add_motors(rig.controller)?;
    rig.plumber.wait_vibration(rig.controller, false)?;
    rig.plumber.wait_motors_off(rig.controller)?;

    rig.plumber.fail_vibration_write();
    shell.set_vibration(true)?;
    rig.plumber.wait_vibration(rig.controller, true)?;

    shell.set_vibration(false)?;
    rig.plumber.wait_vibration(rig.controller, false)?;
    rig.plumber.restart()?;
    rig.plumber.wait_vibration(rig.controller, false)
}

#[test]
fn the_shell_turns_off_the_motors_a_frozen_game_left_on() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;
    rig.plumber.add_motors(rig.controller)?;
    shell.set_vibration(false)?;
    rig.plumber.wait_vibration(rig.controller, false)?;
    shell.set_vibration(true)?;
    rig.plumber.wait_vibration(rig.controller, true)?;
    rig.plumber.turn_motors_on(rig.controller);
    shell.stop_vibration()?;
    rig.plumber.wait_motors_off(rig.controller)
}

/// A game in front of the shell, whose buttons south and east are exchanged.
fn start_game_with_moved_buttons(rig: &Rig) -> anyhow::Result<(Client, Game)> {
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    rig.wait_mode(SHELL_MODE)?;
    shell.set_game_buttons(ButtonLabels::Position, &SOUTH_AND_EAST_EXCHANGED)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    Ok((shell, game))
}

#[test]
fn quick_reaches_the_shell_from_a_game_that_sees_other_buttons() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let (mut shell, _game) = start_game_with_moved_buttons(&rig)?;
    rig.wait_mode(GAME_MODE)?;
    let in_game = rig.plumber.wait_profile_load(rig.controller, 1)?;
    ensure!(in_game.yaml != DEFAULT_PROFILE, "no button was moved");

    let mode = rig.send(&[("ui_quick", 1.0), ("ui_quick", 0.0)])?;
    ensure!(mode == GAME_MODE, "quick in pass mode left mode {mode}");
    shell.wait_shell_event_after(
        "quick pressed and released during the game",
        |event| *event == pressed(Action::Quick),
        |event| *event == released(Action::Quick),
    )
}

#[test]
fn a_refused_change_of_buttons_is_made_again() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    rig.plumber.fail_profile_load();
    let (mut shell, _game) = start_game_with_moved_buttons(&rig)?;
    rig.wait_mode(GAME_MODE)?;
    let in_game = rig.plumber.wait_profile_load(rig.controller, 1)?;
    ensure!(
        in_game.yaml != DEFAULT_PROFILE && in_game.mode == GAME_MODE,
        "the game did not get its buttons after it got its events: {in_game:?}"
    );

    rig.plumber.fail_profile_load();
    return_home(&mut shell, "game-a")?;
    let at_home = rig.plumber.wait_profile_load(rig.controller, 2)?;
    ensure!(
        at_home.yaml == DEFAULT_PROFILE,
        "the shell did not get the first profile back: {at_home:?}"
    );
    Ok(())
}

#[test]
fn a_game_that_still_gets_events_keeps_its_buttons() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let (mut shell, _game) = start_game_with_moved_buttons(&rig)?;
    rig.wait_mode(GAME_MODE)?;
    rig.plumber.fail_mode_writes(1);
    return_home(&mut shell, "game-a")?;
    let load = rig.plumber.wait_profile_load(rig.controller, 2)?;
    ensure!(
        load.yaml == DEFAULT_PROFILE && load.mode == SHELL_MODE,
        "the buttons changed while the game got events: {load:?}"
    );
    Ok(())
}

#[test]
fn a_controller_connected_during_a_game_gets_its_buttons() -> anyhow::Result<()> {
    let mut rig = Rig::start()?;
    let _game = start_game_with_moved_buttons(&rig)?;
    let controller = rig.plumber.add_device()?;
    let load = rig.plumber.wait_profile_load(controller, 1)?;
    ensure!(load.yaml != DEFAULT_PROFILE, "no button was moved");
    rig.plumber.wait_mode(controller, GAME_MODE)
}

#[test]
fn a_restarted_inputplumber_gets_the_buttons_of_the_game() -> anyhow::Result<()> {
    let mut rig = Rig::start()?;
    let _game = start_game_with_moved_buttons(&rig)?;
    let before = rig.plumber.wait_profile_load(rig.controller, 1)?;
    rig.plumber.restart()?;
    let after = rig.plumber.wait_profile_load(rig.controller, 2)?;
    ensure!(
        after.yaml == before.yaml,
        "the buttons differ after the restart: {after:?}"
    );
    rig.wait_mode(GAME_MODE)
}

#[test]
fn a_button_held_while_the_buttons_change_is_released() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let (mut shell, _game) = start_game_with_moved_buttons(&rig)?;
    rig.wait_mode(GAME_MODE)?;
    rig.plumber.fail_profile_load();
    return_home(&mut shell, "game-a")?;
    rig.wait_mode(SHELL_MODE)?;
    rig.emit("ui_accept", 1.0)?;
    shell.wait_shell_event("accept at home", |event| *event == pressed(Action::Accept))?;
    rig.plumber.wait_profile_load(rig.controller, 2)?;
    shell.wait_shell_event("the end of accept", |event| {
        *event == released(Action::Accept)
    })
}

#[test]
fn controllers_move_the_pointer_of_the_program_that_has_one() -> anyhow::Result<()> {
    let rig = Rig::start()?;
    let mut shell = start_shell(&rig.compositor)?;
    show_home(&mut shell)?;
    shell.set_game_buttons(ButtonLabels::Position, &SOUTH_AND_EAST_EXCHANGED)?;
    let mut program = connect_with_pointer(&mut shell, "program")?;
    program.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "program")?;
    rig.wait_mode(GAME_MODE)?;
    let in_program = rig.plumber.wait_profile_load(rig.controller, 1)?;
    ensure!(
        in_program.yaml.contains("speed_pps") && !in_program.yaml.contains("button: East"),
        "the stick does not move the pointer: {in_program:?}"
    );

    let overlay = show_overlay(&mut shell)?;
    let covered = rig.plumber.wait_profile_load(rig.controller, 2)?;
    ensure!(
        covered
            == ProfileLoad {
                yaml: DEFAULT_PROFILE.to_owned(),
                mode: SHELL_MODE,
            },
        "the stick still moves the pointer: {covered:?}"
    );
    shell.unmap(&overlay)?;
    let uncovered = rig.plumber.wait_profile_load(rig.controller, 3)?;
    ensure!(
        uncovered == in_program,
        "the pointer did not come back: {uncovered:?}"
    );
    Ok(())
}

#[test]
fn the_buttons_of_a_game_left_by_an_earlier_compositor_go() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let bus = SystemBus::start(dir.path())?;
    let mut plumber = FakeInputPlumber::start(&bus)?;
    let controller = plumber.add_device()?;
    let left = {
        let compositor = Compositor::start_with_bus(&["HDMI-A-1:1920x1080"], &bus)?;
        compositor.wait_first_frame("HDMI-A-1")?;
        let mut shell = start_shell(&compositor)?;
        show_home(&mut shell)?;
        shell.set_game_buttons(ButtonLabels::Position, &SOUTH_AND_EAST_EXCHANGED)?;
        let mut game = connect_game(&mut shell, "game-a")?;
        game.client.show(WindowSpec::opaque(GAME_A))?;
        foreground_game(&mut shell, "game-a")?;
        plumber.wait_profile_load(controller, 1)?
    };
    ensure!(left.yaml != DEFAULT_PROFILE, "no button was moved");

    let compositor = Compositor::start_with_bus(&["HDMI-A-1:1920x1080"], &bus)?;
    compositor.wait_first_frame("HDMI-A-1")?;
    let load = plumber.wait_profile_load(controller, 2)?;
    ensure!(
        load.yaml == DEFAULT_PROFILE,
        "the first profile did not come back: {load:?}"
    );
    Ok(())
}
