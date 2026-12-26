//! What the two ends tell each other beside the picture and the sound, as
//! `protocols/remote-play.md` writes it. Every message is read whole or refused.

use crate::{Error, Result};

/// The version of the messages, which both ends name when a channel opens.
pub const PROTOCOL: &str = "hearth-play-1";
/// The channel of the states: neither reliable nor in order.
pub const CONTROLS: &str = "controls";
/// The channel of the words: reliable and in order.
pub const WORDS: &str = "words";

/// Longest message of either channel, in bytes.
pub(crate) const LONGEST: usize = 64;
/// Most controllers that one device has.
pub const CONTROLLERS: u8 = 4;
/// Most fingers on the screen of one device.
pub const FINGERS: usize = 10;

/// The buttons of a controller by their place, as `protocols/engine-input.md` names them. The
/// directions of `ABS_HAT0X` and `ABS_HAT0Y` are buttons here.
pub mod button {
    pub const SOUTH: u16 = 1 << 0;
    pub const EAST: u16 = 1 << 1;
    /// The left one, `BTN_NORTH` on all but Sony's.
    pub const WEST: u16 = 1 << 2;
    /// The top one, `BTN_WEST` on all but Sony's.
    pub const NORTH: u16 = 1 << 3;
    /// `BTN_TL`
    pub const LEFT_SHOULDER: u16 = 1 << 4;
    /// `BTN_TR`
    pub const RIGHT_SHOULDER: u16 = 1 << 5;
    pub const SELECT: u16 = 1 << 6;
    pub const START: u16 = 1 << 7;
    /// `BTN_THUMBL`
    pub const LEFT_STICK: u16 = 1 << 8;
    /// `BTN_THUMBR`
    pub const RIGHT_STICK: u16 = 1 << 9;
    pub const UP: u16 = 1 << 10;
    pub const DOWN: u16 = 1 << 11;
    pub const LEFT: u16 = 1 << 12;
    pub const RIGHT: u16 = 1 << 13;

    pub const ALL: u16 = (1 << 14) - 1;
}

/// What is held on a controller. The sticks go right and down, as those of evdev.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControllerState {
    /// The [buttons](button) that are down.
    pub buttons: u16,
    pub left_stick: (i16, i16),
    pub right_stick: (i16, i16),
    pub left_trigger: u8,
    pub right_trigger: u8,
}

/// A finger on the picture, from its top left corner to 65535 at the opposite one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Finger {
    /// Below [`FINGERS`], the same for as long as the finger stays down.
    pub number: u8,
    pub x: u16,
    pub y: u16,
}

/// All the fingers on the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Touches {
    fingers: [Finger; FINGERS],
    count: usize,
}

impl Touches {
    /// None if there are more than [`FINGERS`], or two of one number.
    pub fn new(fingers: &[Finger]) -> Option<Self> {
        let mut touches = Self::default();
        for &finger in fingers {
            let known = touches.fingers().iter().any(|f| f.number == finger.number);
            if known || usize::from(finger.number) >= FINGERS {
                return None;
            }
            *touches.fingers.get_mut(touches.count)? = finger;
            touches.count += 1;
        }
        Some(touches)
    }

    pub fn fingers(&self) -> &[Finger] {
        &self.fingers[..self.count]
    }
}

/// The buttons that a game shows for a controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Family {
    Unknown = 0,
    Xbox = 1,
    PlayStation = 2,
    Nintendo = 3,
}

/// What a controller is, for the console to imitate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControllerKind {
    pub family: Family,
    pub vibrates: bool,
}

/// Why an end leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    /// The player of the device wants no more of it.
    Left = 0,
    /// The game was closed on the console.
    GameEnded = 1,
    /// The game failed.
    GameFailed = 2,
    /// The console sleeps or turns off.
    Sleep = 3,
    /// The device was removed from those that may play.
    Removed = 4,
    /// The console shows the game elsewhere, or has no place left.
    Replaced = 5,
    /// The other end speaks another version, or said what makes no sense.
    NotUnderstood = 6,
}

/// A state, which comes again when it is lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Controller(u8, ControllerState),
    Touches(Touches),
}

/// A word, which is never lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Word {
    /// From the device.
    Connected(u8, ControllerKind),
    /// From the device.
    Gone(u8),
    /// From the device. The controller is none when the button is on the device itself.
    Home {
        controller: Option<u8>,
        down: bool,
    },
    Pause,
    Resume,
    /// From the console, until the next one for this controller.
    Vibrate {
        controller: u8,
        strong: u16,
        weak: u16,
    },
    /// From the console: whether the link is too weak for the picture.
    Weak(bool),
    Goodbye(Reason),
    /// Says only that this end is there.
    Here,
}

const CONTROLLER_STATE: u8 = 1;
const TOUCHES: u8 = 2;
/// Bytes of a finger.
const FINGER: usize = 5;

const CONNECTED: u8 = 1;
const GONE: u8 = 2;
const HOME: u8 = 3;
const PAUSE: u8 = 4;
const RESUME: u8 = 5;
const VIBRATE: u8 = 6;
const WEAK: u8 = 7;
const GOODBYE: u8 = 8;
const HERE: u8 = 9;

/// The number of the device itself in [`Word::Home`].
const DEVICE: u8 = 255;

