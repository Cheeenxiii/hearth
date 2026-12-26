//! The keyboards the shell is told of, and the built-in ones that it turns off
//! while the machine is folded (ADR 0058).

use crate::client::{Action, Client, KeyboardEvent, Posture, ShellEvent, SystemKey, WindowSpec};
use crate::harness::Compositor;
use crate::scenario::{GAME_A, connect_game, foreground_game, show_home, start_shell};

const OUTPUT: &str = "HDMI-A-1:1280x720";

// The keys, in the kernel's `input-event-codes.h`.
const KEY_A: u32 = 30;
const KEY_B: u32 = 48;
const KEY_VOLUMEDOWN: u32 = 114;
const KEY_LEFTMETA: u32 = 125;
const KEY_BRIGHTNESSUP: u32 = 225;

fn keyboard(id: u32, syspath: &str, built_in: bool) -> ShellEvent {
    ShellEvent::Keyboard {
        id,
        syspath: syspath.into(),
        built_in,
    }
}

/// A machine with a keyboard of its own, `own`, whose media keys are the device
/// `media`, one plugged in, `other`, and a hinge, `lid`: a shell, and a game
/// that has the focus.
struct Convertible {
    compositor: Compositor,
    shell: Client,
    game: Client,
}

impl Convertible {
    fn start() -> anyhow::Result<Convertible> {
        let compositor = Compositor::start(&[OUTPUT])?;
        for command in [
            "keyboard own /sys/devices/own built-in",
            "keyboard media /sys/devices/own part",
            "keyboard other /sys/devices/other",
            "hinge lid",
        ] {
            compositor.control_ok(command)?;
        }
        let mut shell = start_shell(&compositor)?;
        assert_eq!(
            told(&mut shell)?,
            [
                keyboard(0, "/sys/devices/own", true),
                keyboard(2, "/sys/devices/other", false),
                ShellEvent::Posture(Posture::Open),
            ]
        );
        show_home(&mut shell)?;
        let mut game = connect_game(&mut shell, "game-a")?.client;
        game.show(WindowSpec::opaque(GAME_A))?;
        foreground_game(&mut shell, "game-a")?;
        game.bind_keyboard()?;
        Ok(Convertible {
            compositor,
            shell,
            game,
        })
    }

    /// Runs `keys`, each a key code, `down` or `up`, and its device; returns
    /// those that the game got.
    fn type_keys(&mut self, keys: &[(u32, &str, &str)]) -> anyhow::Result<Vec<(u32, bool)>> {
        for (key, action, device) in keys {
            self.compositor
                .control_ok(&format!("key {key} {action} {device}"))?;
        }
        self.game.roundtrip()?;
        let events = std::mem::take(&mut self.game.state.keyboard_events);
        Ok(events
            .into_iter()
            .filter_map(|event| match event {
                KeyboardEvent::Key { key, pressed } => Some((key, pressed)),
                _ => None,
            })
            .collect())
    }

    /// The system keys and the actions that the shell got since the last call.
    fn shell_input(&mut self) -> anyhow::Result<Vec<ShellEvent>> {
        self.shell.roundtrip()?;
        let events = std::mem::take(&mut self.shell.state.shell_events);
        Ok(events
            .into_iter()
            .filter(|event| {
                matches!(
                    event,
                    ShellEvent::SystemKey { .. } | ShellEvent::Action { .. }
                )
            })
            .collect())
    }
}

/// What the shell was told of the keyboards and of the posture since the last
/// call.
fn told(shell: &mut Client) -> anyhow::Result<Vec<ShellEvent>> {
    shell.roundtrip()?;
    let events = std::mem::take(&mut shell.state.shell_events);
    Ok(events
        .into_iter()
        .filter(|event| {
            matches!(
                event,
                ShellEvent::Keyboard { .. }
                    | ShellEvent::KeyboardRemoved { .. }
                    | ShellEvent::Posture(_)
            )
        })
        .collect())
}

const fn system_key(key: SystemKey, pressed: bool) -> ShellEvent {
    ShellEvent::SystemKey { key, pressed }
}

#[test]
fn the_shell_is_told_of_the_keyboards_as_they_come_and_go() -> anyhow::Result<()> {
    let mut machine = Convertible::start()?;
    let Convertible {
        compositor, shell, ..
    } = &mut machine;
    compositor.control_ok("keyboard third /sys/devices/third")?;
    compositor.control_ok("no-keyboard own")?;
    compositor.control_ok("no-keyboard media")?;
    compositor.control_ok("no-keyboard unknown")?;
    assert_eq!(
        told(shell)?,
        [
            keyboard(3, "/sys/devices/third", false),
            ShellEvent::KeyboardRemoved { id: 0 },
        ]
    );
    Ok(())
}

