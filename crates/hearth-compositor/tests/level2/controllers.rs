//! Controllers in the shell protocol (ADR 0023): the list and the player
//! numbers, the order games see, the controller last used and the raw input
//! of one controller, against the fake InputPlumber.

use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::ensure;
use tempfile::TempDir;

use crate::client::WindowSpec;
use crate::client::{
    Action, Axis, Button, ButtonLabels, Client, ConfirmPlace, ConnectionType, ControllerEvent,
    InputEvent, ShellEvent,
};
use crate::debug_report::report;
use crate::harness::Compositor;
use crate::protocols::hearth_shell::hearth_controller_v1;
use crate::scenario::{
    GAME_A, GAME_ENGINE, connect_game, foreground_game, return_home, show_home, show_overlay,
    start_shell,
};
use hearth_test_inputplumber::{FakeInputPlumber, SystemBus, capabilities};

/// `InterceptMode` while the shell has focus, and for the controller whose
/// raw input is read.
const SHELL_MODE: u32 = 3;
const TESTED_MODE: u32 = 1;
/// `InterceptMode` while a game has focus.
const GAME_MODE: u32 = 1;

/// The names of the devices that the image's configurations of InputPlumber
/// make of the controllers of other devices.
const REMOTE: &str = "Hearth remote controller";
const GUEST: &str = "Hearth guest controller";

/// What a stream carries that is granted and ends before its controller moves.
const CUT_SHORT: [InputEvent; 2] = [
    InputEvent::ConfirmButton(ConfirmPlace::Bottom),
    InputEvent::Ended,
];

/// How often a controller sends its report again until the shell receives
/// it: the fake may announce a target's capabilities, and send the report,
/// before the compositor has attached that target.
const REPORT_RETRY: Duration = Duration::from_millis(50);

/// A compositor on a private system bus with a fake InputPlumber.
struct Rig {
    compositor: Compositor,
    plumber: FakeInputPlumber,
    _bus: SystemBus,
    _dir: TempDir,
}

impl Rig {
    /// Starts the compositor with `controllers` controllers plugged, which
    /// get the ids and indexes from 0.
    fn start(controllers: u32) -> anyhow::Result<Rig> {
        Rig::start_with(controllers, |_| Ok(()))
    }

    /// Like [`Rig::start`], after `prepare` ran on the fake InputPlumber
    /// that the compositor then finds.
    fn start_with(
        controllers: u32,
        prepare: impl FnOnce(&FakeInputPlumber) -> anyhow::Result<()>,
    ) -> anyhow::Result<Rig> {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let mut plumber = FakeInputPlumber::start(&bus)?;
        plumber.set_debug_capabilities(capabilities());
        for _ in 0..controllers {
            plumber.add_device()?;
        }
        prepare(&plumber)?;
        let compositor = Compositor::start_with_bus(&["HDMI-A-1:1920x1080"], &bus)?;
        compositor.wait_first_frame("HDMI-A-1")?;
        let rig = Rig {
            compositor,
            plumber,
            _bus: bus,
            _dir: dir,
        };
        if controllers > 0 {
            rig.wait_registered(controllers - 1)?;
        }
        if controllers >= 2 {
            rig.plumber.wait_orders_applied(1)?;
        }
        Ok(rig)
    }

    /// Waits until the compositor has registered the controller `id`.
    fn wait_registered(&self, id: u32) -> anyhow::Result<()> {
        self.compositor
            .wait_log(&format!("controller registered id={id} "))
    }

    /// The shell, with a home window so that controllers navigate.
    fn shell(&self) -> anyhow::Result<Client> {
        let mut shell = start_shell(&self.compositor)?;
        show_home(&mut shell)?;
        Ok(shell)
    }

    fn plug(&mut self) -> anyhow::Result<u32> {
        self.plumber.add_device()
    }
}

/// Waits until the bridge has handled what the main loop sent it before:
/// an event of `controller`, which must be in a mode that intercepts
/// `ui_accept`, reaches the shell after the commands sent earlier, so a
/// write that was asked for has been asked of the fake by then.
fn bridge_round_trip(rig: &Rig, shell: &mut Client, controller: u32) -> anyhow::Result<()> {
    let released = |state: &crate::client::ClientState| {
        state
            .shell_events
            .iter()
            .filter(|event| **event == action(Action::Accept, false))
            .count()
    };
    let before = released(&shell.state);
    rig.plumber.emit_intercepted(controller, "ui_accept", 1.0)?;
    rig.plumber.emit_intercepted(controller, "ui_accept", 0.0)?;
    shell.wait_for("the round trip through the bridge", |state| {
        released(state) > before
    })
}

fn controller(id: u32, event: ControllerEvent) -> ShellEvent {
    ShellEvent::Controller { id, event }
}

/// The controller events the shell has been told, in order.
fn controller_events(shell: &Client) -> Vec<&ShellEvent> {
    shell
        .state
        .shell_events
        .iter()
        .filter(|event| {
            matches!(
                event,
                ShellEvent::Controller { .. } | ShellEvent::ControllersDone
            )
        })
        .collect()
}

/// The connected controllers as the shell was told of them, with their
/// numbers, in player order.
fn players(events: &[ShellEvent]) -> Vec<(u32, u32)> {
    let mut numbers = BTreeMap::new();
    for event in events {
        match event {
            ShellEvent::Controller {
                id,
                event: ControllerEvent::Player(number),
            } => {
                numbers.insert(*id, *number);
            }
            ShellEvent::Controller {
                id,
                event: ControllerEvent::Removed,
            } => {
                numbers.remove(id);
            }
            _ => {}
        }
    }
    let mut players: Vec<(u32, u32)> = numbers.into_iter().collect();
    players.sort_by_key(|&(_, number)| number);
    players
}

/// Whether the last controller event the shell was told is the end of a
/// group, so that the numbers are consistent.
fn is_consistent(events: &[ShellEvent]) -> bool {
    events
        .iter()
        .rev()
        .find(|event| {
            matches!(
                event,
                ShellEvent::Controller { .. } | ShellEvent::ControllersDone
            )
        })
        .is_some_and(|event| *event == ShellEvent::ControllersDone)
}

