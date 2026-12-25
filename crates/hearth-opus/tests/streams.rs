//! Streams that go through libopus and back.

use std::f64::consts::TAU;

use hearth_opus::{CHANNELS, DELAY, Decoder, Encoder, Length, RATE};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const LEFT: f64 = 440.0;
const RIGHT: f64 = 1000.0;
const LEVEL: f64 = 0.25;
/// What PipeWire gives in one cycle, which is no whole number of packets.
const BLOCK: usize = 256;

fn tone(frequency: f64, frame: usize) -> f64 {
    LEVEL * (TAU * frequency * frame as f64 / RATE as f64).sin()
}

fn tones(frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|frame| [tone(LEFT, frame) as f32, tone(RIGHT, frame) as f32])
        .collect()
}

fn encode(encoder: &mut Encoder, sound: &[f32]) -> hearth_opus::Result<Vec<Vec<u8>>> {
    let mut packets = Vec::new();
    for block in sound.chunks(BLOCK * CHANNELS) {
        encoder.push(block);
        while let Some(packet) = encoder.packet()? {
            packets.push(packet.to_vec());
        }
    }
    Ok(packets)
}

/// The energy of what differs from the tones, over that of the tones, in decibels, in the
/// frames of `sound` from `from` to `to`.
fn error(sound: &[f32], from: usize, to: usize) -> f64 {
    let (mut wrong, mut right) = (0.0, 0.0);
    for frame in from..to {
        for (channel, frequency) in [LEFT, RIGHT].into_iter().enumerate() {
            let expected = tone(frequency, frame - DELAY);
            wrong += (f64::from(sound[frame * CHANNELS + channel]) - expected).powi(2);
            right += expected.powi(2);
        }
    }
    10.0 * (wrong / right).log10()
}

#[test]
fn both_channels_come_out_as_they_went_in_after_the_delay() -> TestResult {
    for length in [Length::Ms5, Length::Ms10] {
        let mut encoder = Encoder::new(length, 128_000)?;
        let mut decoder = Decoder::new()?;
        let sound = tones(RATE);
        let packets = encode(&mut encoder, &sound)?;
        assert_eq!(packets.len(), RATE / length.frames());
        assert_eq!(encoder.waiting(), 0);
        let mut decoded = Vec::new();
        for packet in &packets {
            let samples = decoder.decode(packet)?;
            assert_eq!(samples.len(), length.frames() * CHANNELS);
            decoded.extend_from_slice(samples);
        }
        let error = error(&decoded, RATE / 10, RATE);
        let bytes: usize = packets.iter().map(Vec::len).sum();
        println!("{length:?}: {error:.1} dB, {} bit/s", bytes * 8);
        assert!(error < -25.0, "{length:?}: {error:.1} dB");
        assert!((110_000..146_000).contains(&(bytes * 8)), "{bytes} bytes");
    }
    Ok(())
}

#[test]
fn a_lost_packet_is_concealed() -> TestResult {
    for length in [Length::Ms5, Length::Ms10] {
        let mut encoder = Encoder::new(length, 128_000)?;
        encoder.set_loss(10)?;
        let mut decoder = Decoder::new()?;
        let packets = encode(&mut encoder, &tones(RATE))?;
        let lost = packets.len() / 2;
        let mut decoded = Vec::new();
        for (number, packet) in packets.iter().enumerate() {
            let samples = if number == lost {
                decoder.conceal()?
            } else {
                decoder.decode(packet)?
            };
            assert_eq!(samples.len(), length.frames() * CHANNELS);
            decoded.extend_from_slice(samples);
        }
        let frames = length.frames();
        let hole = error(&decoded, lost * frames, (lost + 1) * frames);
        // The tones go on: silence would be at 0 dB.
        println!("{length:?}: {hole:.1} dB while concealed");
        assert!(hole < -6.0, "{length:?}: {hole:.1} dB while concealed");
        let after = lost * frames + RATE / 10;
        let recovered = error(&decoded, after, RATE);
        println!("{length:?}: {recovered:.1} dB 100 ms later");
        assert!(recovered < -20.0, "{length:?}: {recovered:.1} dB after");
    }
    Ok(())
}

#[test]
fn a_loss_that_lasts_fades_out() -> TestResult {
    let mut encoder = Encoder::new(Length::Ms10, 128_000)?;
    let mut decoder = Decoder::new()?;
    let packets = encode(&mut encoder, &tones(RATE / 2))?;
    for packet in &packets {
        decoder.decode(packet)?;
    }
    let mut last = 0.0;
    for lost in 0..50 {
        let samples = decoder.conceal()?;
        // No step where the silence begins.
        assert!(
            lost < 8 || (samples[0] - last).abs() < 0.01,
            "packet {lost}"
        );
        assert!(lost < 8 || samples.iter().all(|sample| *sample == 0.0));
        last = samples[samples.len() - CHANNELS];
    }
    let samples = decoder.decode(&packets[0])?;
    assert!(samples.iter().any(|sample| *sample != 0.0));
    Ok(())
}

#[test]
fn what_waits_is_told_and_forgotten() -> TestResult {
    let mut encoder = Encoder::new(Length::Ms5, 96_000)?;
    encoder.push(&tones(BLOCK));
    assert!(encoder.packet()?.is_some());
    assert!(encoder.packet()?.is_none());
    assert_eq!(encoder.waiting(), BLOCK - Length::Ms5.frames());
    encoder.clear();
    assert_eq!(encoder.waiting(), 0);
    Ok(())
}

#[test]
fn a_packet_that_is_none_is_refused() -> TestResult {
    let mut decoder = Decoder::new()?;
    assert!(decoder.decode(&[]).is_err());
    // It says that it holds frames of its own lengths, and ends there.
    assert!(decoder.decode(&[0xff]).is_err());
    let mut encoder = Encoder::new(Length::Ms5, 128_000)?;
    let packets = encode(&mut encoder, &tones(RATE / 10))?;
    assert_eq!(
        decoder.decode(&packets[0])?.len(),
        Length::Ms5.frames() * CHANNELS
    );
    Ok(())
}

/// Encoding and decoding may be on threads of their own.
#[test]
fn both_can_move_to_a_thread() {
    fn is_send<T: Send>() {}
    is_send::<Encoder>();
    is_send::<Decoder>();
}
