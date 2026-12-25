//! Gamepads of the kernel's `uinput`, on files that the service manager opened
//! (`linux/uinput.h`).
//!
//! A file makes one device at a time, and another after it. The device that
//! this module declares has the buttons and the axes of a gamepad and nothing
//! else: the kernel drops any event of another code.
#![allow(unsafe_code)]

use std::ffi::c_char;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::Duration;

use evdev::{AbsoluteAxisCode, EventType, FFEffectCode, InputEvent, KeyCode, UInputCode};
use hearth_remote_pad::{Button, Kind, Labels, State, Vibration};
use libc::{
    input_absinfo, input_event, input_id, uinput_abs_setup, uinput_ff_erase, uinput_ff_upload,
    uinput_setup,
};
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::io::Errno;
use rustix::ioctl::{Getter, IntegerSetter, NoArg, Opcode, Setter, Updater, ioctl, opcode};

use crate::motors::{Demand, EFFECTS, Effect};
use crate::server::Gamepad;

const GROUP: u8 = b'U';
const UI_DEV_CREATE: Opcode = opcode::none(GROUP, 1);
const UI_DEV_DESTROY: Opcode = opcode::none(GROUP, 2);
const UI_DEV_SETUP: Opcode = opcode::write::<uinput_setup>(GROUP, 3);
const UI_ABS_SETUP: Opcode = opcode::write::<uinput_abs_setup>(GROUP, 4);
const UI_GET_SYSNAME: Opcode = opcode::read::<Sysname>(GROUP, 44);
const UI_SET_EVBIT: Opcode = opcode::write::<i32>(GROUP, 100);
const UI_SET_KEYBIT: Opcode = opcode::write::<i32>(GROUP, 101);
const UI_SET_FFBIT: Opcode = opcode::write::<i32>(GROUP, 107);
const UI_BEGIN_FF_UPLOAD: Opcode = opcode::read_write::<uinput_ff_upload>(GROUP, 200);
const UI_END_FF_UPLOAD: Opcode = opcode::write::<uinput_ff_upload>(GROUP, 201);
const UI_BEGIN_FF_ERASE: Opcode = opcode::read_write::<uinput_ff_erase>(GROUP, 202);
const UI_END_FF_ERASE: Opcode = opcode::write::<uinput_ff_erase>(GROUP, 203);

/// Room for `input<number>`.
type Sysname = [u8; 32];

/// The bus of devices that are on none, which goes with no vendor.
const BUS_VIRTUAL: u16 = 0x06;

/// The buttons, but for HOME and for the D-pad, which is two axes.
const BUTTONS: [(Button, KeyCode); 10] = [
    (Button::South, KeyCode::BTN_SOUTH),
    (Button::East, KeyCode::BTN_EAST),
    (Button::North, KeyCode::BTN_NORTH),
    (Button::West, KeyCode::BTN_WEST),
    (Button::LeftShoulder, KeyCode::BTN_TL),
    (Button::RightShoulder, KeyCode::BTN_TR),
    (Button::Select, KeyCode::BTN_SELECT),
    (Button::Start, KeyCode::BTN_START),
    (Button::LeftStick, KeyCode::BTN_THUMBL),
    (Button::RightStick, KeyCode::BTN_THUMBR),
];

/// The most events a read takes at once.
const READ_MAX: usize = 16;

/// The name of the gamepads of `kind`. InputPlumber takes a device that a
/// program made only under one of these names, and tells the compositor whose
/// it is by the configuration that names it.
fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Remote => "Hearth remote controller",
        Kind::Guest => "Hearth guest controller",
    }
}

/// The product that stands for the labels in the image's hwdb.
fn product(labels: Labels) -> u16 {
    match labels {
        Labels::Position => 0,
        Labels::Xbox => 1,
        Labels::PlayStation => 2,
        Labels::Nintendo => 3,
    }
}

/// A file of `/dev/uinput`, with a gamepad or not.
pub struct Uinput {
    file: OwnedFd,
}

impl Uinput {
    /// Takes an open file of `/dev/uinput`.
    pub fn new(file: OwnedFd) -> io::Result<Self> {
        fcntl_setfl(&file, fcntl_getfl(&file)? | OFlags::NONBLOCK)?;
        Ok(Self { file })
    }