fn done_count(shell: &Client) -> usize {
    shell
        .state
        .shell_events
        .iter()
        .filter(|event| **event == ShellEvent::ControllersDone)
        .count()
}

/// Waits until the shell is told that the controllers `expected`, as
/// (id, number) in player order, are connected, and consistent.
fn wait_players(shell: &mut Client, expected: &[(u32, u32)]) -> anyhow::Result<()> {
    shell.wait_for(&format!("the players {expected:?}"), |state| {
        is_consistent(&state.shell_events) && players(&state.shell_events) == expected
    })
}

/// Waits until the shell has been told of `count` groups of changes.
fn wait_done(shell: &mut Client, count: usize) -> anyhow::Result<()> {
    shell.wait_for(&format!("{count} controllers_done events"), |state| {
        state
            .shell_events
            .iter()
            .filter(|event| **event == ShellEvent::ControllersDone)
            .count()
            >= count
    })
}

/// The position of the first event of the shell that satisfies `matches`.
fn position(shell: &Client, matches: impl Fn(&ShellEvent) -> bool) -> anyhow::Result<usize> {
    shell
        .state
        .shell_events
        .iter()
        .position(matches)
        .ok_or_else(|| anyhow::anyhow!("no such event among {:?}", shell.state.shell_events))
}

#[test]
fn bind_lists_the_controllers_in_player_order_and_ends_with_done() -> anyhow::Result<()> {
    let rig = Rig::start(2)?;
    let mut shell = start_shell(&rig.compositor)?;
    shell.roundtrip()?;

    let events: Vec<ShellEvent> = controller_events(&shell).into_iter().cloned().collect();
    let name = |id: u32| ControllerEvent::Name(format!("Fake controller {id}"));
    assert_eq!(
        events,
        [
            controller(0, ControllerEvent::Created),
            controller(0, name(0)),
            controller(0, ControllerEvent::Connection(ConnectionType::Unknown)),
            controller(0, ControllerEvent::Device(String::new())),
            controller(0, ControllerEvent::ButtonLabels(ButtonLabels::Position)),
            controller(0, ControllerEvent::Player(1)),
            controller(1, ControllerEvent::Created),
            controller(1, name(1)),
            controller(1, ControllerEvent::Connection(ConnectionType::Unknown)),
            controller(1, ControllerEvent::Device(String::new())),
            controller(1, ControllerEvent::ButtonLabels(ButtonLabels::Position)),
            controller(1, ControllerEvent::Player(2)),
            ShellEvent::ControllersDone,
        ]
    );
    let done = position(&shell, |event| *event == ShellEvent::ControllersDone)?;
    let foreground = position(&shell, |event| matches!(event, ShellEvent::Foreground(_)))?;
    ensure!(
        done < foreground,
        "controllers_done came after foreground: {:?}",
        shell.state.shell_events
    );
    Ok(())
}

#[test]
fn bind_without_controllers_ends_with_done() -> anyhow::Result<()> {
    let rig = Rig::start(0)?;
    let mut shell = start_shell(&rig.compositor)?;
    shell.roundtrip()?;
    assert_eq!(controller_events(&shell), [&ShellEvent::ControllersDone]);
    Ok(())
}

#[test]
fn a_controller_connecting_and_going_at_home_is_reported_with_the_renumbering() -> anyhow::Result<()>
{
    let mut rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1)])?;
    let before = shell.state.shell_events.len();

    assert_eq!(rig.plug()?, 1);
    wait_players(&mut shell, &[(0, 1), (1, 2)])?;
    assert_eq!(
        shell.state.shell_events[before..],
        [
            controller(1, ControllerEvent::Created),
            controller(1, ControllerEvent::Name("Fake controller 1".to_owned())),
            controller(1, ControllerEvent::Connection(ConnectionType::Unknown)),
            controller(1, ControllerEvent::Device(String::new())),
            controller(1, ControllerEvent::ButtonLabels(ButtonLabels::Position)),
            controller(1, ControllerEvent::Player(2)),
            ShellEvent::ControllersDone,
        ]
    );

    let before = shell.state.shell_events.len();
    rig.plumber.remove_device(0)?;
    wait_players(&mut shell, &[(1, 1)])?;
    assert_eq!(
        shell.state.shell_events[before..],
        [
            controller(0, ControllerEvent::Removed),
            controller(1, ControllerEvent::Player(1)),
            ShellEvent::ControllersDone,
        ]
    );
    Ok(())
}

#[test]
fn a_hole_is_kept_during_a_game_and_filled_by_the_next_controller() -> anyhow::Result<()> {
    let mut rig = Rig::start(2)?;
    let mut shell = rig.shell()?;
    let _game = connect_game(&mut shell, "game-a")?;
    wait_players(&mut shell, &[(0, 1), (1, 2)])?;
    let before = shell.state.shell_events.len();

    rig.plumber.remove_device(0)?;
    wait_players(&mut shell, &[(1, 2)])?;
    assert_eq!(
        shell.state.shell_events[before..],
        [
            controller(0, ControllerEvent::Removed),
            ShellEvent::ControllersDone,
        ]
    );

    rig.plug()?;
    wait_players(&mut shell, &[(2, 1), (1, 2)])
}

#[test]
fn numbers_close_up_when_the_last_game_goes() -> anyhow::Result<()> {
    let mut rig = Rig::start(3)?;
    let mut shell = rig.shell()?;
    let game_a = connect_game(&mut shell, "game-a")?;
    let game_b = connect_game(&mut shell, "game-b")?;
    wait_players(&mut shell, &[(0, 1), (1, 2), (2, 3)])?;
    rig.plumber.remove_device(0)?;
    wait_players(&mut shell, &[(1, 2), (2, 3)])?;

    drop(game_a);
    shell.wait_shell_event("the first game to go", |event| {
        *event == ShellEvent::GameGone("game-a".to_owned())
    })?;
    assert_eq!(players(&shell.state.shell_events), [(1, 2), (2, 3)]);

    let before = shell.state.shell_events.len();
    drop(game_b);
    wait_players(&mut shell, &[(1, 1), (2, 2)])?;
    assert_eq!(
        shell.state.shell_events[before..]
            .iter()
            .filter(|event| matches!(event, ShellEvent::Controller { .. }))
            .cloned()
            .collect::<Vec<_>>(),
        [
            controller(1, ControllerEvent::Player(1)),
            controller(2, ControllerEvent::Player(2)),
        ]
    );
    Ok(())
}

