//! Pictures and sound as they go through a session, and what makes pictures of the packets that
//! came.

mod av1;
mod nal;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use str0m::format::{self, CodecConfig, FormatParams};
use str0m::media::{Frequency, Pt};

/// How long a picture may miss a part. The part was then asked for three times.
pub const PATIENCE: Duration = Duration::from_millis(100);
/// How often a whole picture is asked for, while none comes.
pub const ASKING: Duration = Duration::from_millis(300);
/// Largest picture that is received, in bytes: more than a second of the fastest stream.
const LARGEST: usize = 8 * 1024 * 1024;
/// Most packets that wait for one that is missing.
const MOST_PACKETS: usize = 8192;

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
    /// Those that wait, by their number.
    packets: BTreeMap<u64, Packet>,
    bytes: usize,
    /// The number of the first packet of the next picture, unless a whole one is needed.
    next: Option<u64>,
    /// The packets before this one are not wanted any more.
    done: u64,
    asked: Option<Instant>,
}

impl Assembler {
    pub fn new(codec: Codec) -> Self {
        Self {
            codec,
            packets: BTreeMap::new(),
            bytes: 0,
            next: None,
            done: 0,
            asked: None,
        }
    }

    /// Takes a packet: `number` counts them without a gap, and `last` ends a picture.
    pub fn push(&mut self, now: Instant, number: u64, time: u64, last: bool, data: Arc<[u8]>) {
        if number < self.done || self.packets.contains_key(&number) {
            return;
        }
        self.bytes += data.len();
        let packet = Packet {
            time,
            last,
            came: now,
            data,
        };
        self.packets.insert(number, packet);
        if self.packets.len() > MOST_PACKETS || self.bytes > LARGEST {
            self.packets.clear();
            self.bytes = 0;
            self.next = None;
            self.done = number + 1;
        }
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
        self.packets
            .iter()
            .rev()
            .filter(|&(&number, packet)| self.begins(number, packet))
            .filter(|(_, packet)| self.starts_whole(&packet.data))
            .map(|(&number, _)| number)
    }

    /// Whether this packet is not known to go on with the picture of the one before.
    fn begins(&self, number: u64, packet: &Packet) -> bool {
        let before = number.checked_sub(1).and_then(|n| self.packets.get(&n));
        before.is_none_or(|before| before.last || before.time != packet.time)
    }

    /// The last packet of the picture that starts with `first`, when none is missing.
    fn complete(&self, first: u64) -> Option<u64> {
        let time = self.packets.get(&first)?.time;
        for number in first.. {
            let packet = self.packets.get(&number)?;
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
        let after = self.packets.split_off(&(last + 1));
        let picture = std::mem::replace(&mut self.packets, after).split_off(&first);
        self.bytes = self.packets.values().map(|packet| packet.data.len()).sum();
        self.done = last + 1;
        self.next = None;
        let time = picture.get(&first)?.time;
        let parts = picture.values().map(|packet| &*packet.data);
        let (data, whole) = match self.codec {
            Codec::H264 => nal::join::<nal::H264>(parts),
            Codec::Hevc => nal::join::<nal::Hevc>(parts),
            Codec::Av1 => av1::join(parts),
        }?;
        self.next = Some(self.done);
        self.asked = None;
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
        // When the picture that is awaited, or the whole one that started to come, is overdue.
        let overdue = self
            .next
            .or_else(|| self.starts().next())
            .and_then(|first| self.overdue(first));
        let again = self.asked.map(|asked| asked + ASKING);
        overdue.max(again)
    }

    /// Until when the picture that starts with `first` may miss a part.
    fn overdue(&self, first: u64) -> Option<Instant> {
        let missing = (first..).find(|number| !self.packets.contains_key(number))?;
        let after = self.packets.range(missing..).map(|(_, packet)| packet.came);
        // Nothing after it tells that the end of a picture is lost, but the silence.
        let since = after
            .min()
            .or_else(|| self.packets.values().map(|packet| packet.came).max())?;
        Some(since + PATIENCE)
    }
}