    fn command<const COMMAND: Opcode>(&self) -> io::Result<()> {
        // SAFETY: only `UI_DEV_CREATE` and `UI_DEV_DESTROY` come here, which take no
        // argument.
        Ok(unsafe { ioctl(&self.file, NoArg::<COMMAND>::new()) }?)
    }

    fn declare<const BIT: Opcode>(&self, code: u16) -> io::Result<()> {
        // SAFETY: only `UI_SET_*BIT` come here, which take an integer by value.
        Ok(unsafe { ioctl(&self.file, IntegerSetter::<BIT>::new_usize(code.into())) }?)
    }

    fn declare_axis(&self, axis: AbsoluteAxisCode, minimum: i32, maximum: i32) -> io::Result<()> {
        let setup = uinput_abs_setup {
            code: axis.0,
            absinfo: input_absinfo {
                value: 0,
                minimum,
                maximum,
                fuzz: 0,
                flat: 0,
                resolution: 0,
            },
        };
        // SAFETY: `UI_ABS_SETUP` reads a `uinput_abs_setup`.
        Ok(unsafe { ioctl(&self.file, Setter::<UI_ABS_SETUP, _>::new(setup)) }?)
    }

    fn setup(&self, kind: Kind, labels: Labels) -> io::Result<()> {
        let mut setup = uinput_setup {
            id: input_id {
                bustype: BUS_VIRTUAL,
                vendor: 0,
                product: product(labels),
                version: 0,
            },
            name: [0; libc::UINPUT_MAX_NAME_SIZE],
            ff_effects_max: EFFECTS as u32,
        };
        for (to, from) in setup.name.iter_mut().zip(name(kind).bytes()) {
            *to = from as c_char;
        }
        // SAFETY: `UI_DEV_SETUP` reads a `uinput_setup`.
        Ok(unsafe { ioctl(&self.file, Setter::<UI_DEV_SETUP, _>::new(setup)) }?)
    }

    /// The number of the device in `input<number>`.
    fn number(&self) -> io::Result<u32> {
        // SAFETY: `UI_GET_SYSNAME` writes a string with its end into the size it is
        // given, that of `Sysname`.
        let name: Sysname = unsafe { ioctl(&self.file, Getter::<UI_GET_SYSNAME, Sysname>::new()) }?;
        name.split(|&byte| byte == 0)
            .next()
            .and_then(|name| std::str::from_utf8(name).ok())
            .and_then(|name| name.strip_prefix("input"))
            .and_then(|number| number.parse().ok())
            .ok_or_else(|| io::Error::other("the kernel gave the gamepad an unknown name"))
    }

    /// Takes the events that are there.
    fn events(&self) -> io::Result<Vec<input_event>> {
        const SIZE: usize = size_of::<input_event>();
        let mut bytes = [0; SIZE * READ_MAX];
        let length = match rustix::io::read(&self.file, &mut bytes[..]) {
            Ok(length) => length,
            Err(Errno::AGAIN | Errno::INTR) => return Ok(Vec::new()),
            Err(errno) => return Err(errno.into()),
        };
        Ok(bytes[..length]
            .chunks_exact(SIZE)
            // SAFETY: the bytes are as many as those of an `input_event`, which has no
            // invalid value.
            .map(|bytes| unsafe { bytes.as_ptr().cast::<input_event>().read_unaligned() })
            .collect())
    }

    /// Takes the effect that the request `id` uploads, and answers it. None is
    /// kept of another type, nor when nobody waits for an answer any more: the
    /// reader gave up, or it was one of the gamepad before, whose events the file
    /// still had.
    fn uploaded(&self, id: u32) -> io::Result<Option<Demand>> {
        // SAFETY: a `uinput_ff_upload` is integers, for which zero is a value.
        let mut upload: uinput_ff_upload = unsafe { std::mem::zeroed() };
        upload.request_id = id;
        // SAFETY: `UI_BEGIN_FF_UPLOAD` reads and writes a `uinput_ff_upload`.
        unsafe {
            ioctl(
                &self.file,
                Updater::<UI_BEGIN_FF_UPLOAD, _>::new(&mut upload),
            )
        }?;
        let demand = rumble(&upload.effect);
        upload.retval = if demand.is_some() { 0 } else { -libc::EINVAL };
        // SAFETY: `UI_END_FF_UPLOAD` reads a `uinput_ff_upload`.
        unsafe { ioctl(&self.file, Setter::<UI_END_FF_UPLOAD, _>::new(upload)) }?;
        Ok(demand)
    }

