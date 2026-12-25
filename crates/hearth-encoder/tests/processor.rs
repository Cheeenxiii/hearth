//! What the processor encodes, by the stream alone.

mod scene;

use std::fs::File;
use std::os::fd::AsFd as _;
use std::time::Duration;

use anyhow::Result;
use hearth_encoder::{Codec, Encoded, Encoder, Error, GpuPlane, GpuSource, Keys, Settings, Source};

const SETTINGS: Settings = Settings {
    codec: Codec::H264,
    size: (640, 360),
    rate: 30,
    bit_rate: 2_000_000,
    keys: Keys::OnDemand,
};

/// Encodes the pictures of these numbers, at the rate of the settings.
fn film(
    encoder: &mut Encoder,
    settings: &Settings,
    numbers: std::ops::Range<usize>,
) -> Result<Vec<Encoded>> {
    numbers
        .map(|number| {
            let picture = scene::draw(settings.size, number);
            let source = Source::Memory {
                pixels: &picture.pixels,
                pitch: picture.pitch,
            };
            let time = Duration::from_secs(1) * number as u32 / settings.rate;
            Ok(encoder.encode(&source, time, false)?)
        })
        .collect()
}

fn keys(pictures: &[Encoded]) -> Vec<usize> {
    let keys = pictures
        .iter()
        .enumerate()
        .filter(|(_, picture)| picture.key);
    keys.map(|(number, _)| number).collect()
}

fn bits_a_second(pictures: &[Encoded]) -> f64 {
    let bytes: usize = pictures.iter().map(|picture| picture.data.len()).sum();
    8.0 * bytes as f64 * f64::from(SETTINGS.rate) / pictures.len() as f64
}

#[test]
fn key_pictures_come_at_the_interval_and_no_other() -> Result<()> {
    let mut encoder = Encoder::new(&SETTINGS, None)?;
    assert_eq!(keys(&film(&mut encoder, &SETTINGS, 0..100)?), [0]);

    let settings = Settings {
        keys: Keys::Every(Duration::from_secs(1)),
        ..SETTINGS
    };
    let mut encoder = Encoder::new(&settings, None)?;
    assert_eq!(
        keys(&film(&mut encoder, &settings, 0..100)?),
        [0, 30, 60, 90]
    );
    Ok(())
}

#[test]
fn the_stream_keeps_to_its_bit_rate_and_follows_a_new_one() -> Result<()> {
    let mut encoder = Encoder::new(&SETTINGS, None)?;
    film(&mut encoder, &SETTINGS, 0..30)?;
    let near = |pictures: &[Encoded], bit_rate: u32| {
        let ratio = bits_a_second(pictures) / f64::from(bit_rate);
        assert!((0.8..1.2).contains(&ratio), "{ratio} times {bit_rate}");
    };
    near(&film(&mut encoder, &SETTINGS, 30..120)?, SETTINGS.bit_rate);
    let mut last = 120;
    for bit_rate in [600_000, 4_000_000] {
        encoder.set_bit_rate(bit_rate)?;
        let pictures = film(&mut encoder, &SETTINGS, last..last + 120)?;
        near(&pictures[30..], bit_rate);
        assert!(keys(&pictures).is_empty(), "the stream started again");
        last += 120;
    }

    // More than the level that the encoder chose for the size allows, and than it can use.
    encoder.set_bit_rate(15_000_000)?;
    let pictures = film(&mut encoder, &SETTINGS, last..last + 30)?;
    assert!(keys(&pictures).is_empty(), "the stream started again");
    Ok(())
}

#[test]
fn what_cannot_be_encoded_is_refused() -> Result<()> {
    let refused = |settings: Settings| Encoder::new(&settings, None).err();
    for size in [
        (641, 360),
        (640, 361),
        (0, 360),
        (640, 0),
        (3842, 2160),
        (2162, 2162),
    ] {
        let error = refused(Settings { size, ..SETTINGS });
        assert!(
            matches!(error, Some(Error::Size(..))),
            "{size:?}: {error:?}"
        );
    }
    let other = [
        Settings {
            codec: Codec::Hevc,
            ..SETTINGS
        },
        Settings {
            rate: 120,
            ..SETTINGS
        },
        Settings {
            rate: 0,
            ..SETTINGS
        },
    ];
    for settings in other {
        let error = refused(settings);
        assert!(matches!(error, Some(Error::NotOnProcessor)), "{error:?}");
    }

    let mut encoder = Encoder::new(&SETTINGS, None)?;
    let picture = scene::draw(SETTINGS.size, 0);
    let mut encode = |source| encoder.encode(&source, Duration::ZERO, false).err();
    let last_line = picture.pitch * 359 + 4 * 640;
    for (length, pitch) in [(last_line - 1, picture.pitch), (last_line, 4 * 640 - 1)] {
        let error = encode(Source::Memory {
            pixels: &picture.pixels[..length],
            pitch,
        });
        assert!(matches!(error, Some(Error::Source)), "{error:?}");
    }
    let buffer = File::open("/dev/null")?;
    let error = encode(Source::Gpu(GpuSource {
        buffer: buffer.as_fd(),
        format: u32::from_le_bytes(*b"XR24"),
        modifier: 0,
        planes: &[GpuPlane {
            offset: 0,
            pitch: 4 * 640,
        }],
    }));
    assert!(matches!(error, Some(Error::NotOnProcessor)), "{error:?}");
    let error = encode(Source::Memory {
        pixels: &picture.pixels[..last_line],
        pitch: picture.pitch,
    });
    assert!(error.is_none(), "{error:?}");
    Ok(())
}
