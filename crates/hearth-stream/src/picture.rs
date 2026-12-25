//! Pictures and sound as they go through a session, and what makes pictures of the packets that
//! came.

mod av1;
mod nal;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use str0m::format::{self, CodecConfig, FormatParams};
use str0m::media::{Frequency, Pt};

/// How long a picture may miss a part. The part was then asked for three times.
pub const PATIENCE: Duration = Duration::from_millis(100);
/// How often a whole picture is asked for, while none comes.
pub const ASKING: Duration = Duration::from_millis(300);
/// Most bytes that wait for a part that is missing: more than a second of the fastest stream.
const LARGEST: usize = 8 * 1024 * 1024;
/// Most packets that do, with those that are missing.
const MOST_PACKETS: usize = 8192;
/// How many of those before the first one that comes may still come.
const BEFORE_FIRST: u64 = 256;

/// The constrained baseline profile, which every browser decodes, at level 5.1.
const H264_PROFILE: u32 = 0x42_e0_33;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    /// In the constrained baseline profile, the only one that every browser decodes.
    H264,
    /// Between two Hearths.
    Hevc,
    /// Between two Hearths.
    Av1,
}

impl Codec {
    /// Offers this codec, with the numbers that Chromium gives to its own.
    pub(crate) fn enable(self, codecs: &mut CodecConfig) {
        match self {
            Self::H264 => codecs.add_h264(108.into(), Some(109.into()), true, H264_PROFILE),
            Self::Hevc => codecs.enable_h265(true),
            Self::Av1 => codecs.add_config(
                Pt::from(45),
                Some(Pt::from(46)),
                format::Codec::Av1,
                Frequency::NINETY_KHZ,
                None,
                FormatParams::default(),
            ),
        }
    }

    pub(crate) fn of_library(codec: format::Codec) -> Option<Self> {
        match codec {
            format::Codec::H264 => Some(Self::H264),
            format::Codec::H265 => Some(Self::Hevc),
            format::Codec::Av1 => Some(Self::Av1),
            _ => None,
        }
    }
}

/// An encoded picture. A copy shares its bytes, so one picture goes to several guests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The bytes as the encoder makes them: Annex B for H.264 and HEVC, with the parameter
    /// sets before each whole picture, and the low-overhead format for AV1.
    pub data: Arc<[u8]>,
    /// Whether it needs none of those before.
    pub whole: bool,
    /// When it was drawn, on the clock of the sound.
    pub time: Duration,
}

/// A packet of Opus in stereo, at 48 kHz.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound {
    pub data: Arc<[u8]>,
    /// When it was played, on the clock of the pictures.
    pub time: Duration,
}

struct Packet {
    /// The time of its picture, the same for all its packets.
    time: u64,
    last: bool,
    came: Instant,
    data: Arc<[u8]>,
}

/// Makes whole pictures of packets, in their order, and gives none that refers to one that is
/// missing.
pub(crate) struct Assembler {
    codec: Codec,
    /// Those that wait, each in its place, from the number `base`. Those before are not wanted
    /// any more.
    packets: VecDeque<Option<Packet>>,
    base: u64,
    bytes: usize,
    /// When the last one came.
    latest: Option<Instant>,
    /// The number of the first packet of the next picture, unless a whole one is needed.
    next: Option<u64>,
    asked: Option<Instant>,
}

impl Assembler {
    pub fn new(codec: Codec) -> Self {
        Self {
            codec,
            packets: VecDeque::new(),
            base: 0,
            bytes: 0,
            latest: None,
            next: None,
            asked: None,
        }
    }

    /// Takes a packet: `number` counts them without a gap, and `last` ends a picture.
    pub fn push(&mut self, now: Instant, number: u64, time: u64, last: bool, data: Arc<[u8]>) {
        if number < self.base {
            return;
        }
        if number - self.base >= MOST_PACKETS as u64 || self.bytes + data.len() > LARGEST {
            self.packets.clear();
            self.bytes = 0;
            self.next = None;
            self.base = number.saturating_sub(BEFORE_FIRST);
        }
        // Below `MOST_PACKETS`.
        let place = (number - self.base) as usize;
        if self.packets.len() <= place {
            self.packets.resize_with(place + 1, || None);
        }
        let place = &mut self.packets[place];
        if place.is_none() {
            self.bytes += data.len();
            self.latest = Some(now);
            *place = Some(Packet {
                time,
                last,
                came: now,
                data,
            });
        }
    }

    fn get(&self, number: u64) -> Option<&Packet> {
        let place = number.checked_sub(self.base)?;
        self.packets.get(usize::try_from(place).ok()?)?.as_ref()
    }