    /// Takes the effect that the request `id` erases, and answers it, like
    /// [`Uinput::uploaded`].
    fn erased(&self, id: u32) -> io::Result<Option<Demand>> {
        let mut erase = uinput_ff_erase {
            request_id: id,
            retval: 0,
            effect_id: 0,
        };
        // SAFETY: `UI_BEGIN_FF_ERASE` reads and writes a `uinput_ff_erase`.
        let begun = unsafe { ioctl(&self.file, Updater::<UI_BEGIN_FF_ERASE, _>::new(&mut erase)) };
        if begun == Err(Errno::INVAL) {
            return Ok(None);
        }
        begun?;
        let effect = erase.effect_id;
        // SAFETY: `UI_END_FF_ERASE` reads a `uinput_ff_erase`.
        unsafe { ioctl(&self.file, Setter::<UI_END_FF_ERASE, _>::new(erase)) }?;
        Ok(Some(Demand::Erase(effect as usize)))
    }
}

/// The upload of a rumble, or none for an effect of another type.
fn rumble(effect: &libc::ff_effect) -> Option<Demand> {
    if effect.type_ != FFEffectCode::FF_RUMBLE.0 {
        return None;
    }
    // The union starts with the two magnitudes of a rumble, 16 bits each.
    let [s0, s1, w0, w1, ..] = effect.u[0].to_ne_bytes();
    let milliseconds = |value: u16| Duration::from_millis(value.into());
    Some(Demand::Upload(
        usize::try_from(effect.id).ok()?,
        Effect {
            vibration: Vibration {
                strong: u16::from_ne_bytes([s0, s1]),
                weak: u16::from_ne_bytes([w0, w1]),
            },
            delay: milliseconds(effect.replay.delay),
            length: (effect.replay.length > 0).then(|| milliseconds(effect.replay.length)),
        },
    ))
}

/// The events that put a gamepad in `state`: those that change nothing go no
/// further than the kernel.
fn events_of(state: &State) -> Vec<input_event> {
    let direction = |negative, positive| {
        i32::from(state.buttons.contains(positive)) - i32::from(state.buttons.contains(negative))
    };
    let stick = |value: i16| i32::from(value.max(-i16::MAX));
    let axes = [
        (AbsoluteAxisCode::ABS_X, stick(state.left_x)),
        (AbsoluteAxisCode::ABS_Y, stick(state.left_y)),
        (AbsoluteAxisCode::ABS_RX, stick(state.right_x)),
        (AbsoluteAxisCode::ABS_RY, stick(state.right_y)),
        (AbsoluteAxisCode::ABS_Z, state.left_trigger.into()),
        (AbsoluteAxisCode::ABS_RZ, state.right_trigger.into()),
        (
            AbsoluteAxisCode::ABS_HAT0X,
            direction(Button::Left, Button::Right),
        ),
        (
            AbsoluteAxisCode::ABS_HAT0Y,
            direction(Button::Up, Button::Down),
        ),
    ];
    BUTTONS
        .iter()
        .chain(&[(Button::Home, KeyCode::BTN_MODE)])
        .map(|&(button, code)| (EventType::KEY, code.0, state.buttons.contains(button).into()))
        .chain(axes.map(|(axis, value)| (EventType::ABSOLUTE, axis.0, value)))
        // The end of a report.
        .chain([(EventType::SYNCHRONIZATION, 0, 0)])
        .map(|(type_, code, value)| *InputEvent::new(type_.0, code, value).as_ref())
        .collect()
}

