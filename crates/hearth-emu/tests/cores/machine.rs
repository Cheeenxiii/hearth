//! A core run in the test process with the options of its engine manifest.

use std::ffi::c_uint;
use std::path::Path;

use crate::input::pad::Mapper;
use crate::libretro::{
    self, CoreLibrary, DEVICE_ID_JOYPAD_MASK, DEVICE_JOYPAD, Environment, Frame, Frontend,
    Geometry, OptionOverride, RumbleEffect, Timing,
};
use crate::{Core, core_library, manifest_values};

/// The players' controllers and what the core plays.
pub struct Player {
    pub pads: Vec<Mapper>,
    pub sound: Vec<i16>,
}

impl Frontend for Player {
    fn video_frame(&mut self, _: Option<Frame<'_>>) {}

    fn audio(&mut self, samples: &[i16]) {
        self.sound.extend_from_slice(samples);
    }

    fn poll_input(&mut self) {}

    fn input(&self, port: c_uint, device: c_uint, _: c_uint, id: c_uint) -> i16 {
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
                sound: Vec::new(),
            },
            _directory: directory,
        })
    }

    pub fn run(&mut self, frames: usize) {
        for _ in 0..frames {
            self.core.run(&mut self.player);
        }
    }
}
