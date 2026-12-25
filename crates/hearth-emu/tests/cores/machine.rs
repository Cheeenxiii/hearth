//! A core run in the test process with the options of its engine manifest.

use std::ffi::c_uint;
use std::path::Path;

use anyhow::{Context as _, ensure};

use crate::games::Rgb;
use crate::graphics::Graphics;
use crate::input::pad::Mapper;
use crate::libretro::{
    self, CoreLibrary, DEVICE_ANALOG, DEVICE_ID_ANALOG_X, DEVICE_ID_ANALOG_Y,
    DEVICE_ID_JOYPAD_MASK, DEVICE_INDEX_ANALOG_LEFT, DEVICE_INDEX_ANALOG_RIGHT, DEVICE_JOYPAD,
    Environment, Frame, Frontend, Geometry, HardwareFrame, OptionOverride, RumbleEffect, Timing,
};
use crate::{built_directory, core_library, manifest_values};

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
        let Some(pad) = self.pads.get(port as usize).map(Mapper::pad) else {
            return 0;
        };
        let buttons = match (device, index, id) {
            (DEVICE_JOYPAD, ..) => pad.buttons,
            (DEVICE_ANALOG, DEVICE_INDEX_ANALOG_LEFT, DEVICE_ID_ANALOG_X) => return pad.left.x,
            (DEVICE_ANALOG, DEVICE_INDEX_ANALOG_LEFT, DEVICE_ID_ANALOG_Y) => return pad.left.y,
            (DEVICE_ANALOG, DEVICE_INDEX_ANALOG_RIGHT, DEVICE_ID_ANALOG_X) => return pad.right.x,
            (DEVICE_ANALOG, DEVICE_INDEX_ANALOG_RIGHT, DEVICE_ID_ANALOG_Y) => return pad.right.y,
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
// Fields drop in order: the core goes before the context it draws with.
pub struct Machine {
    pub core: libretro::Core,
    /// For a core that draws with the GPU.
    graphics: Option<Graphics>,
    /// The latest frame it drew.
    frame: Option<HardwareFrame>,
    pub player: Player,
    // Holds the directories the core was given.
    directory: tempfile::TempDir,
}

impl Machine {
    /// Loads `rom` in the core `name` with the options of its engine manifest. No
    /// frame has run yet.
    pub fn load(
        name: &str,
        file_name: &str,
        rom: Vec<u8>,
        pads: Vec<Mapper>,
    ) -> anyhow::Result<Machine> {
        Self::load_with(name, file_name, rom, pads, None)
    }

    /// The same, at the level that sets `level`.
    fn load_with(
        name: &str,
        file_name: &str,
        rom: Vec<u8>,
        pads: Vec<Mapper>,
        level: Option<&str>,
    ) -> anyhow::Result<Machine> {
        let directory = tempfile::tempdir()?;
        let c_path = |path: &Path| std::ffi::CString::new(path.as_os_str().as_encoded_bytes());
        let options = manifest_values(name, "--option")?
            .iter()
            .map(String::as_str)
            .chain(level)
            .map(|option| option.parse::<OptionOverride>())
            .collect::<Result<_, _>>()
            .map_err(anyhow::Error::msg)?;
        let system = match manifest_values(name, "--system-dir")?.pop() {
            Some(system) => built_directory(&system)?,
            None => directory.path().to_owned(),
        };
        let environment = Environment::new(c_path(directory.path())?, c_path(&system)?, options);
        let library = CoreLibrary::open(&core_library(name)?, environment)?;
        let file = directory.path().join(file_name);
        std::fs::write(&file, &rom)?;
        let mut core = library.load(&file, Some(rom))?;
        let mut player = Player {
            pads,
            pointer: None,
            sound: Vec::new(),
            picture: Vec::new(),
        };
        Ok(Machine {
            graphics: Graphics::start(&mut core, &mut player)?,
            core,
            frame: None,
            player,
            directory,
        })
    }

    /// Checks that each level of the engine manifest of the core `name` makes it draw `rom` at
    /// the level's scale, where the console's own picture has `size`.
    pub fn check_levels(
        name: &str,
        file_name: &str,
        rom: &[u8],
        size: (u32, u32),
    ) -> anyhow::Result<()> {
        let levels = manifest_values(name, "--level")?;
        ensure!(!levels.is_empty(), "{name} has no levels");
        for level in &levels {
            let (scale, option) = level.split_once(':').context("a level without a scale")?;
            let scale: u32 = scale.parse()?;
            let mut machine =
                Self::load_with(name, file_name, rom.to_vec(), Vec::new(), Some(option))?;
            let (geometry, _) = machine.core.av_info();
            ensure!(
                (geometry.width, geometry.height) == (size.0 * scale, size.1 * scale),
                "{level}: {geometry:?}"
            );
        }
        Ok(())
    }

    /// Checks that the core `name`, which draws `rom` at `size` on its console, goes down from
    /// each level of its engine manifest to the one below in play, at its next picture.
    pub fn check_levels_go_down(
        name: &str,
        file_name: &str,
        rom: &[u8],
        size: (u32, u32),
    ) -> anyhow::Result<()> {
        let levels = manifest_values(name, "--level")?;
        let mut levels = levels
            .iter()
            .rev()
            .map(|level| level.split_once(':').context("a level without a scale"));
        let (_, richest) = levels.next().context("no levels")??;
        let mut machine =
            Self::load_with(name, file_name, rom.to_vec(), Vec::new(), Some(richest))?;
        machine.run(30)?;
        for level in levels {
            let (scale, option) = level?;
            let scale: u32 = scale.parse()?;
            let option = option.parse().map_err(anyhow::Error::msg)?;
            machine.core.change_option(option);
            machine.run(2)?;
            let drawn = machine.frame.context("the core drew nothing")?.size;
            ensure!(
                drawn == (size.0 * scale, size.1 * scale),
                "{drawn:?} at the scale {scale}"
            );
        }
        Ok(())
    }

    /// Where the core keeps the saves it writes itself.
    pub fn save_directory(&self) -> &Path {
        self.directory.path()
    }

    pub fn run(&mut self, frames: usize) -> anyhow::Result<()> {
        for _ in 0..frames {
            if let Some(frame) = self.core.run(&mut self.player)? {
                self.frame = Some(frame);
            }
        }
        Ok(())
    }

    /// The width of the picture the core last drew with the GPU, and its
    /// pixels, row by row from the top.
    pub fn drawn(&self) -> anyhow::Result<Option<(u32, Vec<Rgb>)>> {
        let (Some(graphics), Some(frame)) = (&self.graphics, &self.frame) else {
            return Ok(None);
        };
        Ok(Some((frame.size.0, graphics.read(frame)?)))
    }
}
