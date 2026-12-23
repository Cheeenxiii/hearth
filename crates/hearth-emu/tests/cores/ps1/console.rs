//! SwanStation run in the test process as its engine manifest sets it, with
//! the controllers as sequences of evdev events through the host's own
//! mapping, so the tests need no device.

use std::ffi::{CString, c_uint};
use std::path::Path;

use anyhow::{Context as _, ensure};
use clap::ValueEnum as _;
use evdev::{AbsInfo, AbsoluteAxisCode, AttributeSet};
use hearth_test_ps1::disc::{Disc, IMAGE_NAME};
use hearth_test_ps1::game::{BLACK, Rgb, WIDTH};

use crate::input::layout::{Button, Layout, Side};
use crate::input::pad::{FaceCodes, Mapper};
use crate::libretro::{
    Controller, Core, CoreLibrary, DEVICE_ANALOG, DEVICE_ID_ANALOG_X, DEVICE_ID_JOYPAD_MASK,
    DEVICE_INDEX_ANALOG_LEFT, DEVICE_JOYPAD, Environment, Frame, Frontend, Geometry,
    OptionOverride, PixelFormat, RumbleEffect, Timing,
};
use crate::{NTSC, core_library, manifest_values};

/// The end of a stick's travel, which reports -32768 to 32767.
pub const PUSHED: i32 = 32767;
/// A trigger reports 0 to 255.
pub const TRIGGER_MAX: i32 = 255;

/// A picture the core put out.
#[derive(Default)]
pub struct Picture {
    width: usize,
    pixels: Vec<Rgb>,
}

impl Picture {
    fn new(frame: &Frame<'_>) -> Picture {
        let width = frame.width as usize;
        let bytes = frame.format.bytes_per_pixel();
        let pixels = frame.pixels.chunks(frame.pitch).flat_map(|row| {
            let pixels = row.chunks_exact(bytes).take(width);
            pixels.map(|pixel| colour(frame.format, pixel))
        });
        Picture {
            width,
            pixels: pixels.collect(),
        }
    }

    /// The colour of the pixel `(x, y)` of the frame buffer of an NTSC game.
    pub fn pixel(&self, (x, y): (u32, u32)) -> Rgb {
        let x = x as usize * self.width / WIDTH as usize;
        let y = y.saturating_add_signed(-NTSC.first) as usize;
        self.pixels
            .get(y * self.width + x)
            .copied()
            .unwrap_or(BLACK)
    }

    pub fn is_black(&self) -> bool {
        self.pixels.iter().all(|&pixel| pixel == BLACK)
    }
}

/// Bits of a colour channel widened to 8.
fn widen(value: u32, bits: u32) -> u8 {
    let max = (1 << bits) - 1;
    ((value & max) * 255 / max) as u8
}

fn colour(format: PixelFormat, pixel: &[u8]) -> Rgb {
    let value = pixel
        .iter()
        .rev()
        .fold(0, |value, &byte| value << 8 | u32::from(byte));
    match format {
        PixelFormat::Xrgb1555 => [widen(value >> 10, 5), widen(value >> 5, 5), widen(value, 5)],
        PixelFormat::Xrgb8888 => [widen(value >> 16, 8), widen(value >> 8, 8), widen(value, 8)],
        PixelFormat::Rgb565 => [widen(value >> 11, 5), widen(value >> 5, 6), widen(value, 5)],
    }
}

/// What the players hold, see, hear and feel.
pub struct Players {
    pub pads: Vec<Mapper>,
    pub picture: Picture,
    /// Whether the last frame made a sound.
    pub heard: bool,
    /// The strength of the strong and of the weak motor of each player.
    pub motors: Vec<(u16, u16)>,
}

impl Frontend for Players {
    fn video_frame(&mut self, frame: Option<Frame<'_>>) {
        if let Some(frame) = frame {
            self.picture = Picture::new(&frame);
        }
    }

    fn audio(&mut self, samples: &[i16]) {
        self.heard |= samples.iter().any(|&sample| sample != 0);
    }

    fn poll_input(&mut self) {}

