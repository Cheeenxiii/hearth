//! libretro: the API between the host and a core.

mod controllers;
mod core;
mod drive;
mod environment;
mod ffi;
mod hardware;

use std::ffi::c_uint;

pub use self::controllers::Controller;
pub use self::core::{Core, CoreLibrary};
pub use self::environment::{Environment, OptionOverride};
pub use self::ffi::{
    DEVICE_ANALOG, DEVICE_ID_ANALOG_X, DEVICE_ID_ANALOG_Y, DEVICE_ID_JOYPAD_MASK,
    DEVICE_ID_POINTER_COUNT, DEVICE_ID_POINTER_PRESSED, DEVICE_ID_POINTER_X, DEVICE_ID_POINTER_Y,
    DEVICE_INDEX_ANALOG_LEFT, DEVICE_INDEX_ANALOG_RIGHT, DEVICE_JOYPAD, DEVICE_POINTER,
};
pub use self::hardware::{HardwareContext, HardwareFrame};

/// The sample rate the host plays, in Hz, and asks of the cores that can
/// choose theirs: SameBoy otherwise gives two million samples a second.
pub const TARGET_SAMPLE_RATE: c_uint = 48_000;

/// What a core calls back into while it runs a frame.
pub trait Frontend {
    /// A new frame, or `None` when the core repeats the previous one.
    fn video_frame(&mut self, frame: Option<Frame<'_>>);
    /// Interleaved stereo samples at the core's sample rate.
    fn audio(&mut self, samples: &[i16]);
    fn poll_input(&mut self);
    fn input(&self, port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16;
    fn geometry_changed(&mut self, geometry: Geometry);
    fn timing_changed(&mut self, timing: Timing);
    /// The core sets the strength of one motor of the controller of `port`;
    /// whether the controller can vibrate.
    fn set_rumble(&mut self, port: c_uint, effect: RumbleEffect, strength: u16) -> bool;
    /// The game turned its console off. The core is not run again.
    fn powered_off(&mut self);
}

/// The disc drive a core emulates. Discs count from 1.
pub trait Drive {
    /// How many discs the game has; 0 when the core changes none.
    fn discs(&mut self) -> u32;
    /// The disc in the drive.
    fn disc(&mut self) -> u32;
    /// Opens the lid and takes the disc out; whether the core did.
    fn open(&mut self) -> bool;
    /// Puts `disc` in the drive and closes the lid; whether the disc can be read. If it
    /// cannot, the lid stays open.
    fn close(&mut self, disc: u32) -> bool;
}

/// The motor a core drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RumbleEffect {
    /// The heavy motor.
    Strong,
    /// The light motor.
    Weak,
}

impl RumbleEffect {
    fn from_raw(value: c_uint) -> Option<RumbleEffect> {
        match value {
            ffi::RUMBLE_STRONG => Some(RumbleEffect::Strong),
            ffi::RUMBLE_WEAK => Some(RumbleEffect::Weak),
            _ => None,
        }
    }
}

/// Memory regions a core exposes to the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Memory {
    /// The game's save medium.
    SaveRam,
    /// A cartridge's real-time clock.
    Rtc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// 16 bits, `0RRRRRGGGGGBBBBB`; libretro's default.
    Xrgb1555,
    /// 32 bits, `XXXXXXXXRRRRRRRRGGGGGGGGBBBBBBBB` in native order.
    Xrgb8888,
    /// 16 bits, `RRRRRGGGGGGBBBBB`.
    Rgb565,
}

impl PixelFormat {
    fn from_raw(value: c_uint) -> Option<PixelFormat> {
        match value {
            ffi::PIXEL_FORMAT_0RGB1555 => Some(PixelFormat::Xrgb1555),
            ffi::PIXEL_FORMAT_XRGB8888 => Some(PixelFormat::Xrgb8888),
            ffi::PIXEL_FORMAT_RGB565 => Some(PixelFormat::Rgb565),
            _ => None,
        }
    }

    pub fn bytes_per_pixel(self) -> usize {
        match self {
            PixelFormat::Xrgb8888 => 4,
            PixelFormat::Xrgb1555 | PixelFormat::Rgb565 => 2,
        }
    }
}

/// How a core hands its frames over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameFormat {
    /// In memory, as a [`Frame`].
    Memory(PixelFormat),
    /// Drawn with the GPU, as a [`HardwareFrame`].
    Gpu,
}

/// One video frame, borrowed from the core for the duration of the callback.
pub struct Frame<'a> {
    pub pixels: &'a [u8],
    pub width: u32,
    pub height: u32,
    /// Bytes from one row to the next.
    pub pitch: usize,
    pub format: PixelFormat,
}

