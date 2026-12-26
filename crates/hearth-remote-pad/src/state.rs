//! The state of a controller, in the terms of `protocols/engine-input.md`.

/// A button, by the name the kernel gives it. Positions, not labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Button {
    /// The bottom face button.
    South = 0,
    /// The right one.
    East = 1,
    /// The left one, as on an Xbox controller.
    North = 2,
    /// The top one, as on an Xbox controller.
    West = 3,
    LeftShoulder = 4,
    RightShoulder = 5,
    Select = 6,
    Start = 7,
    /// HOME. That of a [`Kind::Guest`](crate::Kind::Guest) does nothing.
    Home = 8,
    LeftStick = 9,
    RightStick = 10,
    Up = 11,
    Down = 12,
    Left = 13,
    Right = 14,
}

/// The buttons held down, a bit each.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Buttons(u16);

impl Buttons {
    const ALL: u16 = (1 << 15) - 1;

    /// Buttons from their bits; none when one of the bits is of no button.
    pub fn from_bits(bits: u16) -> Option<Self> {
        (bits & !Self::ALL == 0).then_some(Self(bits))
    }

    pub fn bits(self) -> u16 {
        self.0
    }

    pub fn contains(self, button: Button) -> bool {
        self.0 & (1 << button as u8) != 0
    }

    pub fn set(&mut self, button: Button, pressed: bool) {
        let bit = 1 << button as u8;
        if pressed {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
    }
}

impl FromIterator<Button> for Buttons {
    fn from_iter<I: IntoIterator<Item = Button>>(pressed: I) -> Self {
        let mut buttons = Self::default();
        for button in pressed {
            buttons.set(button, true);
        }
        buttons
    }
}

/// Everything a controller holds at one moment; at rest by default. A stick
/// goes from -32767, left and up, to 32767, and a trigger from 0 to 255.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub buttons: Buttons,
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
    pub left_trigger: u8,
    pub right_trigger: u8,
}
