//! Clips: H.264 pictures and AAC sound in an MP4 file, written and read here alone.
//!
//! The pictures come as an encoder gives them, in the byte stream format of H.264 (Annex B),
//! without pictures that depend on later ones. The sound is AAC-LC, stereo, at 48 kHz.

mod h264;
mod read;
mod write;

use std::sync::Arc;
use std::time::Duration;

pub(crate) use h264::Picture;
pub use h264::VideoFormat;
pub use read::{ClipPicture, ClipReader};

/// Samples of the sound in a second, for each of its two channels.
pub const SOUND_RATE: u32 = 48_000;
/// Samples that each packet of sound stands for.
pub const PACKET_SAMPLES: u32 = 1024;

/// Units of time of the pictures in a second.
const TICKS: u32 = 90_000;
/// The AudioSpecificConfig of the sound: AAC-LC, 48 kHz, stereo.
const SOUND_CONFIG: [u8; 2] = [0x11, 0x90];

/// A clip in memory, whole. It shares its pictures and its sound with the recording it was
/// cut from, so it takes next to no memory, and another thread can write it meanwhile.
#[derive(Debug, Clone)]
pub struct Clip {
    pub(crate) format: Arc<VideoFormat>,
    /// At least one. The first is a key picture, shown from the start.
    pub(crate) pictures: Vec<Timed>,
    /// In ticks, after the start of the last picture.
    pub(crate) length: u32,
    /// The packets, one after the other without a hole; none when the clip is silent.
    pub(crate) sound: Vec<Arc<[u8]>>,
    /// Samples at the head of the sound that come before the start of the clip. The decoder
    /// needs them, and nobody hears them.
    pub(crate) unheard: u32,
}

/// A picture and when it is shown, in ticks from the start of the clip.
#[derive(Debug, Clone)]
pub(crate) struct Timed {
    pub(crate) at: u32,
    pub(crate) picture: Picture,
}

impl Clip {
    pub fn duration(&self) -> Duration {
        duration(self.length)
    }

    /// Bytes of the pictures and the sound, nearly all that the file takes.
    pub fn size(&self) -> u64 {
        let pictures = self.pictures.iter().map(|timed| timed.picture.data.len());
        let sound = self.sound.iter().map(|packet| packet.len());
        pictures.chain(sound).map(|length| length as u64).sum()
    }
}

/// Ticks in `time`, to the nearest.
pub(crate) fn ticks(time: Duration) -> u32 {
    let ticks = (time.as_nanos() * u128::from(TICKS) + 500_000_000) / 1_000_000_000;
    u32::try_from(ticks).unwrap_or(u32::MAX)
}

