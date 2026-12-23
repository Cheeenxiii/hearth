//! A core run in the test process with the options of its engine manifest.

use std::ffi::c_uint;
use std::path::Path;

use crate::input::pad::Mapper;
use crate::libretro::{
    self, CoreLibrary, DEVICE_ID_JOYPAD_MASK, DEVICE_JOYPAD, Environment, Frame, Frontend,
    Geometry, OptionOverride, RumbleEffect, Timing,
};
use crate::{Core, core_library, manifest_values};

/// The device of a pointer over the picture, and what is asked of it: the
/// position, and whether it presses.
const DEVICE_POINTER: c_uint = 6;
const POINTER_X: c_uint = 0;
const POINTER_Y: c_uint = 1;
const POINTER_PRESSED: c_uint = 2;

/// The players' controllers and pointer, and what the core plays and draws.
pub struct Player {
    pub pads: Vec<Mapper>,
    /// Where the first player's pointer presses, if it does.
    pub pointer: Option<(i16, i16)>,
    pub sound: Vec<i16>,
    /// The rows of the last picture, in the core's pixel format.
    pub picture: Vec<u8>,
}

impl Player {
    fn pointer(&self, id: c_uint) -> i16 {
        match (self.pointer, id) {
            (Some((x, _)), POINTER_X) => x,
            (Some((_, y)), POINTER_Y) => y,
            (Some(_), POINTER_PRESSED) => 1,
            _ => 0,
        }
    }
}

impl Frontend for Player {
    fn video_frame(&mut self, frame: Option<Frame<'_>>) {
        // No frame: the core repeats the last one.
        let Some(frame) = frame else { return };
        let row = frame.width as usize * frame.format.bytes_per_pixel();
        self.picture.clear();
        for pixels in frame.pixels.chunks(frame.pitch) {
            self.picture.extend_from_slice(&pixels[..row]);
        }
    }

    fn audio(&mut self, samples: &[i16]) {
        self.sound.extend_from_slice(samples);
    }

    fn poll_input(&mut self) {}

    fn input(&self, port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16 {
        if (port, device, index) == (0, DEVICE_POINTER, 0) {
            return self.pointer(id);
        }
        let buttons = match self.pads.get(port as usize) {
            Some(mapper) if device == DEVICE_JOYPAD => mapper.pad().buttons,
            _ => return 0,
        };
        if id == DEVICE_ID_JOYPAD_MASK {
            buttons.cast_signed()
        } else {
            (buttons >> id & 1).cast_signed()
        }
    }

    fn geometry_changed(&mut self, _: Geometry) {}

    fn timing_changed(&mut self, _: Timing) {}

    fn set_rumble(&mut self, _: c_uint, _: RumbleEffect, _: u16) -> bool {
        false
    }

    fn powered_off(&mut self) {}
}

/// A core running a game.
pub struct Machine {
    pub core: libretro::Core,
    pub player: Player,
    // Holds the directories the core was given.
    _directory: tempfile::TempDir,
}

impl Machine {
    /// Loads `rom` in the core with the options of its engine manifest. No
    /// frame has run yet.
    pub fn load(
        core: &Core,
        file_name: &str,
        rom: Vec<u8>,
        pads: Vec<Mapper>,
    ) -> anyhow::Result<Machine> {
        let directory = tempfile::tempdir()?;
        let c_path = |path: &Path| std::ffi::CString::new(path.as_os_str().as_encoded_bytes());
        let options = manifest_values(core.name, "--option")?
            .iter()
            .map(|option| option.parse::<OptionOverride>())
            .collect::<Result<_, _>>()
            .map_err(anyhow::Error::msg)?;
        let environment = Environment::new(
            c_path(directory.path())?,
            c_path(directory.path())?,
            options,
        );
        let library = CoreLibrary::open(&core_library(core.name)?, environment)?;
        let file = directory.path().join(file_name);
        std::fs::write(&file, &rom)?;
        Ok(Machine {
            core: library.load(&file, Some(rom))?,
            player: Player {
                pads,
                pointer: None,
                sound: Vec::new(),
                picture: Vec::new(),
            },
            _directory: directory,
        })
    }

    pub fn run(&mut self, frames: usize) -> anyhow::Result<()> {
        for _ in 0..frames {
            self.core.run(&mut self.player)?;
        }
        Ok(())
    }
}