    fn input(&self, port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16 {
        let Some(mapper) = self.pads.get(port as usize) else {
            return 0;
        };
        let pad = mapper.pad();
        match device {
            DEVICE_JOYPAD if id == DEVICE_ID_JOYPAD_MASK => pad.buttons.cast_signed(),
            DEVICE_JOYPAD => (pad.buttons >> id & 1).cast_signed(),
            DEVICE_ANALOG => {
                let stick = if index == DEVICE_INDEX_ANALOG_LEFT {
                    pad.left
                } else {
                    pad.right
                };
                if id == DEVICE_ID_ANALOG_X {
                    stick.x
                } else {
                    stick.y
                }
            }
            _ => 0,
        }
    }

    fn geometry_changed(&mut self, _: Geometry) {}

    fn timing_changed(&mut self, _: Timing) {}

    fn set_rumble(&mut self, port: c_uint, effect: RumbleEffect, strength: u16) -> bool {
        let Some((strong, weak)) = self.motors.get_mut(port as usize) else {
            return false;
        };
        match effect {
            RumbleEffect::Strong => *strong = strength,
            RumbleEffect::Weak => *weak = strength,
        }
        true
    }

    fn powered_off(&mut self) {}
}

/// The console running a disc.
pub struct Console {
    pub core: Core,
    pub players: Players,
    // Holds the disc and the directories the core was given.
    directory: tempfile::TempDir,
}

/// The files of a game of several discs: a folder for each, and their list.
fn set(discs: &[Disc]) -> anyhow::Result<tempfile::TempDir> {
    let directory = tempfile::tempdir()?;
    let mut list = String::new();
    for (number, disc) in (1..).zip(discs) {
        let folder = directory.path().join(number.to_string());
        std::fs::create_dir(&folder)?;
        write(disc, &folder)?;
        list += &format!("{number}/game.cue\n");
    }
    std::fs::write(directory.path().join("game.m3u"), list)?;
    Ok(directory)
}

/// Takes the files of the disc `number` of a set away.
fn remove(set: &Path, number: u32) -> std::io::Result<()> {
    std::fs::remove_dir_all(set.join(number.to_string()))
}

impl Console {
    /// Puts `disc` in the console, with a controller for each of `players`.
    /// No frame has run yet.
    pub fn load(disc: &Disc, players: usize) -> anyhow::Result<Console> {
        let directory = tempfile::tempdir()?;
        write(disc, directory.path())?;
        Console::start(directory, "game.cue", None, players)
    }

    /// Puts the first of `discs` in the console, the game being all of them.
    pub fn load_set(discs: &[Disc], players: usize) -> anyhow::Result<Console> {
        Console::load_set_from(discs, 1, players)
    }

    /// As [`Console::load_set`], with the disc `first`, counted from 1, in the console.
    pub fn load_set_from(discs: &[Disc], first: u32, players: usize) -> anyhow::Result<Console> {
        Console::start(set(discs)?, "game.m3u", Some(first), players)
    }

    /// As [`Console::load_set_from`], the files of the disc `first` being gone.
    pub fn load_set_without(discs: &[Disc], first: u32, players: usize) -> anyhow::Result<Console> {
        let directory = set(discs)?;
        remove(directory.path(), first)?;
        Console::start(directory, "game.m3u", Some(first), players)
    }

    fn start(
        directory: tempfile::TempDir,
        content: &str,
        first: Option<u32>,
        players: usize,
    ) -> anyhow::Result<Console> {
        let c_path = |path: &Path| CString::new(path.as_os_str().as_encoded_bytes());
        let environment = Environment::new(
            c_path(directory.path())?,
            c_path(directory.path())?,
            manifest::<OptionOverride>("--option")?,
        );
        let mut library = CoreLibrary::open(&core_library()?, environment)?;
        if let Some(first) = first {
            let disc = directory.path().join(format!("{first}/game.cue"));
            ensure!(library.start_with_disc(first, &disc), "the core refused");
        }
        let mut core = library.load(&directory.path().join(content), None)?;
        core.connect(&manifest::<Controller>("--controller")?);
        Ok(Console {
            core,
            players: Players {
                pads: vec![controller()?; players],
                picture: Picture::default(),
                heard: false,
                motors: vec![(0, 0); players],
            },
            directory,
        })
    }

    /// Takes the files of a disc of a set away.
    pub fn remove_disc(&self, number: u32) -> std::io::Result<()> {
        remove(self.directory.path(), number)
    }

    pub fn run(&mut self, frames: usize) -> anyhow::Result<()> {
        for _ in 0..frames {
            self.players.heard = false;
            self.core.run(&mut self.players)?;
        }
        Ok(())
    }
}

fn write(disc: &Disc, folder: &Path) -> std::io::Result<()> {
    std::fs::write(folder.join(IMAGE_NAME), &disc.image)?;
    std::fs::write(folder.join("game.cue"), &disc.cue)
}

/// The values the engine manifest gives for `flag`, as the host reads them.
fn manifest<T: std::str::FromStr<Err = String>>(flag: &str) -> anyhow::Result<Vec<T>> {
    manifest_values(flag)?
        .iter()
        .map(|value| value.parse())
        .collect::<Result<_, _>>()
        .map_err(anyhow::Error::msg)
        .context(flag.to_owned())
}

/// A controller at rest, with the layout of the engine manifest.
fn controller() -> anyhow::Result<Mapper> {
    let buttons = manifest::<Button>("--button")?;
    let dpad = manifest_values("--dpad-stick")?
        .first()
        .map(|side| Side::from_str(side, false))
        .transpose()
        .map_err(anyhow::Error::msg)?;
    let axis = |axis, min, max| (axis, AbsInfo::new(0, min, max, 0, 0, 0));
    let stick = |code| axis(code, -PUSHED - 1, PUSHED);
    Ok(Mapper::from_snapshot(
        FaceCodes::Xbox,
        Layout::new(&buttons, dpad),
        &AttributeSet::new(),
        &[
            stick(AbsoluteAxisCode::ABS_X),
            stick(AbsoluteAxisCode::ABS_Y),
            stick(AbsoluteAxisCode::ABS_RX),
            stick(AbsoluteAxisCode::ABS_RY),
            axis(AbsoluteAxisCode::ABS_Z, 0, TRIGGER_MAX),
            axis(AbsoluteAxisCode::ABS_RZ, 0, TRIGGER_MAX),
        ],
    ))
}