/// To the nearest nanosecond, so that [`ticks`] leads back.
fn duration(ticks: u32) -> Duration {
    let rate = u64::from(TICKS);
    Duration::from_nanos((u64::from(ticks) * 1_000_000_000 + rate / 2) / rate)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::error::Error;
    use std::io::Cursor;
    use std::ops::Range;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::title::{find, of_mp4};

    type TestResult<T = ()> = Result<T, Box<dyn Error>>;

    /// Parameters of the high profile, in a stream.
    const PARAMETERS: &[u8] = b"\0\0\0\x01\x67\x64\0\x1f\xac\0\0\0\x01\x68\xee\x3c";
    const KEY_HEAD: usize = 4 + 5 + 4 + 3;

    pub(crate) fn format() -> TestResult<VideoFormat> {
        Ok(VideoFormat::new(1280, 720, PARAMETERS).ok_or("no parameters")?)
    }

    /// The stream of a picture that holds its `number`.
    pub(crate) fn stream(number: u16, is_key: bool) -> Vec<u8> {
        let [high, low] = number.to_be_bytes();
        let kind = if is_key { 0x65 } else { 0x41 };
        let slice = [0, 0, 0, 1, kind, 0x80 | high, low, 0x80];
        if is_key {
            [PARAMETERS, &slice].concat()
        } else {
            slice.to_vec()
        }
    }

    /// The number in a picture that was read.
    pub(crate) fn number(picture: &[u8]) -> Option<u16> {
        let (_, tail) = picture.split_last_chunk::<3>()?;
        Some(u16::from_be_bytes([tail[0] & 0x7f, tail[1]]))
    }

    /// Two seconds and a half, with pictures at `times` in ticks, a key one every third.
    fn clip(times: &[u32], packets: usize) -> TestResult<Clip> {
        let mut pictures = Vec::new();
        for (number, &at) in (0..).zip(times) {
            let picture = Picture::of_stream(&stream(number, number % 3 == 0));
            pictures.push(Timed {
                at,
                picture: picture.ok_or("no picture")?,
            });
        }
        Ok(Clip {
            format: Arc::new(format()?),
            pictures,
            length: 225_000,
            sound: (0..packets)
                .map(|number| vec![0x21, number as u8].into())
                .collect(),
            unheard: 1500,
        })
    }

    const TIMES: [u32; 7] = [0, 1500, 3000, 90_000, 90_001, 185_000, 200_000];

    fn written(clip: &Clip, title: &str) -> TestResult<Vec<u8>> {
        let mut file = Vec::new();
        let taken_at = UNIX_EPOCH + Duration::from_secs(1_798_238_419);
        clip.write(title, taken_at, &mut file)?;
        Ok(file)
    }

    #[test]
    fn a_clip_is_read_as_it_was_written() -> TestResult {
        let clip = clip(&TIMES, 119)?;
        assert_eq!(clip.duration(), Duration::from_millis(2500));
        let file = written(&clip, "Pokémon")?;
        let mut reader = ClipReader::open(Cursor::new(&file))?;
        assert_eq!(*reader.format(), format()?);
        assert_eq!(reader.duration(), clip.duration());
        let mut buffer = Vec::new();
        for (index, &at) in TIMES.iter().enumerate() {
            let is_key = index % 3 == 0;
            let time = duration(at);
            assert_eq!(reader.pictures()[index], ClipPicture { time, is_key });
            assert!(reader.read_picture(index, &mut buffer)?);
            assert_eq!(buffer, stream(index as u16, is_key));
        }
        assert_eq!(reader.pictures().len(), TIMES.len());
        assert!(!reader.read_picture(TIMES.len(), &mut buffer)?);
        assert!(buffer.is_empty());

        assert_eq!(reader.packets(), 119);
        assert_eq!(reader.packet_position(0), -1500);
        assert_eq!(reader.packet_position(2), 548);
        for index in 0..119 {
            assert!(reader.read_packet(index, &mut buffer)?);
            assert_eq!(buffer, [0x21, index as u8]);
        }
        assert!(!reader.read_packet(119, &mut buffer)?);
        Ok(())
    }

    #[test]
    fn a_player_can_start_anywhere() -> TestResult {
        let file = written(&clip(&TIMES, 119)?, "")?;
        let reader = ClipReader::open(Cursor::new(file))?;
        for (ticks, picture, packet) in [
            (0, 0, 0),
            (89_999, 0, 47),
            (90_000, 3, 47),
            (199_999, 3, 104),
            (200_000, 6, 104),
            (u32::MAX, 6, 118),
        ] {
            assert_eq!(reader.key_before(duration(ticks)), picture, "{ticks}");
            assert_eq!(reader.packet_before(duration(ticks)), packet, "{ticks}");
        }
        Ok(())
    }

    #[test]
    fn a_clip_can_be_silent() -> TestResult {
        let file = written(&clip(&[0], 0)?, "A")?;
        let mut reader = ClipReader::open(Cursor::new(file))?;
        assert_eq!(reader.packets(), 0);
        assert_eq!(reader.packet_before(Duration::from_secs(1)), 0);
        assert!(!reader.read_packet(0, &mut Vec::new())?);
        assert_eq!(reader.duration(), Duration::from_millis(2500));
        Ok(())
    }

    fn found(file: &[u8], kind: &[u8; 4]) -> TestResult<Range<u64>> {
        let found = find(&mut Cursor::new(file), 0..file.len() as u64, kind)?;
        Ok(found.ok_or("no such box")?)
    }

    #[test]
    fn the_index_comes_first_with_the_title() -> TestResult {
        let clip = clip(&TIMES, 119)?;
        let long = "é".repeat(4000);
        for (title, expected) in [("Zelda: é", "Zelda: é"), (&long, &long[..4096]), ("", "")] {
            let file = written(&clip, title)?;
            assert!(found(&file, b"moov")?.end < found(&file, b"mdat")?.start);
            assert_eq!(found(&file, b"mdat")?.end, file.len() as u64);
            assert_eq!(of_mp4(Cursor::new(file))?.as_deref(), Some(expected));
        }
        Ok(())
    }

    #[test]
    fn dates_that_need_more_room_are_written_too() -> TestResult {
        let clip = clip(&TIMES, 119)?;
        let seconds = 4_102_444_800;
        let mut file = Vec::new();
        clip.write("", UNIX_EPOCH + Duration::from_secs(seconds), &mut file)?;
        // The date is that of the first header of the index.
        let movie = found(&file, b"moov")?.start as usize;
        let date = (seconds + 2_082_844_800).to_be_bytes();
        assert_eq!(
            file[movie + 8..movie + 20],
            [&[1, 0, 0, 0], &date[..]].concat()
        );
        assert_eq!(ClipReader::open(Cursor::new(&file))?.packets(), 119);
        clip.write(
            "",
            SystemTime::UNIX_EPOCH - Duration::from_secs(1),
            Vec::new(),
        )?;
        Ok(())
    }

    /// Reads all that a damaged file gives. Only that it ends, without a panic, counts.
    fn read_all(file: &[u8]) {
        let _ = of_mp4(Cursor::new(file));
        let Ok(mut reader) = ClipReader::open(Cursor::new(file)) else {
            return;
        };
        let mut buffer = Vec::new();
        for index in 0..=reader.pictures().len() {
            let _ = reader.read_picture(index, &mut buffer);
            assert!(buffer.len() <= file.len() + KEY_HEAD);
        }
        for index in 0..=reader.packets() {
            let _ = reader.read_packet(index, &mut buffer);
        }
        let end = reader.duration();
        assert!(reader.key_before(end) < reader.pictures().len());
        assert!(reader.packet_before(end) <= reader.packets());
    }

    #[test]
    fn a_damaged_clip_never_ends_the_program() -> TestResult {
        let file = written(&clip(&TIMES, 119)?, "Zelda")?;
        for length in 0..file.len() {
            assert!(ClipReader::open(Cursor::new(&file[..length])).is_err());
            read_all(&file[..length]);
        }
        let mut damaged = file.clone();
        for at in 0..file.len() {
            let flips = (0..8).map(|bit| file[at] ^ (1 << bit));
            for value in flips.chain([0, 1, 0x7f, 0xff]) {
                damaged[at] = value;
                read_all(&damaged);
            }
            damaged[at] = file[at];
        }
        for at in 0..file.len() - 3 {
            for value in [0, 1, 0x7fff_ffff, u32::MAX] {
                damaged[at..at + 4].copy_from_slice(&value.to_be_bytes());
                read_all(&damaged);
            }
            damaged[at..at + 4].copy_from_slice(&file[at..at + 4]);
        }
        Ok(())
    }

    #[test]
    fn ticks_lead_back_to_themselves() {
        for value in (0..100).chain(2_699_900..2_700_100) {
            assert_eq!(ticks(duration(value)), value);
        }
        assert_eq!(ticks(Duration::from_secs(30)), 30 * TICKS);
        assert_eq!(ticks(Duration::MAX), u32::MAX);
    }
}
