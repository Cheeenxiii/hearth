//! The file of a clip. The index comes before the pictures, so a player on a network starts at
//! once, and the title is where iTunes puts it, which every player reads.

use std::io::{self, BufWriter, Write};
use std::ops::Range;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{Clip, PACKET_SAMPLES, SOUND_CONFIG, SOUND_RATE, TICKS, Timed, VideoFormat};
use crate::title::TITLE_LIMIT;

/// From 1 January 1904, where the times of the format start, to the Unix epoch.
const EPOCH: Duration = Duration::from_secs(2_082_844_800);
const VIDEO_TRACK: u32 = 1;
const SOUND_TRACK: u32 = 2;
const LANGUAGE_UNDETERMINED: u16 = 0x55c4;
/// No rotation, no scale.
const MATRIX: [u32; 9] = [1 << 16, 0, 0, 0, 1 << 16, 0, 0, 0, 1 << 30];
/// Samples of one track that follow one another in the file, before those of the other for
/// the same time.
const CHUNK: Duration = Duration::from_secs(1);
/// Bytes that the decoder of the sound may have to hold: the most of two channels.
const SOUND_BUFFER: u32 = 1536;

/// A run of samples of a track in the file.
struct Chunk {
    track: u32,
    samples: Range<usize>,
    /// In bytes, from the first chunk.
    at: u64,
}

impl Clip {
    /// Writes the MP4 file of the clip, whose game has a `title`, taken at `taken_at`. Fails
    /// also when the clip is over the 4 GB that its tables can tell, which no recording is.
    pub fn write(&self, title: &str, taken_at: SystemTime, file: impl Write) -> io::Result<()> {
        let chunks = self.chunks();
        let mut head = Vec::new();
        boxed(&mut head, b"ftyp", |out| {
            out.extend(b"isom");
            put32(out, 0x200);
            out.extend(b"isomiso2avc1mp41");
        });
        let mut movie = Vec::new();
        self.write_movie(&mut movie, title, taken_at, &chunks, 0);
        let data = self.size() + 8;
        let first = (head.len() + movie.len() + 8) as u64;
        let (Ok(data), Ok(_)) = (u32::try_from(data), u32::try_from(first + data)) else {
            return Err(io::Error::other("the clip is too large for a file"));
        };
        // The offsets take the same room whatever they are.
        self.write_movie(&mut head, title, taken_at, &chunks, first as u32);
        put32(&mut head, data);
        head.extend(b"mdat");

        let mut file = BufWriter::new(file);
        file.write_all(&head)?;
        for chunk in &chunks {
            for index in chunk.samples.clone() {
                file.write_all(self.sample(chunk.track, index))?;
            }
        }
        file.flush()
    }

    fn sample(&self, track: u32, index: usize) -> &[u8] {
        if track == VIDEO_TRACK {
            &self.pictures[index].picture.data
        } else {
            &self.sound[index]
        }
    }

    fn chunks(&self) -> Vec<Chunk> {
        let mut chunks: Vec<Chunk> = Vec::new();
        let mut next = [0, 0];
        let mut at = 0;
        for second in 1.. {
            let ticks = second * CHUNK.as_secs() * u64::from(TICKS);
            let samples =
                second * CHUNK.as_secs() * u64::from(SOUND_RATE) + u64::from(self.unheard);
            let ends = [
                self.pictures
                    .partition_point(|timed| u64::from(timed.at) < ticks),
                self.sound
                    .len()
                    .min(samples.div_ceil(u64::from(PACKET_SAMPLES)) as usize),
            ];
            for (track, (next, end)) in [VIDEO_TRACK, SOUND_TRACK]
                .into_iter()
                .zip(next.iter_mut().zip(ends))
            {
                let samples = *next..end;
                *next = end;
                if samples.is_empty() {
                    continue;
                }
                let size: usize = samples
                    .clone()
                    .map(|index| self.sample(track, index).len())
                    .sum();
                chunks.push(Chunk { track, samples, at });
                at += size as u64;
            }
            if next == [self.pictures.len(), self.sound.len()] {
                break;
            }
        }
        chunks
    }