impl AsFd for Uinput {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

impl Gamepad for Uinput {
    fn create(&mut self, kind: Kind, labels: Labels) -> io::Result<u32> {
        for type_ in [
            EventType::KEY,
            EventType::ABSOLUTE,
            EventType::FORCEFEEDBACK,
        ] {
            self.declare::<UI_SET_EVBIT>(type_.0)?;
        }
        for (_, code) in BUTTONS {
            self.declare::<UI_SET_KEYBIT>(code.0)?;
        }
        if kind == Kind::Remote {
            self.declare::<UI_SET_KEYBIT>(KeyCode::BTN_MODE.0)?;
        }
        self.declare::<UI_SET_FFBIT>(FFEffectCode::FF_RUMBLE.0)?;
        for stick in [
            AbsoluteAxisCode::ABS_X,
            AbsoluteAxisCode::ABS_Y,
            AbsoluteAxisCode::ABS_RX,
            AbsoluteAxisCode::ABS_RY,
        ] {
            self.declare_axis(stick, -i32::from(i16::MAX), i16::MAX.into())?;
        }
        for trigger in [AbsoluteAxisCode::ABS_Z, AbsoluteAxisCode::ABS_RZ] {
            self.declare_axis(trigger, 0, u8::MAX.into())?;
        }
        for hat in [AbsoluteAxisCode::ABS_HAT0X, AbsoluteAxisCode::ABS_HAT0Y] {
            self.declare_axis(hat, -1, 1)?;
        }
        self.setup(kind, labels)?;
        self.command::<UI_DEV_CREATE>()?;
        self.number()
    }

    fn set_state(&mut self, state: &State) -> io::Result<()> {
        let events = events_of(state);
        // SAFETY: the bytes are those of `events`, which has no padding: a time of two
        // longs, then two 16-bit integers and one of 32.
        let bytes = unsafe {
            std::slice::from_raw_parts(events.as_ptr().cast::<u8>(), size_of_val(&events[..]))
        };
        rustix::io::write(&self.file, bytes)?;
        Ok(())
    }

    fn demands(&mut self) -> io::Result<Vec<Demand>> {
        let mut demands = Vec::new();
        for event in self.events()? {
            let code = event.code;
            match EventType(event.type_) {
                EventType::UINPUT if code == UInputCode::UI_FF_UPLOAD.0 => {
                    demands.extend(self.uploaded(event.value.cast_unsigned())?);
                }
                EventType::UINPUT if code == UInputCode::UI_FF_ERASE.0 => {
                    demands.extend(self.erased(event.value.cast_unsigned())?);
                }
                EventType::FORCEFEEDBACK if usize::from(code) < EFFECTS => {
                    let times = u32::try_from(event.value).unwrap_or(0);
                    demands.push(Demand::Play(code.into(), times));
                }
                _ => {}
            }
        }
        Ok(demands)
    }

    fn destroy(&mut self) -> io::Result<()> {
        self.command::<UI_DEV_DESTROY>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of the image.
    macro_rules! image {
        ($path:literal) => {
            include_str!(concat!("../../../../../image/", $path))
        };
    }

    #[test]
    fn the_image_knows_the_gamepads_by_their_names_and_products() {
        let patch = image!(
            "inputplumber/patches/0013-feat-manager-take-the-controllers-of-other-devices.patch"
        );
        let rules = image!("mkosi.extra/usr/lib/udev/rules.d/72-hearth-controllers.rules");
        for (kind, configuration) in [
            (
                Kind::Remote,
                image!("mkosi.extra/usr/share/inputplumber/devices/40-hearth-remote.yaml"),
            ),
            (
                Kind::Guest,
                image!("mkosi.extra/usr/share/inputplumber/devices/40-hearth-guest.yaml"),
            ),
        ] {
            let name = name(kind);
            assert!(patch.contains(&format!("+    \"{name}\",\n")), "{name}");
            assert!(rules.contains(name), "{name}");
            assert!(configuration.contains(&format!("      name: {name}\n")));
        }
        let labels = image!("mkosi.extra/usr/lib/udev/hwdb.d/70-hearth-button-labels.hwdb");
        for (known, value) in [
            (Labels::Xbox, "xbox"),
            (Labels::PlayStation, "playstation"),
            (Labels::Nintendo, "nintendo"),
        ] {
            let entry = format!(
                "input:b{BUS_VIRTUAL:04X}v0000p{:04X}*\n HEARTH_BUTTON_LABELS={value}\n",
                product(known)
            );
            assert!(labels.contains(&entry), "{entry}");
        }
    }
}