#[test]
fn set_player_order_renumbers_answers_and_writes_the_order() -> anyhow::Result<()> {
    let rig = Rig::start(3)?;
    rig.plumber.wait_order_writes(1)?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1), (1, 2), (2, 3)])?;
    let before = shell.state.shell_events.len();

    shell.set_player_order(&[2, 0])?;
    wait_players(&mut shell, &[(2, 1), (0, 2), (1, 3)])?;
    assert_eq!(
        shell.state.shell_events[before..],
        [
            controller(2, ControllerEvent::Player(1)),
            controller(0, ControllerEvent::Player(2)),
            controller(1, ControllerEvent::Player(3)),
            ShellEvent::ControllersDone,
        ]
    );
    rig.plumber.wait_order(&[2, 0, 1])?;
    assert_eq!(rig.plumber.order_writes().len(), 2);
    assert!(rig.plumber.gamepad_creations().ends_with(&[2, 0, 1]));
    Ok(())
}

#[test]
fn unknown_and_repeated_ids_in_an_order_are_ignored() -> anyhow::Result<()> {
    let rig = Rig::start(3)?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1), (1, 2), (2, 3)])?;

    shell.set_player_order(&[9, 1, 1, 7])?;
    wait_players(&mut shell, &[(1, 1), (0, 2), (2, 3)])?;
    rig.plumber.wait_order(&[1, 0, 2])
}

#[test]
fn an_order_that_changes_nothing_is_still_answered_and_written() -> anyhow::Result<()> {
    let rig = Rig::start(2)?;
    rig.plumber.wait_order_writes(1)?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1), (1, 2)])?;
    let done = done_count(&shell);

    shell.set_player_order(&[0, 1])?;
    wait_done(&mut shell, done + 1)?;
    rig.plumber.wait_order_writes(2)?;
    assert_eq!(rig.plumber.order_writes().last(), Some(&vec![0, 1]));
    Ok(())
}

#[test]
fn a_second_controller_at_home_writes_the_order_once() -> anyhow::Result<()> {
    let mut rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1)])?;

    rig.plug()?;
    wait_players(&mut shell, &[(0, 1), (1, 2)])?;
    rig.plumber.wait_order(&[0, 1])?;
    shell.set_player_order(&[0, 1])?;
    rig.plumber.wait_order_writes(2)?;
    assert_eq!(rig.plumber.order_writes(), [vec![0, 1], vec![0, 1]]);
    Ok(())
}

#[test]
fn no_order_is_written_during_a_game_but_one_when_the_last_game_goes() -> anyhow::Result<()> {
    let mut rig = Rig::start(2)?;
    rig.plumber.wait_order_writes(1)?;
    let mut shell = rig.shell()?;
    let game = connect_game(&mut shell, "game-a")?;
    wait_players(&mut shell, &[(0, 1), (1, 2)])?;

    rig.plug()?;
    wait_players(&mut shell, &[(0, 1), (1, 2), (2, 3)])?;
    rig.plumber.remove_device(0)?;
    wait_players(&mut shell, &[(1, 2), (2, 3)])?;

    drop(game);
    rig.plumber.wait_order(&[1, 2])?;
    shell.set_player_order(&[2, 1])?;
    rig.plumber.wait_order(&[2, 1])?;
    assert_eq!(
        rig.plumber.order_writes(),
        [vec![0, 1], vec![1, 2], vec![2, 1]]
    );
    Ok(())
}

#[test]
fn a_restarted_shell_sees_the_same_ids_and_numbers() -> anyhow::Result<()> {
    let rig = Rig::start(3)?;
    let mut shell = rig.shell()?;
    shell.set_player_order(&[2])?;
    let expected = [(2, 1), (0, 2), (1, 3)];
    wait_players(&mut shell, &expected)?;

    drop(shell);
    rig.compositor.wait_log("shell gone")?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &expected)
}

#[test]
fn the_active_controller_is_told_before_the_action_and_only_when_it_changes() -> anyhow::Result<()>
{
    let rig = Rig::start(2)?;
    let mut shell = rig.shell()?;
    rig.plumber.wait_mode(0, SHELL_MODE)?;
    rig.plumber.wait_mode(1, SHELL_MODE)?;

    for _ in 0..2 {
        rig.plumber.emit_intercepted(1, "ui_accept", 1.0)?;
        rig.plumber.emit_intercepted(1, "ui_accept", 0.0)?;
    }
    rig.plumber.emit_intercepted(0, "ui_back", 1.0)?;
    rig.plumber.emit_intercepted(0, "ui_back", 0.0)?;
    shell.wait_shell_event("back released", |event| {
        *event == action(Action::Back, false)
    })?;

    let trace: Vec<&ShellEvent> = shell
        .state
        .shell_events
        .iter()
        .filter(|event| {
            matches!(
                event,
                ShellEvent::Action { .. }
                    | ShellEvent::Controller {
                        event: ControllerEvent::Active,
                        ..
                    }
            )
        })
        .collect();
    assert_eq!(
        trace,
        [
            &controller(1, ControllerEvent::Active),
            &action(Action::Accept, true),
            &action(Action::Accept, false),
            &action(Action::Accept, true),
            &action(Action::Accept, false),
            &controller(0, ControllerEvent::Active),
            &action(Action::Back, true),
            &action(Action::Back, false),
        ]
    );
    let sources = [1, 1, 1, 1, 0, 0].map(Some);
    assert_eq!(shell.state.action_sources, sources);
    Ok(())
}

