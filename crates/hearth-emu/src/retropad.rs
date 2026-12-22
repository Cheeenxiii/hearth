//! What a core reads of a player's controls: libretro's RetroPad with its
//! sticks, and a pointer for the console's touch screen.

use std::ffi::c_uint;

use crate::input::Pad;
use crate::libretro;
use crate::touch::TouchScreen;

/// The controls of one player.
pub struct Controls<'a> {
    pub pad: &'a Pad,
    /// The console's touch screen and where it is touched, as a libretro
    /// pointer over the core's whole picture, if this player has it.
    pub touch: Option<(&'a TouchScreen, (i16, i16))>,
}

impl Controls<'_> {
    /// The state of the control `id` of `index` of `device`, as a core asks
    /// for it.
    pub fn read(&self, device: c_uint, index: c_uint, id: c_uint) -> i16 {
        let pad = self.pad;
        // The low byte is the device type; the rest names a subclass.
        match device & 0xff {
            libretro::DEVICE_JOYPAD if id == libretro::DEVICE_ID_JOYPAD_MASK => {
                pad.buttons.cast_signed()
            }
            libretro::DEVICE_JOYPAD if id < 16 => i16::from(pad.buttons >> id & 1 == 1),
            libretro::DEVICE_ANALOG => {
                let stick = match index {
                    libretro::DEVICE_INDEX_ANALOG_LEFT => pad.left,
                    libretro::DEVICE_INDEX_ANALOG_RIGHT if self.stylus_has_stick() => return 0,
                    libretro::DEVICE_INDEX_ANALOG_RIGHT => pad.right,
                    _ => return 0,
                };
                match id {
                    libretro::DEVICE_ID_ANALOG_X => stick.x,
                    libretro::DEVICE_ID_ANALOG_Y => stick.y,
                    _ => 0,
                }
            }
            libretro::DEVICE_POINTER if index == 0 => self.pointer(id),
            _ => 0,
        }
    }

    fn stylus_has_stick(&self) -> bool {
        self.touch
            .is_some_and(|(touch_screen, _)| touch_screen.takes_stick())
    }

    /// What the console's touch screen feels.
    fn pointer(&self, id: c_uint) -> i16 {
        let Some((touch_screen, (x, y))) = self.touch else {
            return 0;
        };
        match id {
            libretro::DEVICE_ID_POINTER_X => x,
            libretro::DEVICE_ID_POINTER_Y => y,
            libretro::DEVICE_ID_POINTER_PRESSED | libretro::DEVICE_ID_POINTER_COUNT => {
                i16::from(touch_screen.state().1)
            }
            _ => 0,
        }
    }
}