impl<'a> Frame<'a> {
    /// The part of the frame that starts at (`x`, `y`), of `width` x `height`
    /// pixels; `None` when it is empty or not within the frame.
    pub fn region(&self, x: u32, y: u32, width: u32, height: u32) -> Option<Frame<'a>> {
        if x.checked_add(width)? > self.width || y.checked_add(height)? > self.height {
            return None;
        }
        let row = usize::try_from(y).ok()?.checked_mul(self.pitch)?;
        let start = row + usize::try_from(x).ok()? * self.format.bytes_per_pixel();
        let len = Frame::byte_len(self.format, width, height, self.pitch)?;
        Some(Frame {
            pixels: self.pixels.get(start..start.checked_add(len)?)?,
            width,
            height,
            ..*self
        })
    }

    /// Whether every pixel has the same value.
    pub fn is_one_colour(&self) -> bool {
        let pixel = self.format.bytes_per_pixel();
        let first = &self.pixels[..pixel];
        self.pixels
            .chunks(self.pitch)
            .flat_map(|row| row[..self.width as usize * pixel].chunks_exact(pixel))
            .all(|other| other == first)
    }

    /// Bytes a frame spans, from its first pixel to the end of its last
    /// row; `None` when the description is inconsistent.
    fn byte_len(format: PixelFormat, width: c_uint, height: c_uint, pitch: usize) -> Option<usize> {
        let row = usize::try_from(width)
            .ok()?
            .checked_mul(format.bytes_per_pixel())?;
        if height == 0 || row == 0 || pitch < row {
            return None;
        }
        pitch
            .checked_mul(usize::try_from(height).ok()? - 1)?
            .checked_add(row)
    }
}

/// The size of the picture and its intended display aspect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub width: u32,
    pub height: u32,
    pub max_width: u32,
    pub max_height: u32,
    /// Display aspect ratio of the `width` x `height` picture.
    pub aspect: f32,
}

impl From<ffi::GameGeometry> for Geometry {
    fn from(g: ffi::GameGeometry) -> Geometry {
        let square = if g.base_height == 0 {
            1.0
        } else {
            g.base_width as f32 / g.base_height as f32
        };
        Geometry {
            width: g.base_width,
            height: g.base_height,
            max_width: g.max_width,
            max_height: g.max_height,
            // libretro: a non-positive ratio means square pixels.
            aspect: if g.aspect_ratio > 0.0 {
                g.aspect_ratio
            } else {
                square
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    pub fps: f64,
    pub sample_rate: f64,
}

impl From<ffi::SystemTiming> for Timing {
    fn from(t: ffi::SystemTiming) -> Timing {
        Timing {
            fps: t.fps,
            sample_rate: t.sample_rate,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_ends_with_its_last_row_not_its_pitch() {
        assert_eq!(
            Frame::byte_len(PixelFormat::Rgb565, 240, 160, 512),
            Some(512 * 159 + 480)
        );
        assert_eq!(Frame::byte_len(PixelFormat::Xrgb8888, 4, 1, 16), Some(16));
    }

    #[test]
    fn inconsistent_frames_are_refused() {
        assert_eq!(Frame::byte_len(PixelFormat::Rgb565, 240, 160, 100), None);
        assert_eq!(Frame::byte_len(PixelFormat::Rgb565, 240, 0, 480), None);
        assert_eq!(Frame::byte_len(PixelFormat::Rgb565, 0, 160, 480), None);
    }

    #[test]
    fn a_frame_of_one_colour_is_told_whatever_its_padding() {
        let mut pixels = [0xff; 28];
        pixels[8..10].fill(0);
        let one_colour = |pixels: &[u8]| {
            Frame {
                pixels,
                width: 4,
                height: 3,
                pitch: 10,
                format: PixelFormat::Rgb565,
            }
            .is_one_colour()
        };
        assert!(one_colour(&pixels));
        pixels[27] = 0;
        assert!(!one_colour(&pixels));
    }

    #[test]
    fn a_region_starts_at_its_first_pixel_and_keeps_the_pitch() {
        let pixels: Vec<u8> = (0..60).collect();
        let frame = Frame {
            pixels: &pixels,
            width: 4,
            height: 6,
            pitch: 10,
            format: PixelFormat::Rgb565,
        };
        let region = frame.region(1, 2, 3, 4);
        assert!(region.is_some_and(|region| {
            region.pixels == &pixels[22..58]
                && (region.width, region.height, region.pitch) == (3, 4, 10)
        }));
        for (x, y, width, height) in [
            (2, 0, 3, 1),
            (0, 3, 1, 4),
            (0, 0, 0, 1),
            (u32::MAX, 0, 1, 1),
        ] {
            assert!(frame.region(x, y, width, height).is_none());
        }
    }

    #[test]
    fn rumble_effects_follow_libretro_h() {
        assert_eq!(RumbleEffect::from_raw(0), Some(RumbleEffect::Strong));
        assert_eq!(RumbleEffect::from_raw(1), Some(RumbleEffect::Weak));
        assert_eq!(RumbleEffect::from_raw(2), None);
    }

    #[test]
    fn a_zero_aspect_means_square_pixels() {
        let geometry = |aspect_ratio| {
            Geometry::from(ffi::GameGeometry {
                base_width: 256,
                base_height: 224,
                max_width: 256,
                max_height: 224,
                aspect_ratio,
            })
        };
        assert!((geometry(0.0).aspect - 256.0 / 224.0).abs() < 1e-6);
        assert!((geometry(4.0 / 3.0).aspect - 4.0 / 3.0).abs() < 1e-6);
    }
}