#[test]
fn a_restarted_shell_is_told_which_controller_is_active() -> anyhow::Result<()> {
    let rig = Rig::start(2)?;
    let mut shell = rig.shell()?;
    rig.plumber.wait_mode(1, SHELL_MODE)?;
    rig.plumber.emit_intercepted(1, "ui_accept", 1.0)?;
    shell.wait_shell_event("accept", |event| *event == action(Action::Accept, true))?;

    drop(shell);
    rig.compositor.wait_log("shell gone")?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1), (1, 2)])?;
    let events: Vec<ShellEvent> = controller_events(&shell).into_iter().cloned().collect();
    let active = events
        .iter()
        .position(|event| *event == controller(1, ControllerEvent::Active))
        .ok_or_else(|| anyhow::anyhow!("no active event in {events:?}"))?;
    assert_eq!(
        events[active - 1],
        controller(1, ControllerEvent::Player(2))
    );
    assert_eq!(events[active + 1], ShellEvent::ControllersDone);
    Ok(())
}

#[test]
fn start_input_reads_one_controller_and_leaves_the_others_navigating() -> anyhow::Result<()> {
    let rig = Rig::start(2)?;
    let mut shell = rig.shell()?;
    rig.plumber.wait_mode(0, SHELL_MODE)?;
    rig.plumber.wait_mode(1, SHELL_MODE)?;

    shell.start_input(1)?;
    shell.roundtrip()?;
    rig.plumber.wait_mode(1, TESTED_MODE)?;
    rig.plumber.wait_debug_target(1)?;
    assert_eq!(rig.plumber.mode(0), SHELL_MODE);

    rig.plumber.emit_intercepted(0, "ui_accept", 1.0)?;
    shell.wait_shell_event("accept of the other controller", |event| {
        *event == action(Action::Accept, true)
    })?;

    rig.plumber.emit_report(
        1,
        &report(
            &[Button::South, Button::DpadUp, Button::R3],
            &[(Axis::LeftX, 1.0), (Axis::RightY, -1.0), (Axis::R2, 1.0)],
        ),
    )?;
    let pressed = [
        InputEvent::Axis {
            axis: Axis::LeftX,
            value: 1.0,
        },
        InputEvent::Axis {
            axis: Axis::RightY,
            value: -1.0,
        },
        InputEvent::Axis {
            axis: Axis::R2,
            value: 1.0,
        },
        InputEvent::Button {
            button: Button::South,
            pressed: true,
        },
        InputEvent::Button {
            button: Button::DpadUp,
            pressed: true,
        },
        InputEvent::Button {
            button: Button::R3,
            pressed: true,
        },
    ];
    shell.wait_for("the first report", |state| {
        pressed
            .iter()
            .all(|event| state.input_events.contains(event))
    })?;
    assert_eq!(
        shell.state.input_events.first(),
        Some(&InputEvent::ConfirmButton(ConfirmPlace::Bottom))
    );
    rig.plumber.emit_report(1, &report(&[], &[]))?;
    let released = [
        InputEvent::Axis {
            axis: Axis::LeftX,
            value: 0.0,
        },
        InputEvent::Axis {
            axis: Axis::RightY,
            value: 0.0,
        },
        InputEvent::Axis {
            axis: Axis::R2,
            value: 0.0,
        },
        InputEvent::Button {
            button: Button::South,
            pressed: false,
        },
        InputEvent::Button {
            button: Button::DpadUp,
            pressed: false,
        },
        InputEvent::Button {
            button: Button::R3,
            pressed: false,
        },
    ];
    shell.wait_for("the release", |state| {
        released
            .iter()
            .all(|event| state.input_events.contains(event))
    })?;

    // The tested controller sends no action, but guide still arrives.
    rig.plumber.emit(1, "ui_accept", 1.0)?;
    rig.plumber.emit_intercepted(1, "ui_guide", 1.0)?;
    shell.wait_shell_event("guide of the tested controller", |event| {
        *event == action(Action::Guide, true)
    })?;
    assert_eq!(
        shell
            .state
            .shell_events
            .iter()
            .filter(|event| **event == action(Action::Accept, true))
            .count(),
        1
    );

    shell.destroy_input()?;
    rig.plumber.wait_mode(1, SHELL_MODE)?;
    rig.plumber.wait_no_debug_targets()
}

#[test]
fn start_input_is_refused_while_a_game_is_connected() -> anyhow::Result<()> {
    let rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    let _game = connect_game(&mut shell, "game-a")?;
    rig.plumber.wait_mode(0, SHELL_MODE)?;

    shell.start_input(0)?;
    shell.roundtrip()?;
    shell.wait_for("the stream to end", |state| {
        state.input_events == [InputEvent::Ended]
    })?;
    bridge_round_trip(&rig, &mut shell, 0)?;
    assert!(rig.plumber.debug_targets().is_empty());
    assert_eq!(rig.plumber.mode(0), SHELL_MODE);
    Ok(())
}

#[test]
fn the_stream_ends_when_a_game_connects() -> anyhow::Result<()> {
    let rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)?;

    let _game = connect_game(&mut shell, "game-a")?;
    shell.wait_for("the stream to end", |state| state.input_events == CUT_SHORT)?;
    rig.plumber.wait_mode(0, SHELL_MODE)?;
    rig.plumber.wait_no_debug_targets()
}

#[test]
fn the_stream_ends_when_its_controller_goes() -> anyhow::Result<()> {
    let mut rig = Rig::start(2)?;
    let mut shell = rig.shell()?;
    shell.start_input(1)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(1)?;

    rig.plumber.remove_device(1)?;
    shell.wait_for("the stream to end", |state| state.input_events == CUT_SHORT)?;
    wait_players(&mut shell, &[(0, 1)])?;
    rig.plumber.wait_no_debug_targets()?;
    assert_eq!(rig.plumber.mode(0), SHELL_MODE);
    Ok(())
}

#[test]
fn a_request_on_a_removed_controller_is_harmless() -> anyhow::Result<()> {
    let mut rig = Rig::start(2)?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1), (1, 2)])?;
    rig.plumber.remove_device(1)?;
    wait_players(&mut shell, &[(0, 1)])?;

    shell.start_input(1)?;
    shell.roundtrip()?;
    shell.wait_for("the stream to end", |state| {
        state.input_events == [InputEvent::Ended]
    })?;
    shell.destroy_controller(1)?;
    rig.compositor.check_alive()?;
    assert!(rig.plumber.debug_targets().is_empty());
    Ok(())
}