#[test]
fn the_shell_is_told_whether_the_machine_is_folded() -> anyhow::Result<()> {
    let mut machine = Convertible::start()?;
    for (command, posture) in [
        ("hinge lid folded", Posture::Folded),
        ("hinge lid open", Posture::Open),
        ("no-hinge lid", Posture::Unknown),
    ] {
        machine.compositor.control_ok(command)?;
        machine.compositor.control_ok(command)?;
        assert_eq!(told(&mut machine.shell)?, [ShellEvent::Posture(posture)]);
    }
    Ok(())
}

#[test]
fn a_built_in_keyboard_that_is_off_types_nothing() -> anyhow::Result<()> {
    let mut machine = Convertible::start()?;
    let held = machine.type_keys(&[(KEY_A, "down", "own")])?;
    assert_eq!(held, [(KEY_A, true)]);
    machine.shell.turn_off_built_in_keyboards(true)?;
    let released = machine.type_keys(&[])?;
    assert_eq!(released, [(KEY_A, false)], "the key held is released");

    let typed = machine.type_keys(&[
        (KEY_A, "up", "own"),
        (KEY_A, "down", "own"),
        (KEY_A, "up", "own"),
        (KEY_B, "down", "own"),
        (KEY_B, "down", "other"),
        (KEY_B, "up", "other"),
    ])?;
    assert_eq!(typed, [(KEY_B, true), (KEY_B, false)], "only the other's");

    machine.shell.turn_off_built_in_keyboards(false)?;
    let typed = machine.type_keys(&[(KEY_B, "up", "own"), (KEY_A, "down", "own")])?;
    assert_eq!(typed, [(KEY_A, true)], "not the end of a press it missed");
    assert_eq!(told(&mut machine.shell)?, [], "it is there all along");
    Ok(())
}

#[test]
fn a_built_in_keyboard_that_connects_while_they_are_off_is_off() -> anyhow::Result<()> {
    let mut machine = Convertible::start()?;
    machine.shell.turn_off_built_in_keyboards(true)?;
    machine.compositor.control_ok("no-keyboard own")?;
    machine
        .compositor
        .control_ok("keyboard again /sys/devices/own built-in")?;
    assert_eq!(machine.type_keys(&[(KEY_A, "down", "again")])?, []);
    Ok(())
}

#[test]
fn of_a_keyboard_that_is_off_only_the_side_buttons_act() -> anyhow::Result<()> {
    let mut machine = Convertible::start()?;
    let guide = |pressed| ShellEvent::Action {
        action: Action::Guide,
        pressed,
    };
    let volume = |pressed| system_key(SystemKey::VolumeDown, pressed);
    let brightness = |pressed| system_key(SystemKey::BrightnessUp, pressed);
    machine.type_keys(&[
        (KEY_LEFTMETA, "down", "own"),
        (KEY_BRIGHTNESSUP, "down", "media"),
        (KEY_VOLUMEDOWN, "down", "own"),
    ])?;
    assert_eq!(
        machine.shell_input()?,
        [guide(true), brightness(true), volume(true)]
    );
    machine.shell.turn_off_built_in_keyboards(true)?;
    assert_eq!(machine.shell_input()?, [guide(false), brightness(false)]);

    machine.type_keys(&[
        (KEY_LEFTMETA, "up", "own"),
        (KEY_BRIGHTNESSUP, "up", "media"),
        (KEY_VOLUMEDOWN, "up", "own"),
        (KEY_LEFTMETA, "down", "own"),
        (KEY_BRIGHTNESSUP, "down", "media"),
        (KEY_VOLUMEDOWN, "down", "media"),
    ])?;
    assert_eq!(machine.shell_input()?, [volume(false), volume(true)]);
    Ok(())
}

#[test]
fn the_built_in_keyboards_come_back_when_the_shell_goes() -> anyhow::Result<()> {
    let mut machine = Convertible::start()?;
    machine.shell.turn_off_built_in_keyboards(true)?;
    assert_eq!(machine.type_keys(&[(KEY_A, "down", "own")])?, []);
    drop(machine.shell);
    machine.compositor.wait_log("shell gone")?;
    machine.shell = start_shell(&machine.compositor)?;
    let typed = machine.type_keys(&[(KEY_A, "down", "own")])?;
    assert_eq!(typed, [(KEY_A, true)]);
    Ok(())
}
