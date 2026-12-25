//! The messages of the local socket (`protocols/remote-pad.md`): one per
//! packet, a byte for its type and fields of a fixed size, little-endian.

use crate::Vibration;
use crate::state::{Buttons, State};

/// The size of the longest message.
pub const MESSAGE_MAX: usize = 13;

const CONNECT: u8 = 1;
const STATE: u8 = 2;

const CONNECTED: u8 = 1;
const REFUSED: u8 = 2;
const VIBRATION: u8 = 3;

/// Whose controller it is, which decides what becomes of the game when it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Of a player who took the game along: they are the player of the console,
    /// elsewhere.
    Remote,
    /// Of a player of another Hearth who joined the game. It has no HOME.
    Guest,
}

/// The labels printed on its face buttons.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Labels {
    /// Not known.
    #[default]
    Position,
    Xbox,
    PlayStation,
    Nintendo,
}

/// What a client sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// The first message, and only that.
    Connect {
        kind: Kind,
        labels: Labels,
    },
    State(State),
}

/// What the program sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// The controller is `input<number>` of the kernel.
    Connected {
        input: u32,
    },
    /// There is no gamepad for it; the connection closes.
    Refused,
    Vibration(Vibration),
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Connect { kind, labels } => {
                let kind = match kind {
                    Kind::Remote => 0,
                    Kind::Guest => 1,
                };
                let labels = match labels {
                    Labels::Position => 0,
                    Labels::Xbox => 1,
                    Labels::PlayStation => 2,
                    Labels::Nintendo => 3,
                };
                vec![CONNECT, kind, labels]
            }
            Self::State(state) => {
                let mut message = vec![STATE];
                message.extend(state.buttons.bits().to_le_bytes());
                for axis in [state.left_x, state.left_y, state.right_x, state.right_y] {
                    message.extend(axis.to_le_bytes());
                }
                message.extend([state.left_trigger, state.right_trigger]);
                message
            }
        }
    }

    /// The request that `message` is, or none when it is not exactly one.
    pub fn decode(message: &[u8]) -> Option<Self> {
        match *message {
            [CONNECT, kind, labels] => Some(Self::Connect {
                kind: match kind {
                    0 => Kind::Remote,
                    1 => Kind::Guest,
                    _ => return None,
                },
                labels: match labels {
                    0 => Labels::Position,
                    1 => Labels::Xbox,
                    2 => Labels::PlayStation,
                    3 => Labels::Nintendo,
                    _ => return None,
                },
            }),
            [
                STATE,
                b0,
                b1,
                lx0,
                lx1,
                ly0,
                ly1,
                rx0,
                rx1,
                ry0,
                ry1,
                l2,
                r2,
            ] => Some(Self::State(State {
                buttons: Buttons::from_bits(u16::from_le_bytes([b0, b1]))?,
                left_x: i16::from_le_bytes([lx0, lx1]),
                left_y: i16::from_le_bytes([ly0, ly1]),
                right_x: i16::from_le_bytes([rx0, rx1]),
                right_y: i16::from_le_bytes([ry0, ry1]),
                left_trigger: l2,
                right_trigger: r2,
            })),
            _ => None,
        }
    }
}

impl Reply {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Connected { input } => {
                let mut message = vec![CONNECTED];
                message.extend(input.to_le_bytes());
                message
            }
            Self::Refused => vec![REFUSED],
            Self::Vibration(vibration) => {
                let mut message = vec![VIBRATION];
                message.extend(vibration.strong.to_le_bytes());
                message.extend(vibration.weak.to_le_bytes());
                message
            }
        }
    }

    /// The reply that `message` is, or none when it is not exactly one.
    pub fn decode(message: &[u8]) -> Option<Self> {
        match *message {
            [CONNECTED, a, b, c, d] => Some(Self::Connected {
                input: u32::from_le_bytes([a, b, c, d]),
            }),
            [REFUSED] => Some(Self::Refused),
            [VIBRATION, s0, s1, w0, w1] => Some(Self::Vibration(Vibration {
                strong: u16::from_le_bytes([s0, s1]),
                weak: u16::from_le_bytes([w0, w1]),
            })),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Button;

    #[test]
    fn a_state_has_the_bytes_of_the_protocol() {
        let state = State {
            buttons: [Button::South, Button::Home, Button::Right]
                .into_iter()
                .collect(),
            left_x: -32767,
            left_y: 1,
            right_x: 0x0102,
            right_y: -1,
            left_trigger: 255,
            right_trigger: 7,
        };
        let message = Request::State(state).encode();
        assert_eq!(
            message,
            [
                2, 0x01, 0x41, 0x01, 0x80, 0x01, 0x00, 0x02, 0x01, 0xff, 0xff, 255, 7
            ]
        );
        assert_eq!(message.len(), MESSAGE_MAX);
        assert_eq!(Request::decode(&message), Some(Request::State(state)));
    }

    #[test]
    fn every_other_message_survives_its_encoding() {
        for kind in [Kind::Remote, Kind::Guest] {
            for labels in [
                Labels::Position,
                Labels::Xbox,
                Labels::PlayStation,
                Labels::Nintendo,
            ] {
                let request = Request::Connect { kind, labels };
                assert_eq!(Request::decode(&request.encode()), Some(request));
            }
        }
        for reply in [
            Reply::Connected { input: 70_000 },
            Reply::Refused,
            Reply::Vibration(Vibration {
                strong: 0xffff,
                weak: 0x0100,
            }),
        ] {
            assert!(reply.encode().len() <= MESSAGE_MAX);
            assert_eq!(Reply::decode(&reply.encode()), Some(reply));
        }
    }

    #[test]
    fn what_is_not_exactly_a_message_is_none() {
        let state = Request::State(State::default()).encode();
        let mut of_no_button = state.clone();
        of_no_button[2] = 0x80;
        let mut long = state.clone();
        long.push(0);
        for message in [
            &[][..],
            &[0],
            &[9],
            &[CONNECT],
            &[CONNECT, 2, 0],
            &[CONNECT, 0, 4],
            &[CONNECT, 0, 0, 0],
            &state[..12],
            &of_no_button,
            &long,
        ] {
            assert_eq!(Request::decode(message), None, "{message:?}");
        }
        for message in [
            &[][..],
            &[CONNECTED, 1],
            &[REFUSED, 0],
            &[VIBRATION, 1, 2, 3],
        ] {
            assert_eq!(Reply::decode(message), None, "{message:?}");
        }
    }
}
