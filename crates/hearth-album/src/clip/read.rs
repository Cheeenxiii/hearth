//! Reading the files of clips. They are Hearth's own, so what Hearth never writes counts as
//! damage; and a storage can damage any byte, so nothing they say is taken for true.

use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::time::Duration;

use super::h264::{START_CODE, to_stream};
use super::{PACKET_SAMPLES, SOUND_CONFIG, SOUND_RATE, TICKS, VideoFormat, duration};
use crate::title::find;

/// Largest index of a clip, in bytes: several times that of the longest.
const MOVIE_LIMIT: u64 = 1 << 20;

/// A picture of the file of a clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipPicture {
    /// When it is shown, from the start of the clip.
    pub time: Duration,
    /// Whether decoding can start with it.
    pub is_key: bool,
}

/// The file of a clip, whose pictures and packets of sound are read one by one.
///
/// Anything wrong in the file is an error of the kind [`io::ErrorKind::InvalidData`].
#[derive(Debug)]
pub struct ClipReader<R> {
    file: R,
    format: VideoFormat,
    duration: Duration,
    /// At least one, in order; the first is a key picture.
    pictures: Vec<ClipPicture>,
    /// Where the pictures and the packets are in the file.
    picture_places: Vec<Range<u64>>,
    packet_places: Vec<Range<u64>>,
    /// Samples at the head of the sound that come before the start of the clip.
    unheard: u32,
}

impl<R: Read + Seek> ClipReader<R> {
    /// Reads the index of the clip.
    pub fn open(mut file: R) -> io::Result<Self> {
        let length = file.seek(SeekFrom::End(0))?;
        let movie = find(&mut file, 0..length, b"moov")?.ok_or_else(damaged)?;
        let size = movie.end - movie.start;
        if size > MOVIE_LIMIT {
            return Err(damaged());
        }
        file.seek(SeekFrom::Start(movie.start))?;
        let mut index = vec![0; size as usize];
        file.read_exact(&mut index)?;
        Index::read(&index, length)
            .ok_or_else(damaged)
            .map(|index| Self {
                file,
                format: index.format,
                duration: index.duration,
                pictures: index.pictures,
                picture_places: index.picture_places,
                packet_places: index.packet_places,
                unheard: index.unheard,
            })
    }

    pub fn format(&self) -> &VideoFormat {
        &self.format
    }

    pub fn duration(&self) -> Duration {
        self.duration
    }

    /// Every picture, in order. There is at least one, and the first is a key picture.
    pub fn pictures(&self) -> &[ClipPicture] {
        &self.pictures
    }

    /// The picture to decode first, to show that of `time`: the last key picture until then.
    pub fn key_before(&self, time: Duration) -> usize {
        let until = self
            .pictures
            .partition_point(|picture| picture.time <= time);
        self.pictures[..until]
            .iter()
            .rposition(|picture| picture.is_key)
            .unwrap_or(0)
    }

    /// Reads a picture into `buffer`, in the byte stream format of H.264, the parameters
    /// before it when it is a key picture. False when there are no more.
    pub fn read_picture(&mut self, index: usize, buffer: &mut Vec<u8>) -> io::Result<bool> {
        buffer.clear();
        let Some(place) = self.picture_places.get(index) else {
            return Ok(false);
        };
        if self.pictures[index].is_key {
            for unit in [&self.format.sequence, &self.format.picture] {
                buffer.extend(START_CODE);
                buffer.extend(unit);
            }
        }
        let start = buffer.len();
        read(&mut self.file, place, buffer)?;
        if to_stream(&mut buffer[start..]) {
            Ok(true)
        } else {
            Err(damaged())
        }
    }

    /// Packets of the sound; none when the clip is silent.
    pub fn packets(&self) -> usize {
        self.packet_places.len()
    }

    /// Where the sound of a packet starts, in samples from the start of the clip. What comes
    /// before the start is decoded, since the next packet needs it, but not heard.
    pub fn packet_position(&self, index: usize) -> i64 {
        index as i64 * i64::from(PACKET_SAMPLES) - i64::from(self.unheard)
    }

    /// The packet to decode first, to hear the sound of `time`: the one before that which
    /// holds it, since each needs the previous one.
    pub fn packet_before(&self, time: Duration) -> usize {
        let samples = time.as_nanos() * u128::from(SOUND_RATE) / 1_000_000_000;
        let holds = (samples + u128::from(self.unheard)) / u128::from(PACKET_SAMPLES);
        usize::try_from(holds)
            .unwrap_or(usize::MAX)
            .min(self.packets())
            .saturating_sub(1)
    }

