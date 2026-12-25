//! What comes out of the encoder, seen by the decoder of a console.

mod scene;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use hearth_decoder::{Decoder, Picture, Planes};
use hearth_encoder::{Codec, Encoded, Encoder, Gpu, Keys, Library, Settings, Source};

fn library() -> Result<Arc<Library>> {
    let directory = std::env::var_os("HEARTH_LIBRARIES_DIR").context("HEARTH_LIBRARIES_DIR")?;
    let path = PathBuf::from(directory).join("libavcodec.so");
    Ok(Arc::new(Library::load(&path)?))
}

fn settings(size: (u32, u32), bit_rate: u32) -> Settings {
    Settings {
        codec: Codec::H264,
        size,
        rate: 60,
        bit_rate,
        keys: Keys::OnDemand,
    }
}

fn encode(encoder: &mut Encoder, picture: &scene::Picture, key: bool) -> Result<Encoded> {
    let source = Source::Memory {
        pixels: &picture.pixels,
        pitch: picture.pitch,
    };
    Ok(encoder.encode(&source, Duration::ZERO, key)?)
}

/// The samples of a decoded picture, without what follows its lines.
fn samples(picture: &Picture) -> Result<[Vec<u8>; 3]> {
    let Planes::Memory(planes) = picture.planes()? else {
        bail!("no GPU decodes here");
    };
    let width = picture.size().0 as usize;
    let mut widths = [width, width / 2, width / 2].into_iter();
    Ok(planes.map(|plane| {
        let width = widths.next().unwrap_or(0);
        let lines = plane.samples.chunks(plane.pitch);
        lines.flat_map(|line| &line[..width]).copied().collect()
    }))
}