#[test]
fn the_stream_ends_when_inputplumber_restarts() -> anyhow::Result<()> {
    let mut rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)?;

    rig.plumber.restart()?;
    shell.wait_for("the stream to end", |state| state.input_events == CUT_SHORT)?;
    wait_players(&mut shell, &[(1, 1)])?;
    let events = &shell.state.shell_events;
    let at = |wanted: &ShellEvent| events.iter().position(|event| event == wanted);
    let interrupted = at(&ShellEvent::ControllersInterrupted);
    assert!(interrupted.is_some());
    assert!(interrupted < at(&controller(0, ControllerEvent::Removed)));

    shell.start_input(1)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)
}

#[test]
fn signals_sent_before_the_device_listing_do_not_announce_the_controllers_again()
-> anyhow::Result<()> {
    let mut rig = Rig::start(2)?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1), (1, 2)])?;
    let writes = rig.plumber.mode_writes(0).len();

    rig.plumber.restart_holding_listing()?;
    rig.plumber.wait_listings_held(1)?;
    rig.plumber.reannounce_device(0)?;
    rig.plumber.reannounce_device(1)?;
    rig.plumber.release_listing();

    wait_players(&mut shell, &[(2, 1), (3, 2)])?;
    rig.plumber.wait_writes(0, writes + 1)?;
    bridge_round_trip(&rig, &mut shell, 0)?;
    assert_eq!(players(&shell.state.shell_events), [(2, 1), (3, 2)]);
    Ok(())
}

#[test]
fn a_controller_announced_after_the_listing_was_computed_is_announced() -> anyhow::Result<()> {
    let mut rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1)])?;

    rig.plumber.restart_holding_listing()?;
    rig.plumber.wait_listings_held(1)?;
    rig.plumber.announce_device_missing_from_listing()?;
    rig.plumber.release_listing();

    wait_players(&mut shell, &[(1, 1), (2, 2)])
}

#[test]
fn a_debug_target_created_at_resume_for_an_ended_stream_is_stopped() -> anyhow::Result<()> {
    let rig = Rig::start(2)?;
    rig.plumber.wait_order(&[0, 1])?;
    let mut shell = rig.shell()?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)?;
    let first = rig.plumber.debug_targets_of(0);

    rig.plumber.hold_resume();
    rig.plumber.write_order(&[1, 0])?;
    rig.plumber.wait_suspended(0)?;
    rig.plumber.wait_replaced_debug_target(0, &first)?;
    shell.destroy_input()?;
    rig.plumber.wait_no_debug_targets()?;

    rig.plumber.release_resume();
    rig.plumber.wait_debug_targets_created(3)?;
    rig.plumber.wait_no_debug_targets()
}

#[test]
fn the_stream_ends_when_the_shell_destroys_its_object() -> anyhow::Result<()> {
    let rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)?;
    rig.plumber.wait_mode(0, TESTED_MODE)?;

    shell.destroy_shell()?;
    rig.plumber.wait_no_debug_targets()?;
    rig.plumber.wait_writes(0, 3)?;
    assert_eq!(rig.plumber.mode(0), SHELL_MODE);
    rig.compositor.check_alive()?;

    shell.bind_shell()?;
    shell.roundtrip()?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)
}

#[test]
fn a_game_that_connects_while_the_shell_is_unbound_refuses_the_stream() -> anyhow::Result<()> {
    let rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    let socket = shell.create_game_socket(Some(GAME_ENGINE), Some("game-a"))?;
    shell.destroy_shell()?;
    let mut game = Client::connect_to(socket.path())?;
    game.roundtrip()?;

    shell.bind_shell()?;
    shell.roundtrip()?;
    wait_players(&mut shell, &[(0, 1)])?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    shell.wait_for("the stream to end", |state| {
        state.input_events == [InputEvent::Ended]
    })?;
    bridge_round_trip(&rig, &mut shell, 0)?;
    assert!(rig.plumber.debug_targets().is_empty());
    Ok(())
}

#[test]
fn a_second_stream_is_a_protocol_error() -> anyhow::Result<()> {
    let rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    shell.start_input(0)?;
    shell.start_input(0)?;

    let error = shell.expect_protocol_error()?;
    ensure!(
        error.object_interface == "hearth_controller_v1"
            && error.code == hearth_controller_v1::Error::InputActive as u32,
        "unexpected error {error:?}"
    );
    rig.compositor.check_alive()
}

#[test]
fn the_order_asked_for_during_a_stream_is_written_when_it_ends() -> anyhow::Result<()> {
    let rig = Rig::start(3)?;
    rig.plumber.wait_order(&[0, 1, 2])?;
    let mut shell = rig.shell()?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)?;
    let target = rig.plumber.debug_targets_of(0);

    shell.set_player_order(&[1, 0])?;
    wait_players(&mut shell, &[(1, 1), (0, 2), (2, 3)])?;
    bridge_round_trip(&rig, &mut shell, 2)?;
    assert_eq!(rig.plumber.order_writes().len(), 1);
    assert_eq!(rig.plumber.debug_targets_of(0), target);

    shell.destroy_input()?;
    rig.plumber.wait_order(&[1, 0, 2])?;
    shell.set_player_order(&[0, 1, 2])?;
    rig.plumber.wait_order(&[0, 1, 2])?;
    assert_eq!(
        rig.plumber.order_writes(),
        [vec![0, 1, 2], vec![1, 0, 2], vec![0, 1, 2]]
    );
    assert_eq!(
        rig.plumber.debug_targets_at_order_writes()[1],
        0,
        "the order was written before the debug target was stopped"
    );
    Ok(())
}

/// Waits for a report of the stream's target, sent as often as it takes for
/// the compositor to know the target's capabilities.
fn wait_for_report(shell: &mut Client, rig: &Rig, button: Button) -> anyhow::Result<()> {
    let held = report(&[button], &[]);
    shell.wait_for_retrying(
        "the report of the new target",
        REPORT_RETRY,
        || rig.plumber.emit_report(0, &held),
        |state| {
            state.input_events.contains(&InputEvent::Button {
                button,
                pressed: true,
            })
        },
    )?;
    ensure!(
        !shell.state.input_events.contains(&InputEvent::Ended),
        "the stream ended: {:?}",
        shell.state.input_events
    );
    Ok(())
}