    /// Reads a packet of sound into `buffer`, as the encoder gave it. False when there are no
    /// more.
    pub fn read_packet(&mut self, index: usize, buffer: &mut Vec<u8>) -> io::Result<bool> {
        buffer.clear();
        let Some(place) = self.packet_places.get(index) else {
            return Ok(false);
        };
        read(&mut self.file, place, buffer)?;
        Ok(true)
    }
}

/// Adds to `buffer` what is at a `place` of the file, which was checked to be in it.
fn read(file: &mut (impl Read + Seek), place: &Range<u64>, buffer: &mut Vec<u8>) -> io::Result<()> {
    let start = buffer.len();
    buffer.resize(start + (place.end - place.start) as usize, 0);
    file.seek(SeekFrom::Start(place.start))?;
    file.read_exact(&mut buffer[start..])
}

fn damaged() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "not a clip, or a damaged one")
}

/// What the index says of the clip. Here and below, `None` stands for damage.
struct Index {
    format: VideoFormat,
    duration: Duration,
    pictures: Vec<ClipPicture>,
    picture_places: Vec<Range<u64>>,
    packet_places: Vec<Range<u64>>,
    unheard: u32,
}

impl Index {
    fn read(movie: &[u8], file: u64) -> Option<Self> {
        let mut tracks = boxes(movie).filter(|(kind, _)| kind == b"trak");
        let (_, video) = tracks.next()?;
        let sound = tracks.next().map(|(_, sound)| sound);

        let tables = Tables::of(video, b"vide", TICKS)?;
        let format = tables.video_format()?;
        let picture_places = tables.places(file)?;
        let keys = table(within(tables.0, &[b"stss"])?)?;
        let mut pictures = Vec::with_capacity(picture_places.len());
        let mut at = 0u32;
        for (count, length) in tables.durations()? {
            if count as usize > picture_places.len() - pictures.len() {
                return None;
            }
            for _ in 0..count {
                pictures.push(ClipPicture {
                    time: duration(at),
                    is_key: false,
                });
                at = at.checked_add(length)?;
            }
        }
        for [key] in keys {
            pictures.get_mut((key as usize).checked_sub(1)?)?.is_key = true;
        }
        if pictures.len() != picture_places.len() || !pictures.first()?.is_key {
            return None;
        }

        let (packet_places, unheard) = match sound {
            Some(sound) => read_sound(sound, file)?,
            None => (Vec::new(), 0),
        };
        Some(Self {
            format,
            duration: duration(at),
            pictures,
            picture_places,
            packet_places,
            unheard,
        })
    }
}

fn read_sound(track: &[u8], file: u64) -> Option<(Vec<Range<u64>>, u32)> {
    let tables = Tables::of(track, b"soun", SOUND_RATE)?;
    let mut entry = tables.entry(b"mp4a")?;
    entry.skip(28)?;
    let descriptors = within(entry.0, &[b"esds"])?;
    if !descriptors
        .windows(4)
        .any(|bytes| bytes[..2] == [5, SOUND_CONFIG.len() as u8] && bytes[2..] == SOUND_CONFIG)
    {
        return None;
    }
    let places = tables.places(file)?;
    let packets = u32::try_from(places.len()).ok()?;
    if packets == 0 || !tables.durations()?.eq([(packets, PACKET_SAMPLES)]) {
        return None;
    }
    let mut edits = Fields(within(track, &[b"edts", b"elst"])?);
    edits.skip(12)?;
    let unheard = edits.u32()?;
    (unheard / PACKET_SAMPLES < packets).then_some((places, unheard))
}

/// The tables of the samples of a track.
struct Tables<'a>(&'a [u8]);

impl<'a> Tables<'a> {
    /// Those of a track, which has to be of a kind and to count so many units of time in a
    /// second.
    fn of(track: &'a [u8], handler: &[u8; 4], scale: u32) -> Option<Self> {
        let media = within(track, &[b"mdia"])?;
        if within(media, &[b"hdlr"])?.get(8..12)? != handler {
            return None;
        }
        let mut header = Fields(within(media, &[b"mdhd"])?);
        let is_wide = header.u32()? >> 24 == 1;
        header.skip(if is_wide { 16 } else { 8 })?;
        if header.u32()? != scale {
            return None;
        }
        within(media, &[b"minf", b"stbl"]).map(Self)
    }