    /// Writes the index, for chunks whose first is at `first` in the file.
    fn write_movie(
        &self,
        out: &mut Vec<u8>,
        title: &str,
        taken_at: SystemTime,
        chunks: &[Chunk],
        first: u32,
    ) {
        let created = taken_at.duration_since(UNIX_EPOCH).unwrap_or_default() + EPOCH;
        let created = Created(created.as_secs());
        boxed(out, b"moov", |out| {
            boxed(out, b"mvhd", |out| {
                created.put(out, 0, &[TICKS], self.length.into());
                put32(out, 1 << 16); // Speed.
                put16(out, 1 << 8); // Volume.
                out.extend([0; 10]);
                MATRIX.iter().for_each(|&value| put32(out, value));
                out.extend([0; 24]);
                put32(out, SOUND_TRACK + 1); // The next free track.
            });
            let places = |track| {
                chunks
                    .iter()
                    .filter(move |chunk| chunk.track == track)
                    .map(move |chunk| (chunk.samples.len(), first + chunk.at as u32))
            };
            boxed(out, b"trak", |out| {
                self.write_video_track(out, &created, places(VIDEO_TRACK));
            });
            if !self.sound.is_empty() {
                boxed(out, b"trak", |out| {
                    self.write_sound_track(out, &created, places(SOUND_TRACK));
                });
            }
            boxed(out, b"udta", |out| write_title(out, title));
        });
    }

    fn write_video_track(
        &self,
        out: &mut Vec<u8>,
        created: &Created,
        places: impl Iterator<Item = (usize, u32)>,
    ) {
        let (width, height) = (self.format.width, self.format.height);
        write_track_header(out, created, VIDEO_TRACK, self.length, [width, height]);
        let media = Media {
            handler: b"vide",
            name: b"Video\0",
            scale: TICKS,
            length: self.length.into(),
        };
        media.write(out, created, |out| {
            boxed(out, b"stsd", |out| {
                put32(out, 0);
                put32(out, 1);
                write_video_format(out, &self.format);
            });
            write_durations(out, picture_durations(&self.pictures, self.length));
            boxed(out, b"stss", |out| {
                counted(out, |out| {
                    let mut count = 0;
                    for (number, timed) in (1..).zip(&self.pictures) {
                        if timed.picture.is_key {
                            put32(out, number);
                            count += 1;
                        }
                    }
                    count
                });
            });
            let sizes = self.pictures.iter().map(|timed| timed.picture.data.len());
            write_places(out, places, sizes);
        });
    }

    fn write_sound_track(
        &self,
        out: &mut Vec<u8>,
        created: &Created,
        places: impl Iterator<Item = (usize, u32)>,
    ) {
        write_track_header(out, created, SOUND_TRACK, self.length, [0, 0]);
        // The track starts with what the decoder needs and nobody hears.
        boxed(out, b"edts", |out| {
            boxed(out, b"elst", |out| {
                put32(out, 0);
                put32(out, 1);
                put32(out, self.length);
                put32(out, self.unheard);
                put32(out, 1 << 16); // Speed.
            });
        });
        let packets = self.sound.len() as u32;
        let media = Media {
            handler: b"soun",
            name: b"Sound\0",
            scale: SOUND_RATE,
            length: u64::from(packets) * u64::from(PACKET_SAMPLES),
        };
        media.write(out, created, |out| {
            boxed(out, b"stsd", |out| {
                put32(out, 0);
                put32(out, 1);
                self.write_sound_format(out);
            });
            write_durations(out, std::iter::repeat_n(PACKET_SAMPLES, self.sound.len()));
            write_places(out, places, self.sound.iter().map(|packet| packet.len()));
        });
    }