/// Ends the stream and checks that no debug target is left, listed by a
/// device or not.
fn end_stream_leaving_nothing(shell: &mut Client, rig: &Rig) -> anyhow::Result<()> {
    shell.destroy_input()?;
    rig.plumber.wait_no_debug_targets()?;
    ensure!(
        rig.plumber
            .target_devices(0)
            .iter()
            .all(|target| !target.contains("/debug")),
        "a device lists a stopped debug target: {:?}",
        rig.plumber.target_devices(0)
    );
    Ok(())
}

#[test]
fn the_stream_survives_a_reorder() -> anyhow::Result<()> {
    let rig = Rig::start(2)?;
    rig.plumber.wait_order(&[0, 1])?;
    let mut shell = rig.shell()?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)?;
    let first = rig.plumber.debug_targets_of(0);

    rig.plumber.write_order(&[1, 0])?;
    rig.plumber.wait_order(&[1, 0])?;
    rig.plumber.wait_debug_targets_on(0, 1)?;
    ensure!(
        rig.plumber.debug_targets_of(0) != first,
        "the debug target was not created again"
    );

    wait_for_report(&mut shell, &rig, Button::East)?;
    end_stream_leaving_nothing(&mut shell, &rig)
}

#[test]
fn the_stream_survives_a_resume_that_stops_its_target() -> anyhow::Result<()> {
    let rig = Rig::start(2)?;
    rig.plumber.wait_order(&[0, 1])?;
    let mut shell = rig.shell()?;

    rig.plumber.hold_resume();
    rig.plumber.write_order(&[1, 0])?;
    rig.plumber.wait_suspended(0)?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)?;
    let first = rig.plumber.debug_targets_of(0);

    rig.plumber.release_resume();
    rig.plumber.wait_order(&[1, 0])?;
    rig.plumber.wait_debug_targets_on(0, 1)?;
    ensure!(
        rig.plumber.debug_targets_of(0) != first,
        "the debug target of the suspension was not replaced"
    );

    wait_for_report(&mut shell, &rig, Button::South)?;
    end_stream_leaving_nothing(&mut shell, &rig)
}

#[test]
fn a_replacement_attached_during_a_suspension_leaves_no_second_debug_target() -> anyhow::Result<()>
{
    let rig = Rig::start(2)?;
    rig.plumber.wait_order(&[0, 1])?;
    let mut shell = rig.shell()?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)?;
    let first = rig.plumber.debug_targets_of(0);

    rig.plumber.hold_resume();
    rig.plumber.write_order(&[1, 0])?;
    rig.plumber.wait_suspended(0)?;
    rig.plumber.wait_replaced_debug_target(0, &first)?;
    rig.plumber.release_resume();
    rig.plumber.wait_order(&[1, 0])?;

    wait_for_report(&mut shell, &rig, Button::West)?;
    end_stream_leaving_nothing(&mut shell, &rig)
}

#[test]
fn a_stream_started_during_a_reorder_ends_with_one_debug_target() -> anyhow::Result<()> {
    let rig = Rig::start(2)?;
    rig.plumber.wait_order(&[0, 1])?;
    let mut shell = rig.shell()?;

    rig.plumber.write_order(&[1, 0])?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_order(&[1, 0])?;
    rig.plumber.wait_debug_targets_on(0, 1)?;

    let held = report(&[Button::West], &[]);
    shell.wait_for_retrying(
        "the report",
        REPORT_RETRY,
        || rig.plumber.emit_report(0, &held),
        |state| {
            state.input_events.contains(&InputEvent::Button {
                button: Button::West,
                pressed: true,
            })
        },
    )?;
    shell.destroy_input()?;
    rig.plumber.wait_no_debug_targets()
}

#[test]
fn a_debug_target_another_client_attaches_to_the_tested_controller_is_stopped() -> anyhow::Result<()>
{
    let rig = Rig::start(2)?;
    let mut shell = rig.shell()?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)?;

    rig.plumber.attach_foreign_debug_target(0)?;
    rig.plumber.wait_debug_targets_on(0, 1)?;

    rig.plumber.emit_report(0, &report(&[Button::North], &[]))?;
    shell.wait_for("the report", |state| {
        state.input_events.contains(&InputEvent::Button {
            button: Button::North,
            pressed: true,
        })
    })?;
    shell.destroy_input()?;
    rig.plumber.wait_no_debug_targets()
}

#[test]
fn the_stream_ends_when_its_device_is_announced_again() -> anyhow::Result<()> {
    let rig = Rig::start(2)?;
    let mut shell = rig.shell()?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)?;
    rig.plumber.wait_mode(0, TESTED_MODE)?;

    rig.plumber.reannounce_device(0)?;
    shell.wait_for("the stream to end", |state| state.input_events == CUT_SHORT)?;
    rig.plumber.wait_no_debug_targets()?;
    rig.plumber.wait_mode(0, SHELL_MODE)
}

#[test]
fn a_stream_asked_for_after_the_shell_object_was_destroyed_is_refused() -> anyhow::Result<()> {
    let rig = Rig::start(2)?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1), (1, 2)])?;
    shell.destroy_shell()?;

    shell.start_input(0)?;
    shell.roundtrip()?;
    shell.wait_for("the stream to end", |state| {
        state.input_events == [InputEvent::Ended]
    })?;
    shell.bind_shell()?;
    shell.roundtrip()?;
    wait_players(&mut shell, &[(0, 1), (1, 2)])?;
    bridge_round_trip(&rig, &mut shell, 1)?;
    assert!(rig.plumber.debug_targets().is_empty());
    Ok(())
}

#[test]
fn a_controller_attaching_during_a_write_of_the_order_is_not_removed() -> anyhow::Result<()> {
    let mut rig = Rig::start(2)?;
    rig.plumber.wait_order(&[0, 1])?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1), (1, 2)])?;
    let before = shell.state.shell_events.len();

    rig.plumber.write_order(&[1])?;
    rig.plug()?;
    wait_players(&mut shell, &[(0, 1), (1, 2), (2, 3)])?;
    // The compositor answers the new member by writing the order again; the
    // write of `[1]` is overtaken, so it is the last write that is awaited.
    rig.plumber.wait_order(&[0, 1, 2])?;
    assert_eq!(
        rig.plumber.order_writes(),
        [vec![0, 1], vec![1], vec![0, 1, 2]]
    );
    bridge_round_trip(&rig, &mut shell, 0)?;
    ensure!(
        !shell.state.shell_events[before..]
            .iter()
            .any(|event| matches!(
                event,
                ShellEvent::Controller {
                    event: ControllerEvent::Removed,
                    ..
                }
            )),
        "a controller was removed: {:?}",
        &shell.state.shell_events[before..]
    );
    Ok(())
}