impl State {
    /// Writes the state, the `number`th of its controller or of the fingers.
    pub fn write(&self, number: u32) -> Vec<u8> {
        let mut message = Vec::with_capacity(LONGEST);
        match self {
            Self::Controller(controller, state) => {
                message.extend([CONTROLLER_STATE, *controller]);
                message.extend(number.to_be_bytes());
                message.extend(state.buttons.to_be_bytes());
                let (left, right) = (state.left_stick, state.right_stick);
                for axis in [left.0, left.1, right.0, right.1] {
                    message.extend(axis.to_be_bytes());
                }
                message.extend([state.left_trigger, state.right_trigger]);
            }
            Self::Touches(touches) => {
                // At most `FINGERS`.
                message.extend([TOUCHES, touches.count as u8]);
                message.extend(number.to_be_bytes());
                for finger in touches.fingers() {
                    message.push(finger.number);
                    message.extend(finger.x.to_be_bytes());
                    message.extend(finger.y.to_be_bytes());
                }
            }
        }
        message
    }

    /// Reads a state and its number.
    pub fn read(message: &[u8]) -> Result<(Self, u32)> {
        let refused = || Error::Message("a state");
        let (&[kind, which, n0, n1, n2, n3], body) =
            message.split_first_chunk().ok_or_else(refused)?;
        let number = u32::from_be_bytes([n0, n1, n2, n3]);
        let state = match kind {
            CONTROLLER_STATE => {
                let &[b0, b1, x0, x1, y0, y1, u0, u1, v0, v1, left, right] =
                    body.try_into().map_err(|_| refused())?;
                let state = ControllerState {
                    buttons: u16::from_be_bytes([b0, b1]),
                    left_stick: (i16::from_be_bytes([x0, x1]), i16::from_be_bytes([y0, y1])),
                    right_stick: (i16::from_be_bytes([u0, u1]), i16::from_be_bytes([v0, v1])),
                    left_trigger: left,
                    right_trigger: right,
                };
                if which >= CONTROLLERS || state.buttons & !button::ALL != 0 {
                    return Err(refused());
                }
                Self::Controller(which, state)
            }
            TOUCHES => {
                let (fingers, rest) = body.as_chunks::<FINGER>();
                if !rest.is_empty() || fingers.len() != usize::from(which) {
                    return Err(refused());
                }
                let fingers: Vec<_> = fingers
                    .iter()
                    .map(|&[number, x0, x1, y0, y1]| Finger {
                        number,
                        x: u16::from_be_bytes([x0, x1]),
                        y: u16::from_be_bytes([y0, y1]),
                    })
                    .collect();
                Self::Touches(Touches::new(&fingers).ok_or_else(refused)?)
            }
            _ => return Err(refused()),
        };
        Ok((state, number))
    }
}

impl Word {
    pub fn write(&self) -> Vec<u8> {
        match *self {
            Self::Connected(controller, kind) => vec![
                CONNECTED,
                controller,
                kind.family as u8,
                u8::from(kind.vibrates),
            ],
            Self::Gone(controller) => vec![GONE, controller],
            Self::Home { controller, down } => {
                vec![HOME, controller.unwrap_or(DEVICE), u8::from(down)]
            }
            Self::Pause => vec![PAUSE],
            Self::Resume => vec![RESUME],
            Self::Vibrate {
                controller,
                strong,
                weak,
            } => {
                let ([s0, s1], [w0, w1]) = (strong.to_be_bytes(), weak.to_be_bytes());
                vec![VIBRATE, controller, s0, s1, w0, w1]
            }
            Self::Weak(weak) => vec![WEAK, u8::from(weak)],
            Self::Goodbye(reason) => vec![GOODBYE, reason as u8],
            Self::Here => vec![HERE],
        }
    }

    pub fn read(message: &[u8]) -> Result<Self> {
        let word = match *message {
            [CONNECTED, controller, family, vibrates] => controller_number(controller)
                .zip(family_of(family))
                .zip(truth(vibrates))
                .map(|((controller, family), vibrates)| {
                    Self::Connected(controller, ControllerKind { family, vibrates })
                }),
            [GONE, controller] => controller_number(controller).map(Self::Gone),
            [HOME, controller, down] => match controller {
                DEVICE => Some(None),
                _ => controller_number(controller).map(Some),
            }
            .zip(truth(down))
            .map(|(controller, down)| Self::Home { controller, down }),
            [PAUSE] => Some(Self::Pause),
            [RESUME] => Some(Self::Resume),
            [VIBRATE, controller, s0, s1, w0, w1] => {
                controller_number(controller).map(|controller| Self::Vibrate {
                    controller,
                    strong: u16::from_be_bytes([s0, s1]),
                    weak: u16::from_be_bytes([w0, w1]),
                })
            }
            [WEAK, weak] => truth(weak).map(Self::Weak),
            [GOODBYE, reason] => reason_of(reason).map(Self::Goodbye),
            [HERE] => Some(Self::Here),
            _ => None,
        };
        word.ok_or(Error::Message("a word"))
    }
}

fn controller_number(number: u8) -> Option<u8> {
    (number < CONTROLLERS).then_some(number)
}

fn truth(byte: u8) -> Option<bool> {
    match byte {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn family_of(byte: u8) -> Option<Family> {
    use Family::{Nintendo, PlayStation, Unknown, Xbox};
    [Unknown, Xbox, PlayStation, Nintendo]
        .into_iter()
        .find(|&family| family as u8 == byte)
}

fn reason_of(byte: u8) -> Option<Reason> {
    use Reason::{GameEnded, GameFailed, Left, NotUnderstood, Removed, Replaced, Sleep};
    [
        Left,
        GameEnded,
        GameFailed,
        Sleep,
        Removed,
        Replaced,
        NotUnderstood,
    ]
    .into_iter()
    .find(|&reason| reason as u8 == byte)
}
