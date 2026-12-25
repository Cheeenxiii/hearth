//! The program, with the socket and the files that its units give it, in front
//! of the kernel's `uinput`. Needs /dev/uinput and the devices it makes, as
//! root: `cargo test --package hearth-remote-pad --test uinput -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, bail, ensure};
use evdev::{
    Device, EventSummary, FFEffectCode, FFEffectData, FFEffectKind, FFReplay, FFTrigger, KeyCode,
};
use hearth_remote_pad::{Button, Controller, Error, Kind, Labels, State, Vibration};
use rustix::net::{
    AddressFamily, SocketAddrUnix, SocketFlags, SocketType, bind, listen, socket_with,
};

const TIMEOUT: Duration = Duration::from_secs(10);
const GAMEPADS: usize = 2;

/// The program, as systemd starts it.
struct Program {
    child: Child,
    directory: tempfile::TempDir,
}

impl Program {
    fn start() -> anyhow::Result<Self> {
        let directory = tempfile::tempdir()?;
        let listener = socket_with(
            AddressFamily::UNIX,
            SocketType::SEQPACKET,
            SocketFlags::CLOEXEC,
            None,
        )?;
        bind(
            &listener,
            &SocketAddrUnix::new(directory.path().join("socket"))?,
        )?;
        listen(&listener, 8)?;
        // The shell gives the program its descriptors, from the third on, and its
        // own number, as the service manager does.
        let mut script = String::from("export LISTEN_PID=$$; exec \"$0\" 3<&0 </dev/null");
        for gamepad in 0..GAMEPADS {
            script += &format!(" {}<>/dev/uinput", 4 + gamepad);
        }
        let child = Command::new("sh")
            .args(["-c", &script, env!("CARGO_BIN_EXE_hearth-remote-pad")])
            .env("LISTEN_FDS", (1 + GAMEPADS).to_string())
            .env(
                "LISTEN_FDNAMES",
                format!("socket{}", ":uinput".repeat(GAMEPADS)),
            )
            .stdin(Stdio::from(listener))
            .spawn()?;
        Ok(Self { child, directory })
    }