#[test]
fn a_device_is_a_controller_once_it_has_a_gamepad_target() -> anyhow::Result<()> {
    let mut rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1)])?;

    let index = rig.plumber.add_device_without_gamepad()?;
    bridge_round_trip(&rig, &mut shell, 0)?;
    assert_eq!(players(&shell.state.shell_events), [(0, 1)]);

    let gamepad = rig.plumber.create_gamepad(index)?;
    bridge_round_trip(&rig, &mut shell, 0)?;
    assert_eq!(players(&shell.state.shell_events), [(0, 1)]);

    rig.plumber.attach_gamepad(index, gamepad)?;
    wait_players(&mut shell, &[(0, 1), (1, 2)])
}

#[test]
fn a_debug_target_left_by_an_earlier_compositor_is_stopped() -> anyhow::Result<()> {
    let rig = Rig::start_with(1, |plumber| plumber.leave_debug_target().map(drop))?;
    rig.plumber.wait_no_debug_targets()
}

#[test]
fn a_controller_replugged_before_the_listing_is_answered_is_announced() -> anyhow::Result<()> {
    let mut rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1)])?;

    rig.plumber.restart_holding_listing()?;
    rig.plumber.wait_listings_held(1)?;
    rig.plumber.announce_replug(0)?;
    rig.plumber.release_listing();

    shell.wait_for("the replugged controller", |state| {
        is_consistent(&state.shell_events)
            && matches!(players(&state.shell_events)[..], [(id, 1)] if id > 0)
    })
}

#[test]
fn controllers_are_found_after_a_failed_read_of_the_order() -> anyhow::Result<()> {
    let rig = Rig::start_with(1, |plumber| {
        plumber.fail_order_read();
        Ok(())
    })?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1)])?;
    rig.compositor.wait_log("cannot read the gamepad order")
}

#[test]
fn an_input_held_while_the_debug_target_is_replaced_is_released() -> anyhow::Result<()> {
    let rig = Rig::start(2)?;
    rig.plumber.wait_order(&[0, 1])?;
    let mut shell = rig.shell()?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    wait_for_report(&mut shell, &rig, Button::South)?;

    rig.plumber.write_order(&[1, 0])?;
    let released = InputEvent::Button {
        button: Button::South,
        pressed: false,
    };
    shell.wait_for("the held button to be released", |state| {
        state.input_events.contains(&released)
    })?;
    rig.plumber.wait_order(&[1, 0])?;
    wait_for_report(&mut shell, &rig, Button::East)?;
    end_stream_leaving_nothing(&mut shell, &rig)
}

#[test]
fn a_controller_announced_while_a_failed_listing_is_made_again_is_found() -> anyhow::Result<()> {
    let mut rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    wait_players(&mut shell, &[(0, 1)])?;

    rig.plumber.restart_holding_listing()?;
    rig.plumber.wait_listings_held(1)?;
    rig.plumber.announce_replug(0)?;
    rig.compositor
        .wait_log("cannot list InputPlumber devices")?;
    wait_players(&mut shell, &[(1, 1)])?;

    rig.plumber.wait_listings_held(2)?;
    rig.plumber.announce_device_missing_from_listing()?;
    rig.plumber.release_listing();
    wait_players(&mut shell, &[(1, 1), (2, 2)])
}

#[test]
fn a_debug_target_created_after_the_stream_gave_up_is_stopped() -> anyhow::Result<()> {
    let rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    rig.plumber.hold_creation_replies();
    shell.start_input(0)?;
    shell.wait_for("the stream to end", |state| state.input_events == CUT_SHORT)?;

    rig.plumber.release_creation_replies();
    rig.plumber.wait_no_debug_targets()
}

#[test]
fn a_debug_target_created_at_resume_is_stopped_while_another_controller_streams()
-> anyhow::Result<()> {
    let rig = Rig::start(2)?;
    rig.plumber.wait_order(&[0, 1])?;
    let mut shell = rig.shell()?;
    shell.start_input(0)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(0)?;
    let first = rig.plumber.debug_targets_of(0);

    rig.plumber.hold_resume();
    rig.plumber.write_order(&[0])?;
    rig.plumber.wait_suspended(0)?;
    rig.plumber.wait_replaced_debug_target(0, &first)?;
    shell.destroy_input()?;
    rig.plumber.wait_no_debug_targets()?;
    shell.start_input(1)?;
    shell.roundtrip()?;
    rig.plumber.wait_debug_target(1)?;

    rig.plumber.release_resume();
    rig.plumber.wait_debug_targets_created(4)?;
    rig.plumber.wait_debug_targets_on(1, 1)
}

fn action(action: Action, pressed: bool) -> ShellEvent {
    ShellEvent::Action { action, pressed }
}