/// What the samples of a drawn picture have to be: Y, U and V, by the formulas of BT.709 and nothing else. A sample of U and V is at the
/// left one of its two pixels, between its two lines.
fn drawn_samples(drawn: &scene::Picture, (width, height): (u32, u32)) -> [Vec<f64>; 3] {
    let (width, height) = (width as usize, height as usize);
    let at = |x: usize, y: usize| {
        let pixel = &drawn.pixels[y * drawn.pitch + 4 * x..];
        [2, 1, 0].map(|channel| f64::from(pixel[channel]) / 255.0)
    };
    let light = |[r, g, b]: [f64; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let mut samples = [Vec::new(), Vec::new(), Vec::new()];
    for y in 0..height {
        for x in 0..width {
            samples[0].push(16.0 + 219.0 * light(at(x, y)));
        }
    }
    for y in (0..height).step_by(2) {
        for x in (0..width).step_by(2) {
            let around = [(x.saturating_sub(1), 1.0), (x, 2.0), (x + 1, 1.0)];
            let mut mean = [0.0; 3];
            for (x, weight) in around {
                for line in [y, y + 1] {
                    for (mean, value) in mean.iter_mut().zip(at(x, line)) {
                        *mean += weight * value / 8.0;
                    }
                }
            }
            let light = light(mean);
            samples[1].push(128.0 + 224.0 * (mean[2] - light) / 1.8556);
            samples[2].push(128.0 + 224.0 * (mean[0] - light) / 1.5748);
        }
    }
    samples
}

/// How close they are, in decibels: 40 is hard to tell apart.
fn likeness(decoded: &[u8], drawn: &[f64]) -> f64 {
    assert_eq!(decoded.len(), drawn.len());
    let squares = decoded.iter().zip(drawn);
    let sum: f64 = squares
        .map(|(&is, was)| (f64::from(is) - was).powi(2))
        .sum();
    10.0 * (255.0_f64.powi(2) * drawn.len() as f64 / sum).log10()
}

/// Encodes and decodes a moving scene, and checks each picture against what was drawn.
fn play(library: &Arc<Library>, settings: &Settings, pictures: usize) -> Result<()> {
    let mut encoder = Encoder::new(settings, None)?;
    let mut decoder = Decoder::new(library, Codec::H264, None)?;
    for number in 0..pictures {
        let drawn = scene::draw(settings.size, number);
        let encoded = encode(&mut encoder, &drawn, false)?;
        ensure!(encoded.key == (number == 0), "picture {number}");
        let decoded = decoder.decode(&encoded.data)?;
        ensure!(decoded.size() == settings.size, "{:?}", decoded.size());
        let decoded = samples(&decoded)?;

        let likenesses: Vec<_> = decoded
            .iter()
            .zip(drawn_samples(&drawn, settings.size))
            .map(|(decoded, drawn)| likeness(decoded, &drawn))
            .collect();
        ensure!(
            likenesses.iter().all(|&likeness| likeness > 36.0),
            "picture {number} of {:?}: {likenesses:?}",
            settings.size
        );
        for (index, (_, colour)) in scene::COLOURS.iter().enumerate() {
            let x = scene::SQUARE * index + scene::SQUARE / 2;
            let y = scene::SQUARE / 2;
            let width = settings.size.0 as usize;
            let is = [
                decoded[0][y * width + x],
                decoded[1][y / 2 * (width / 2) + x / 2],
                decoded[2][y / 2 * (width / 2) + x / 2],
            ];
            let close = is
                .iter()
                .zip(colour)
                .all(|(is, was)| is.abs_diff(*was) <= 3);
            ensure!(close, "square {index} is {is:?}");
        }
    }
    Ok(())
}

#[test]
fn a_moving_scene_comes_out_as_it_was_drawn() -> Result<()> {
    let library = library()?;
    play(&library, &settings((1280, 720), 10_000_000), 40)?;
    // Neither way a multiple of the blocks of 16 pixels, nor the half of one of 4.
    play(&library, &settings((854, 482), 6_000_000), 20)
}

#[test]
fn several_streams_are_encoded_at_once() -> Result<()> {
    let library = library()?;
    std::thread::scope(|scope| {
        let streams = [
            settings((1920, 1080), 20_000_000),
            settings((1280, 720), 10_000_000),
            settings((640, 360), 4_000_000),
        ];
        let library = &library;
        let playing = streams.map(|settings| scope.spawn(move || play(library, &settings, 15)));
        for stream in playing {
            stream
                .join()
                .map_err(|_| anyhow::anyhow!("a stream panicked"))??;
        }
        Ok(())
    })
}

#[test]
fn a_decoder_can_start_at_each_key_picture_and_no_other() -> Result<()> {
    const KEYS: [usize; 3] = [0, 7, 8];
    let library = library()?;
    let settings = settings((640, 360), 4_000_000);
    let mut encoder = Encoder::new(&settings, None)?;
    assert!(encoder.parameters().is_empty());
    let mut newcomer = None;
    for number in 0..15 {
        let drawn = scene::draw(settings.size, number);
        let encoded = encode(&mut encoder, &drawn, KEYS[1..].contains(&number))?;
        assert_eq!(encoded.key, KEYS.contains(&number), "picture {number}");

        let mut alone = Decoder::new(&library, Codec::H264, None)?;
        assert_eq!(alone.decode(&encoded.data).is_ok(), encoded.key);
        if encoded.key {
            assert!(encoded.data.starts_with(encoder.parameters()));
            assert!(encoder.parameters().len() > 8);
            newcomer = Some(Decoder::new(&library, Codec::H264, None)?);
        }
        let newcomer = newcomer.as_mut().context("no key picture yet")?;
        let decoded = samples(&newcomer.decode(&encoded.data)?)?;
        let [light, ..] = drawn_samples(&drawn, settings.size);
        let likeness = likeness(&decoded[0], &light);
        assert!(likeness > 36.0, "picture {number}: {likeness}");
    }
    Ok(())
}

#[test]
fn no_gpu_is_an_error() -> Result<()> {
    let library = library()?;
    for node in ["/dev/dri/none", "/dev/null"] {
        let error = Gpu::open(&library, Path::new(node)).err();
        assert!(error.is_some(), "{node} is a GPU");
    }
    Ok(())
}