    fn write_sound_format(&self, out: &mut Vec<u8>) {
        let rate = |bytes: u64, packets: u64| {
            let bits = bytes * 8 * u64::from(SOUND_RATE);
            (bits / (packets.max(1) * u64::from(PACKET_SAMPLES))) as u32
        };
        let sizes = self.sound.iter().map(|packet| packet.len() as u64);
        let mean = rate(sizes.clone().sum(), self.sound.len() as u64);
        let highest = rate(sizes.max().unwrap_or(0), 1);
        boxed(out, b"mp4a", |out| {
            out.extend([0; 6]);
            put16(out, 1); // Where the samples are: this file.
            out.extend([0; 8]);
            put16(out, 2); // Channels.
            put16(out, 16); // Bits of a sample.
            put32(out, 0);
            put32(out, SOUND_RATE << 16);
            boxed(out, b"esds", |out| {
                put32(out, 0);
                // Descriptors of ISO/IEC 14496-1: a kind, a size, then the fields.
                let decoder = 13 + 2 + SOUND_CONFIG.len() as u8;
                out.extend([3, 3 + 2 + decoder + 3, 0, SOUND_TRACK as u8, 0]);
                out.extend([4, decoder]);
                out.extend([0x40, 0x15]); // MPEG-4 audio.
                out.extend(&SOUND_BUFFER.to_be_bytes()[1..]);
                put32(out, highest);
                put32(out, mean);
                out.extend([5, SOUND_CONFIG.len() as u8]);
                out.extend(SOUND_CONFIG);
                out.extend([6, 1, 2]);
            });
        });
    }
}

/// When the file was made, in seconds since 1904.
struct Created(u64);

impl Created {
    /// The head of the boxes that have times: their version, which says how wide these are,
    /// then `flags`, the times of creation and of change, the `fields`, and a duration.
    fn put(&self, out: &mut Vec<u8>, flags: u32, fields: &[u32], duration: u64) {
        // Until 2040 all fits in the version that the oldest players know.
        let is_wide = u32::try_from(self.0.max(duration)).is_err();
        let put = |out: &mut Vec<u8>, value: u64| {
            if is_wide {
                out.extend(value.to_be_bytes());
            } else {
                put32(out, value as u32);
            }
        };
        put32(out, u32::from(is_wide) << 24 | flags);
        put(out, self.0);
        put(out, self.0);
        fields.iter().for_each(|&field| put32(out, field));
        put(out, duration);
    }
}

/// What the media of a track says of itself.
struct Media {
    handler: &'static [u8; 4],
    name: &'static [u8],
    /// Units of time in a second.
    scale: u32,
    length: u64,
}

impl Media {
    fn write(self, out: &mut Vec<u8>, created: &Created, tables: impl FnOnce(&mut Vec<u8>)) {
        boxed(out, b"mdia", |out| {
            boxed(out, b"mdhd", |out| {
                created.put(out, 0, &[self.scale], self.length);
                put16(out, LANGUAGE_UNDETERMINED);
                put16(out, 0);
            });
            boxed(out, b"hdlr", |out| {
                put32(out, 0);
                put32(out, 0);
                out.extend(self.handler);
                out.extend([0; 12]);
                out.extend(self.name);
            });
            boxed(out, b"minf", |out| {
                if self.handler == b"vide" {
                    boxed(out, b"vmhd", |out| {
                        put32(out, 1);
                        out.extend([0; 8]);
                    });
                } else {
                    boxed(out, b"smhd", |out| out.extend([0; 8]));
                }
                boxed(out, b"dinf", |out| {
                    boxed(out, b"dref", |out| {
                        put32(out, 0);
                        put32(out, 1);
                        // The samples are in this file.
                        boxed(out, b"url ", |out| put32(out, 1));
                    });
                });
                boxed(out, b"stbl", tables);
            });
        });
    }
}

fn write_track_header(
    out: &mut Vec<u8>,
    created: &Created,
    track: u32,
    length: u32,
    size: [u16; 2],
) {
    boxed(out, b"tkhd", |out| {
        // Enabled, and part of the movie.
        created.put(out, 3, &[track, 0], length.into());
        out.extend([0; 12]);
        put16(out, if track == SOUND_TRACK { 1 << 8 } else { 0 }); // Volume.
        put16(out, 0);
        MATRIX.iter().for_each(|&value| put32(out, value));
        size.iter()
            .for_each(|&side| put32(out, u32::from(side) << 16));
    });
}