#[test]
fn the_shell_is_told_of_the_keyboards_as_they_come_and_go() -> anyhow::Result<()> {
    let rig = Rig::start(0)?;
    rig.compositor
        .control_ok("keyboard first /sys/devices/first")?;
    let mut shell = start_shell(&rig.compositor)?;
    rig.compositor
        .control_ok("keyboard second /sys/devices/second")?;
    rig.compositor.control_ok("no-keyboard first")?;
    rig.compositor.control_ok("no-keyboard unknown")?;
    shell.wait_for("a keyboard to go", |state| {
        state
            .shell_events
            .contains(&ShellEvent::KeyboardRemoved { id: 0 })
    })?;
    let keyboard = |id: u32, syspath: &str| ShellEvent::Keyboard {
        id,
        syspath: syspath.into(),
    };
    let told: Vec<&ShellEvent> = shell
        .state
        .shell_events
        .iter()
        .filter(|event| {
            matches!(
                event,
                ShellEvent::Keyboard { .. } | ShellEvent::KeyboardRemoved { .. }
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            &keyboard(0, "/sys/devices/first"),
            &keyboard(1, "/sys/devices/second"),
            &ShellEvent::KeyboardRemoved { id: 0 },
        ]
    );
    Ok(())
}

#[test]
fn a_game_taken_along_sees_its_player_first_until_they_are_back() -> anyhow::Result<()> {
    let mut rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    let _game = connect_game(&mut shell, "game-a")?;
    let remote = rig.plumber.add_named_device(REMOTE)?;
    wait_players(&mut shell, &[(1, 1), (0, 2)])?;
    rig.plumber.wait_order(&[1, 0])?;
    rig.plumber.remove_device(remote)?;
    wait_players(&mut shell, &[(0, 1)])?;
    rig.plumber.wait_order(&[0])
}

/// Presses and releases every button that navigates, and the two that reach the
/// shell in every state, on a controller of another device.
fn press_everything(rig: &Rig, controller: u32) -> anyhow::Result<()> {
    for event in ["ui_up", "ui_accept", "ui_back", "ui_quick", "ui_guide"] {
        rig.plumber.emit_intercepted(controller, event, 1.0)?;
        rig.plumber.emit_intercepted(controller, event, 0.0)?;
    }
    Ok(())
}

/// The actions the shell was told, with the controllers they came from.
fn actions(shell: &Client) -> Vec<(ShellEvent, Option<u32>)> {
    let events = shell.state.shell_events.iter();
    events
        .filter(|event| matches!(event, ShellEvent::Action { .. }))
        .cloned()
        .zip(shell.state.action_sources.iter().copied())
        .collect()
}

#[test]
fn controllers_of_other_devices_are_told_apart_and_have_their_places() -> anyhow::Result<()> {
    let mut rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    assert_eq!(rig.plumber.add_named_device(GUEST)?, 1);
    wait_players(&mut shell, &[(0, 1), (1, 2)])?;
    assert_eq!(rig.plumber.add_named_device(REMOTE)?, 2);
    wait_players(&mut shell, &[(2, 1), (0, 2), (1, 3)])?;
    for (id, connection) in [
        (0, ConnectionType::Unknown),
        (1, ConnectionType::Guest),
        (2, ConnectionType::Remote),
    ] {
        let told = controller(id, ControllerEvent::Connection(connection));
        assert!(shell.state.shell_events.contains(&told), "{told:?}");
    }
    rig.plug()?;
    wait_players(&mut shell, &[(2, 1), (0, 2), (3, 3), (1, 4)])?;
    rig.plumber.wait_order(&[2, 0, 3, 1])
}

#[test]
fn controllers_of_other_devices_never_use_the_shell() -> anyhow::Result<()> {
    let mut rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    let guest = rig.plumber.add_named_device(GUEST)?;
    let remote = rig.plumber.add_named_device(REMOTE)?;
    for controller in [0, guest, remote] {
        rig.plumber.wait_mode(controller, SHELL_MODE)?;
    }
    press_everything(&rig, guest)?;
    press_everything(&rig, remote)?;
    bridge_round_trip(&rig, &mut shell, 0)?;

    // Nor what is over a game.
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    rig.plumber.wait_mode(remote, GAME_MODE)?;
    let _overlay = show_overlay(&mut shell)?;
    for controller in [0, guest, remote] {
        rig.plumber.wait_mode(controller, SHELL_MODE)?;
    }
    press_everything(&rig, guest)?;
    press_everything(&rig, remote)?;
    bridge_round_trip(&rig, &mut shell, 0)?;

    let accept = |pressed| (action(Action::Accept, pressed), Some(0));
    assert_eq!(
        actions(&shell),
        [accept(true), accept(false), accept(true), accept(false)]
    );
    Ok(())
}

#[test]
fn home_of_a_remote_controller_only_leaves_the_game() -> anyhow::Result<()> {
    let mut rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    let guest = rig.plumber.add_named_device(GUEST)?;
    let remote = rig.plumber.add_named_device(REMOTE)?;
    let mut game = connect_game(&mut shell, "game-a")?;
    game.client.show(WindowSpec::opaque(GAME_A))?;
    foreground_game(&mut shell, "game-a")?;
    for controller in [guest, remote] {
        rig.plumber.wait_mode(controller, GAME_MODE)?;
        rig.plumber.emit_intercepted(controller, "ui_quick", 1.0)?;
        rig.plumber.emit_intercepted(controller, "ui_quick", 0.0)?;
    }
    rig.plumber.emit_intercepted(guest, "ui_guide", 1.0)?;

    // It is held, and the shell already has its release: no quick access.
    rig.plumber.emit_intercepted(remote, "ui_guide", 1.0)?;
    let home = [true, false].map(|pressed| (action(Action::Guide, pressed), Some(2)));
    shell.wait_for("HOME of the remote controller", |state| {
        state.action_sources.len() >= 2
    })?;
    assert_eq!(actions(&shell), home);
    // Its game goes on if the shell stays where it is.
    rig.plumber.wait_mode(remote, GAME_MODE)?;
    rig.plumber.emit(remote, "ui_guide", 0.0)?;

    return_home(&mut shell, "game-a")?;
    rig.plumber.wait_mode(remote, SHELL_MODE)?;
    rig.plumber.wait_mode(0, SHELL_MODE)?;
    press_everything(&rig, remote)?;
    bridge_round_trip(&rig, &mut shell, 0)?;
    assert_eq!(actions(&shell)[..2], home);
    assert_eq!(actions(&shell).len(), 4);
    let active = |id| controller(id, ControllerEvent::Active);
    assert!(shell.state.shell_events.contains(&active(0)));
    assert!(!shell.state.shell_events.contains(&active(2)));
    Ok(())
}

#[test]
fn the_raw_input_of_a_remote_controller_is_refused() -> anyhow::Result<()> {
    let mut rig = Rig::start(1)?;
    let mut shell = rig.shell()?;
    rig.plumber.add_named_device(REMOTE)?;
    wait_players(&mut shell, &[(1, 1), (0, 2)])?;
    shell.start_input(1)?;
    shell.wait_for("the stream to end", |state| {
        state.input_events == [InputEvent::Ended]
    })
}