    /// The next picture that can be decoded: its bytes, whether it is whole, and its time.
    pub fn pop(&mut self) -> Option<(Vec<u8>, bool, u64)> {
        if let Some(next) = self.next
            && let Some(last) = self.complete(next)
        {
            return self.take(next, last);
        }
        // One that needs none before it does not wait for those that are missing.
        let (first, last) = self
            .starts()
            .find_map(|first| Some((first, self.complete(first)?)))?;
        let picture = self.take(first, last);
        if picture.as_ref().is_some_and(|&(_, whole, _)| whole) {
            return picture;
        }
        self.next = None;
        None
    }

    /// The packets that a whole picture can start with, the latest first.
    fn starts(&self) -> impl Iterator<Item = u64> {
        let end = self.base + self.packets.len() as u64;
        let numbers = (self.base..end).rev();
        numbers
            .zip(self.packets.iter().rev())
            .filter_map(|(number, packet)| Some((number, packet.as_ref()?)))
            .filter(|&(number, packet)| self.begins(number, packet))
            .filter(|(_, packet)| self.starts_whole(&packet.data))
            .map(|(number, _)| number)
    }

    /// Whether this packet is not known to go on with the picture of the one before.
    fn begins(&self, number: u64, packet: &Packet) -> bool {
        let before = number.checked_sub(1).and_then(|number| self.get(number));
        before.is_none_or(|before| before.last || before.time != packet.time)
    }

    /// The last packet of the picture that starts with `first`, when none is missing.
    fn complete(&self, first: u64) -> Option<u64> {
        let time = self.get(first)?.time;
        for number in first.. {
            let packet = self.get(number)?;
            if packet.time != time {
                return None;
            }
            if packet.last {
                return Some(number);
            }
        }
        None
    }

    fn take(&mut self, first: u64, last: u64) -> Option<(Vec<u8>, bool, u64)> {
        self.next = None;
        let time = self.get(first)?.time;
        // Both are among those that wait.
        let (skipped, end) = (
            (first - self.base) as usize,
            (last + 1 - self.base) as usize,
        );
        let taken: Vec<_> = self.packets.drain(..end).collect();
        self.base = last + 1;
        let taken_bytes = taken.iter().flatten().map(|packet| packet.data.len());
        self.bytes -= taken_bytes.sum::<usize>();
        let parts = taken[skipped..].iter().flatten().map(|p| &*p.data);
        let (data, whole) = match self.codec {
            Codec::H264 => nal::join::<nal::H264>(parts),
            Codec::Hevc => nal::join::<nal::Hevc>(parts),
            Codec::Av1 => av1::join(parts),
        }?;
        self.next = Some(self.base);
        if whole {
            self.asked = None;
        }
        Some((data, whole, time))
    }

    /// Whether a picture that needs none before it starts with this packet.
    fn starts_whole(&self, data: &[u8]) -> bool {
        match self.codec {
            Codec::H264 => nal::starts_whole::<nal::H264>(data),
            Codec::Hevc => nal::starts_whole::<nal::Hevc>(data),
            Codec::Av1 => av1::starts_whole(data),
        }
    }

    /// Gives up what was started: only a whole picture helps.
    pub fn refuse(&mut self) {
        self.next = None;
    }

    /// Whether a whole picture has to be asked for now. The one that is awaited still counts if
    /// its missing part comes before the whole one.
    pub fn asks(&mut self, now: Instant) -> bool {
        let due = match self.wake() {
            Some(at) => now >= at,
            None => self.next.is_none(),
        };
        if due {
            self.asked = Some(now);
        }
        due
    }

    /// When [`Assembler::asks`] may change its mind.
    pub fn wake(&self) -> Option<Instant> {
        let again = self.asked.map(|asked| asked + ASKING);
        match self.next.or_else(|| self.starts().next()) {
            // The picture that is awaited, or the whole one that started to come.
            Some(first) => Some(self.overdue(first)?).max(again),
            None => again,
        }
    }

    /// Until when the picture that starts with `first` may miss a part.
    fn overdue(&self, first: u64) -> Option<Instant> {
        let missing = (first..).find(|&number| self.get(number).is_none())?;
        let place = missing.saturating_sub(self.base) as usize;
        let after = self.packets.iter().skip(place).flatten();
        // Nothing after it tells that the end of a picture is lost, but the silence.
        let silence = || self.latest.filter(|_| missing > first);
        let since = after.map(|packet| packet.came).min().or_else(silence)?;
        Some(since + PATIENCE)
    }
}