    /// What the first format holds, which has to be of a `kind`.
    fn entry(&self, kind: &[u8; 4]) -> Option<Fields<'a>> {
        let formats = within(self.0, &[b"stsd"])?.get(8..)?;
        within(formats, &[kind]).map(Fields)
    }

    fn video_format(&self) -> Option<VideoFormat> {
        let mut entry = self.entry(b"avc1")?;
        entry.skip(24)?;
        let (width, height) = (entry.u16()?, entry.u16()?);
        entry.skip(50)?;
        let mut parameters = Fields(within(entry.0, &[b"avcC"])?);
        parameters.skip(4)?;
        // Lengths of four bytes, and one sequence parameter set.
        if parameters.take(2)? != [0xff, 0xe1] {
            return None;
        }
        let length = parameters.u16()?;
        let sequence = parameters.take(length.into())?;
        if parameters.take(1)? != [1] {
            return None;
        }
        let length = parameters.u16()?;
        let picture = parameters.take(length.into())?;
        VideoFormat::of_units(width, height, sequence, picture)
    }

    /// Counts of samples that last as long, and how long.
    fn durations(&self) -> Option<impl Iterator<Item = (u32, u32)> + use<'a>> {
        let runs = table(within(self.0, &[b"stts"])?)?;
        Some(runs.map(|[count, length]| (count, length)))
    }

    /// Where each sample is, which is always within the `file`.
    fn places(&self, file: u64) -> Option<Vec<Range<u64>>> {
        let mut table_of_sizes = Fields(within(self.0, &[b"stsz"])?);
        // The version, then the size common to all, that Hearth never writes.
        if table_of_sizes.take(8)? != [0; 8] {
            return None;
        }
        let count = table_of_sizes.u32()? as usize;
        if table_of_sizes.0.len() != count.checked_mul(4)? {
            return None;
        }
        let mut runs = table(within(self.0, &[b"stsc"])?)?.peekable();
        let mut in_chunk = 0;
        let mut places = Vec::with_capacity(count);
        for (number, [offset]) in (1..).zip(table(within(self.0, &[b"stco"])?)?) {
            if let Some([_, count, _]) = runs.next_if(|&[first, _, _]| first == number) {
                in_chunk = count;
            }
            let mut at = u64::from(offset);
            for _ in 0..in_chunk {
                let end = at + u64::from(table_of_sizes.u32()?);
                if end > file {
                    return None;
                }
                places.push(at..end);
                at = end;
            }
        }
        (places.len() == count).then_some(places)
    }
}

/// The rows, of `N` numbers each, of a table that starts with its version and their count.
fn table<const N: usize>(content: &[u8]) -> Option<impl Iterator<Item = [u32; N]>> {
    let mut fields = Fields(content);
    fields.skip(4)?;
    let count = fields.u32()? as usize;
    let (numbers, rest) = fields.0.as_chunks::<4>();
    let (rows, more) = numbers.as_chunks::<N>();
    let is_whole = rest.is_empty() && more.is_empty() && rows.len() == count;
    is_whole.then(|| rows.iter().map(|row| row.map(u32::from_be_bytes)))
}

/// What the first box holds that is of the last of the `kinds`, in those of the others.
fn within<'a>(mut content: &'a [u8], kinds: &[&[u8; 4]]) -> Option<&'a [u8]> {
    for &kind in kinds {
        (_, content) = boxes(content).find(|(found, _)| found == kind)?;
    }
    Some(content)
}

/// The boxes that follow one another, up to the first damaged one.
fn boxes(content: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut fields = Fields(content);
    std::iter::from_fn(move || {
        let size = fields.u32()? as usize;
        let kind = *fields.take(4)?.first_chunk()?;
        Some((kind, fields.take(size.checked_sub(8)?)?))
    })
}

/// Fields read one after the other.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        self.0.split_off(..length)
    }

    fn skip(&mut self, length: usize) -> Option<()> {
        self.take(length).map(|_| ())
    }

    fn u16(&mut self) -> Option<u16> {
        let (bytes, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u16::from_be_bytes(*bytes))
    }

    fn u32(&mut self) -> Option<u32> {
        let (bytes, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u32::from_be_bytes(*bytes))
    }
}
