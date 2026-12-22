//! A core run in the test process with the options of its engine manifest.

use std::ffi::c_uint;
use std::path::Path;
use std::time::Duration;

use anyhow::Context as _;

use crate::games::Rgb;
use crate::graphics::Graphics;
use crate::input::pad::Mapper;
use crate::libretro::{
    self, CoreLibrary, Environment, Frame, Frontend, Geometry, HardwareFrame, OptionOverride,
    RumbleEffect, Timing,
};
use crate::retropad::Controls;
use crate::touch::TouchScreen;
use crate::video::split::Split;
use crate::{core_library, manifest_values};

/// The players' controllers and what the core plays.
pub struct Player {
    pub pads: Vec<Mapper>,
    /// The console's touch screen, which the first player has, and its place
    /// in the core's picture.
    pub touch: Option<(TouchScreen, Split)>,
    pub sound: Vec<i16>,
}

impl Frontend for Player {
    fn video_frame(&mut self, _: Option<Frame<'_>>) {}

    fn audio(&mut self, samples: &[i16]) {
        self.sound.extend_from_slice(samples);
    }

    fn poll_input(&mut self) {}

    fn input(&self, port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16 {
        let Some(mapper) = self.pads.get(port as usize) else {
            return 0;
        };
        let touch = self
            .touch
            .as_ref()
            .filter(|_| port == 0)
            .map(|(screen, split)| (screen, split.pointer(screen.state().0)));
        Controls {
            pad: mapper.pad(),
            touch,
        }
        .read(device, index, id)
    }

    fn geometry_changed(&mut self, _: Geometry) {}

    fn timing_changed(&mut self, _: Timing) {}

    fn set_rumble(&mut self, _: c_uint, _: RumbleEffect, _: u16) -> bool {
        false
    }
}

/// A core running a game.
// Fields drop in order: the core goes before the context it draws with.
pub struct Machine {
    pub core: libretro::Core,
    graphics: Option<Graphics>,
    /// The latest frame the core drew with the GPU.
    frame: Option<HardwareFrame>,
    pub player: Player,
    // Holds the directories the core was given.
    _directory: tempfile::TempDir,
}

impl Machine {
    /// Loads `rom` in the core `name` with the options of its engine manifest.
    /// No frame has run yet, and nobody plays.
    pub fn load(name: &str, file_name: &str, rom: Vec<u8>) -> anyhow::Result<Machine> {
        let directory = tempfile::tempdir()?;
        let c_path = |path: &Path| std::ffi::CString::new(path.as_os_str().as_encoded_bytes());
        let options = manifest_values(name, "--option")?
            .iter()
            .map(|option| option.parse::<OptionOverride>())
            .collect::<Result<_, _>>()
            .map_err(anyhow::Error::msg)?;
        let environment = Environment::new(
            c_path(directory.path())?,
            c_path(directory.path())?,
            options,
        );
        let library = CoreLibrary::open(&core_library(name)?, environment)?;
        let file = directory.path().join(file_name);
        std::fs::write(&file, &rom)?;
        let mut core = library.load(&file, Some(rom))?;
        Ok(Machine {
            graphics: Graphics::start(&mut core)?,
            core,
            frame: None,
            player: Player {
                pads: Vec::new(),
                touch: None,
                sound: Vec::new(),
            },
            _directory: directory,
        })
    }

    pub fn run(&mut self, frames: usize) -> anyhow::Result<()> {
        let (_, timing) = self.core.av_info();
        let period = Duration::from_secs_f64(1.0 / timing.fps);
        for _ in 0..frames {
            if let Some((screen, _)) = &mut self.player.touch {
                screen.move_stylus(self.player.pads[0].pad(), period);
            }
            if let Some(frame) = self.core.run(&mut self.player)? {
                self.frame = Some(frame);
            }
            if let Some((screen, _)) = &mut self.player.touch {
                screen.frame_passed();
            }
        }
        Ok(())
    }

    /// The width of the picture the core last drew with the GPU, and its
    /// pixels, row by row from the top.
    pub fn picture(&self) -> anyhow::Result<(u32, Vec<Rgb>)> {
        let graphics = self.graphics.as_ref().context("the core has no context")?;
        let frame = self.frame.as_ref().context("the core drew nothing")?;
        Ok((frame.size.0, graphics.read(frame)?))
    }
}