    fn connect(&self, kind: Kind, labels: Labels) -> Result<Controller, Error> {
        Controller::connect_to(&self.directory.path().join("socket"), kind, labels)
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn wait_for<T>(
    what: &str,
    mut ask: impl FnMut() -> anyhow::Result<Option<T>>,
) -> anyhow::Result<T> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(found) = ask()? {
            return Ok(found);
        }
        ensure!(Instant::now() < deadline, "{what} did not come");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Opens the `event` node of a device in sysfs, once it has one.
fn open_node(device: &Path) -> anyhow::Result<Device> {
    let node: PathBuf = wait_for("the node of the gamepad", || {
        for entry in device.read_dir()? {
            let name = entry?.file_name();
            let node = Path::new("/dev/input").join(&name);
            if name.to_string_lossy().starts_with("event") && node.exists() {
                return Ok(Some(node));
            }
        }
        Ok(None)
    })?;
    let device = Device::open(node)?;
    device.set_nonblocking(true)?;
    Ok(device)
}

/// The changes of the next report of `gamepad`.
fn next_report(gamepad: &mut Device) -> anyhow::Result<Vec<(String, i32)>> {
    let mut changes = Vec::new();
    wait_for("a report", || {
        let events = match gamepad.fetch_events() {
            Ok(events) => events,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut ended = false;
        for event in events {
            match event.destructure() {
                EventSummary::Key(_, key, value) => changes.push((format!("{key:?}"), value)),
                EventSummary::AbsoluteAxis(_, axis, value) => {
                    changes.push((format!("{axis:?}"), value));
                }
                EventSummary::Synchronization(..) => ended = true,
                _ => bail!("an event of another type: {event:?}"),
            }
        }
        Ok(ended.then_some(()))
    })?;
    Ok(changes)
}

fn next_vibration(controller: &Controller) -> anyhow::Result<Vibration> {
    wait_for("a vibration", || Ok(controller.vibration()?))
}

fn effect(kind: FFEffectKind, length: u16) -> FFEffectData {
    FFEffectData {
        direction: 0,
        trigger: FFTrigger {
            button: 0,
            interval: 0,
        },
        replay: FFReplay { length, delay: 0 },
        kind,
    }
}

#[test]
#[ignore = "needs /dev/uinput"]
fn a_controller_of_another_device_is_a_gamepad_until_it_leaves() -> anyhow::Result<()> {
    let program = Program::start()?;
    let remote = program.connect(Kind::Remote, Labels::PlayStation)?;
    let mut gamepad = open_node(remote.device())?;
    assert_eq!(gamepad.name(), Some("Hearth remote controller"));
    let id = gamepad.input_id();
    assert_eq!((id.bus_type().0, id.vendor(), id.product()), (6, 0, 2));
    let keys = gamepad.supported_keys().context("it has no buttons")?;
    assert_eq!(keys.iter().count(), 11);
    assert!(keys.contains(KeyCode::BTN_MODE));
    assert!(gamepad.supported_relative_axes().is_none());

    remote.set_state(State {
        buttons: [Button::North, Button::Up, Button::Home]
            .into_iter()
            .collect(),
        left_x: i16::MIN,
        right_trigger: 200,
        ..State::default()
    })?;
    // The program puts what follows at once in a report of its own.
    remote.set_state(State::default())?;
    let changed = [
        ("BTN_NORTH", 1),
        ("BTN_MODE", 1),
        ("ABS_X", -32767),
        ("ABS_RZ", 200),
        ("ABS_HAT0Y", -1),
    ]
    .map(|(control, value)| (control.to_owned(), value));
    let released = changed.clone().map(|(control, _)| (control, 0));
    let mut heard = next_report(&mut gamepad)?;
    if heard.len() == changed.len() {
        heard.extend(next_report(&mut gamepad)?);
    }
    assert_eq!(heard, [changed, released].concat());

    // A guest has no HOME, whatever it sends.
    let guest = program.connect(Kind::Guest, Labels::Position)?;
    let mut guests = open_node(guest.device())?;
    assert_eq!(guests.name(), Some("Hearth guest controller"));
    assert_ne!(guest.device(), remote.device());
    guest.set_state(State {
        buttons: [Button::Home].into_iter().collect(),
        ..State::default()
    })?;
    guest.set_state(State {
        buttons: [Button::South].into_iter().collect(),
        ..State::default()
    })?;
    assert_eq!(next_report(&mut guests)?, [("BTN_SOUTH".to_owned(), 1)]);

    // There is none left, until one leaves.
    assert!(matches!(
        program.connect(Kind::Guest, Labels::Xbox),
        Err(Error::Refused)
    ));
    let left = remote.device().to_owned();
    drop(remote);
    wait_for("the end of the gamepad", || {
        Ok((!left.exists()).then_some(()))
    })?;
    assert!(
        gamepad
            .fetch_events()
            .is_err_and(|error| error.raw_os_error() == Some(libc::ENODEV))
    );
    let another = program.connect(Kind::Guest, Labels::Nintendo)?;
    assert_eq!(open_node(another.device())?.input_id().product(), 3);

    Ok(())
}

#[test]
#[ignore = "needs /dev/uinput"]
fn vibration_goes_back_to_the_other_device() -> anyhow::Result<()> {
    let program = Program::start()?;
    let controller = program.connect(Kind::Remote, Labels::Xbox)?;
    let mut gamepad = open_node(controller.device())?;
    assert_eq!(gamepad.max_ff_effects(), 16);
    assert!(
        gamepad
            .supported_ff()
            .is_some_and(|effects| effects.contains(FFEffectCode::FF_RUMBLE))
    );
    let rumble = |strong_magnitude, weak_magnitude| FFEffectKind::Rumble {
        strong_magnitude,
        weak_magnitude,
    };
    let still = Vibration::default();

    // One that ends by itself.
    let mut short = gamepad.upload_ff_effect(effect(rumble(0x8000, 0x0100), 200))?;
    let started = Instant::now();
    short.play(1)?;
    let vibration = next_vibration(&controller)?;
    assert_eq!((vibration.strong, vibration.weak), (0x8000, 0x0100));
    assert_eq!(next_vibration(&controller)?, still);
    let lasted = started.elapsed();
    assert!(lasted >= Duration::from_millis(200), "{lasted:?}");

    // One that is changed while it plays, then stopped.
    let mut long = gamepad.upload_ff_effect(effect(rumble(1, 2), 0))?;
    long.play(1)?;
    assert_eq!(next_vibration(&controller)?.weak, 2);
    long.update(effect(rumble(3, 4), 0))?;
    assert_eq!(next_vibration(&controller)?.weak, 4);
    long.stop()?;
    assert_eq!(next_vibration(&controller)?, still);

    // One whose reader closes the gamepad.
    long.play(1)?;
    assert_eq!(next_vibration(&controller)?.weak, 4);
    drop((short, long, gamepad));
    assert_eq!(next_vibration(&controller)?, still);
    Ok(())
}

#[test]
#[ignore = "needs /dev/uinput"]
fn the_end_of_the_program_takes_the_gamepads() -> anyhow::Result<()> {
    let program = Program::start()?;
    let controller = program.connect(Kind::Guest, Labels::Position)?;
    let device = controller.device().to_owned();
    assert!(device.exists());
    drop(program);
    wait_for("the end of the gamepad", || {
        Ok((!device.exists()).then_some(()))
    })?;
    assert!(matches!(
        controller.set_state(State::default()),
        Err(Error::Closed)
    ));
    Ok(())
}