fn write_video_format(out: &mut Vec<u8>, format: &VideoFormat) {
    boxed(out, b"avc1", |out| {
        out.extend([0; 6]);
        put16(out, 1); // Where the samples are: this file.
        out.extend([0; 16]);
        put16(out, format.width);
        put16(out, format.height);
        put32(out, 72 << 16); // Pixels per inch.
        put32(out, 72 << 16);
        put32(out, 0);
        put16(out, 1); // Pictures in a sample.
        out.extend([0; 32]);
        put16(out, 24); // Bits of a pixel.
        put16(out, u16::MAX);
        boxed(out, b"avcC", |out| {
            let [_, profile, constraints, level] = [0, 1, 2, 3].map(|at| format.sequence[at]);
            out.extend([1, profile, constraints, level]);
            out.push(0xff); // Lengths of four bytes.
            out.push(0xe1); // One sequence parameter set.
            put16(out, format.sequence.len() as u16);
            out.extend(&format.sequence);
            out.push(1);
            put16(out, format.picture.len() as u16);
            out.extend(&format.picture);
            // High profile says again what its pictures are: 4:2:0, 8 bits.
            if profile == 100 {
                out.extend([0xfd, 0xf8, 0xf8, 0]);
            }
        });
        // BT.709, limited range.
        boxed(out, b"colr", |out| {
            out.extend(b"nclx");
            [1; 3].iter().for_each(|&value| put16(out, value));
            out.push(0);
        });
    });
}

fn picture_durations(pictures: &[Timed], length: u32) -> impl Iterator<Item = u32> {
    let ends = pictures.iter().skip(1).map(|next| next.at).chain([length]);
    pictures.iter().zip(ends).map(|(timed, end)| end - timed.at)
}

fn write_durations(out: &mut Vec<u8>, durations: impl Iterator<Item = u32>) {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for duration in durations {
        match runs.last_mut() {
            Some((count, same)) if *same == duration => *count += 1,
            _ => runs.push((1, duration)),
        }
    }
    boxed(out, b"stts", |out| {
        put32(out, 0);
        put32(out, runs.len() as u32);
        for (count, duration) in runs {
            put32(out, count);
            put32(out, duration);
        }
    });
}

/// Where the samples are: the count and the offset of each chunk, and the size of each sample.
fn write_places(
    out: &mut Vec<u8>,
    chunks: impl Iterator<Item = (usize, u32)>,
    sizes: impl ExactSizeIterator<Item = usize>,
) {
    let (counts, offsets): (Vec<_>, Vec<_>) = chunks.unzip();
    boxed(out, b"stsc", |out| {
        counted(out, |out| {
            let (mut entries, mut before) = (0, 0);
            for (number, &count) in (1..).zip(&counts) {
                if count != before {
                    put32(out, number);
                    put32(out, count as u32);
                    put32(out, 1); // The only format.
                    entries += 1;
                    before = count;
                }
            }
            entries
        });
    });
    boxed(out, b"stsz", |out| {
        put32(out, 0);
        put32(out, 0); // No common size.
        put32(out, sizes.len() as u32);
        sizes.for_each(|size| put32(out, size as u32));
    });
    boxed(out, b"stco", |out| {
        put32(out, 0);
        put32(out, offsets.len() as u32);
        offsets.iter().for_each(|&offset| put32(out, offset));
    });
}

fn write_title(out: &mut Vec<u8>, title: &str) {
    let title = &title[..title.floor_char_boundary(TITLE_LIMIT as usize)];
    boxed(out, b"meta", |out| {
        put32(out, 0);
        boxed(out, b"hdlr", |out| {
            put32(out, 0);
            put32(out, 0);
            out.extend(b"mdirappl");
            out.extend([0; 9]);
        });
        boxed(out, b"ilst", |out| {
            boxed(out, b"\xa9nam", |out| {
                boxed(out, b"data", |out| {
                    put32(out, 1); // UTF-8.
                    put32(out, 0);
                    out.extend(title.as_bytes());
                });
            });
        });
    });
}

fn boxed(out: &mut Vec<u8>, kind: &[u8; 4], content: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    out.extend([0; 4]);
    out.extend(kind);
    content(out);
    let size = (out.len() - start) as u32;
    out[start..start + 4].copy_from_slice(&size.to_be_bytes());
}

/// The version and flags of a table, then the count that `entries` returns before what it
/// wrote.
fn counted(out: &mut Vec<u8>, entries: impl FnOnce(&mut Vec<u8>) -> u32) {
    put32(out, 0);
    let start = out.len();
    put32(out, 0);
    let count = entries(out);
    out[start..start + 4].copy_from_slice(&count.to_be_bytes());
}

fn put16(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_be_bytes());
}

fn put32(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_be_bytes());
}
