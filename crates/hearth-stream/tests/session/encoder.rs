//! A game that moves, encoded in H.264 as the console does.

use std::ffi::c_void;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use hearth_stream::Picture;
use openh264::OpenH264API;
use openh264::decoder::{Decoder, DecoderConfig};
use openh264::encoder::{
    BitRate, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod, Level, Profile,
    RateControlMode,
};
use openh264::formats::{YUVBuffer, YUVSource};
use openh264_sys2::{
    ENCODER_OPTION_BITRATE, ENCODER_OPTION_MAX_BITRATE, SBitrateInfo, SPATIAL_LAYER_0,
};

pub const WIDTH: usize = 640;
pub const HEIGHT: usize = 360;
/// Between two pictures.
pub const PERIOD: Duration = Duration::from_nanos(1_000_000_000 / 60);

/// More than any rate that is asked for.
const FASTEST: u32 = 50_000_000;

pub struct Game {
    encoder: Encoder,
    drawn: usize,
}

impl Game {
    pub fn new(rate: u32) -> Result<Self> {
        let configuration = EncoderConfig::new()
            .bitrate(BitRate::from_bps(rate))
            .max_frame_rate(FrameRate::from_hz(60.0))
            .rate_control_mode(RateControlMode::Bitrate)
            .skip_frames(false)
            .scene_change_detect(false)
            .intra_frame_period(IntraFramePeriod::from_num_frames(0))
            .profile(Profile::Baseline)
            .level(Level::Level_5_1)
            .num_threads(1);
        let encoder = Encoder::with_api_config(OpenH264API::from_source(), configuration)?;
        Ok(Self { encoder, drawn: 0 })
    }

    /// The next picture, drawn at `time`.
    pub fn picture(&mut self, time: Duration, whole: bool) -> Result<Picture> {
        if whole && self.drawn > 0 {
            self.encoder.force_intra_frame();
        }
        let encoded = self.encoder.encode(&draw(self.drawn, time))?;
        self.drawn += 1;
        Ok(Picture {
            whole: encoded.frame_type() == FrameType::IDR,
            data: encoded.to_vec().into(),
            time,
        })
    }

    pub fn set_rate(&mut self, rate: u32) -> Result<()> {
        // The encoder takes its options once it has the size of the pictures.
        ensure!(self.drawn > 0, "nothing is encoded yet");
        for (name, rate) in [
            (ENCODER_OPTION_MAX_BITRATE, FASTEST),
            (ENCODER_OPTION_BITRATE, rate),
        ] {
            let mut option = SBitrateInfo {
                iLayer: SPATIAL_LAYER_0,
                iBitrate: rate.try_into()?,
            };
            // SAFETY: the option is the one that this structure is for, and it outlives the call.
            #[expect(unsafe_code, reason = "the encoder's crate has no call for it")]
            let refused = unsafe {
                let option = (&raw mut option).cast::<c_void>();
                self.encoder.raw_api().set_option(name, option)
            };
            ensure!(refused == 0, "the encoder refuses {rate} bits of a second");
        }
        Ok(())
    }
}

/// A pattern that slides over another one, with some noise, so that each picture costs bits.
/// Above it, sixteen squares are the bits of its time in milliseconds, the highest first.
fn draw(number: usize, time: Duration) -> YUVBuffer {
    let mark = time.as_millis() as u16;
    let mut noise = number as u32 * 7919 + 1;
    let mut bytes = Vec::with_capacity(WIDTH * HEIGHT * 3 / 2);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            if y < WIDTH / 16 {
                let bit = mark >> (15 - x / (WIDTH / 16)) & 1;
                bytes.push(if bit == 1 { 235 } else { 16 });
                continue;
            }
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let ground = (x / 16 + y / 16) % 2 * 60;
            let ball = ((x + number * 5) % WIDTH / 40 + y / 40) % 3 * 40;
            bytes.push((40 + ground + ball + (noise >> 28) as usize) as u8);
        }
    }
    bytes.resize(WIDTH * HEIGHT * 3 / 2, 128);
    YUVBuffer::from_vec(bytes, WIDTH, HEIGHT)
}

/// A decoder that hides nothing: a picture that refers to a missing one is an error.
pub struct Screen(Decoder);

impl Screen {
    pub fn new() -> Result<Self> {
        let api = OpenH264API::from_source();
        Ok(Self(Decoder::with_api_config(api, DecoderConfig::new())?))
    }

    /// What is shown: the brightness of each point.
    pub fn show(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        let picture = self.0.decode(data)?.context("no picture came out")?;
        let (stride, _, _) = picture.strides();
        let rows = picture.y().chunks(stride).take(HEIGHT);
        Ok(rows.flat_map(|row| &row[..WIDTH]).copied().collect())
    }
}
