//! The last seconds of a game, encoded, in memory.
//!
//! Everything is kept in *played time*: the clock without the time that the game was away
//! from the front. What follows an absence thus joins what came before it, and nothing after
//! this has to know of it.
//!
//! Pictures are kept by groups, each a key picture and those that need it. The sound is cut
//! at the packet, 21 ms, wherever it is, and its place is worked out when a clip is made:
//! see [`Recording::clip`].

use std::collections::VecDeque;
use std::iter;
use std::sync::Arc;
use std::time::Duration;

use tracing::warn;

use crate::clip::{Clip, PACKET_SAMPLES, Picture, SOUND_RATE, Timed, VideoFormat, ticks};

/// What a clip holds of a game that was played for longer, at least.
const LENGTH: Duration = Duration::from_secs(30);
/// Least time between two key pictures, and so the most that a clip lasts above [`LENGTH`].
const KEY_INTERVAL: Duration = Duration::from_secs(1);
/// How long a packet of sound lasts, to the next nanosecond.
const PACKET: Duration =
    Duration::from_nanos((PACKET_SAMPLES as u64 * 1_000_000_000).div_ceil(SOUND_RATE as u64));
/// Most memory for all of it, in bytes: 17 Mbit/s for the longest clip.
const MEMORY: usize = 64 << 20;

/// How far the sound may be from its place, in samples, 32 ms, before it is put back. Less
/// would answer to the jitter of the clock, more could be seen.
const DRIFT: i64 = 1536;
/// How far it is at most once put in its place, 11 ms: no packet is closer.
const NEAREST: i64 = PACKET_SAMPLES as i64 / 2;
/// A packet of silence: a pair of channels whose bands are all empty.
const SILENCE: [u8; 7] = [0x20, 0, 0, 0, 0, 0, 0x0e];

/// No picture is there yet for a clip to start with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("nothing is recorded yet")]
pub struct NothingRecorded;

/// The last 30 seconds of a game, and up to one more. Its times are those of `CLOCK_MONOTONIC`.
///
/// It is for one game and one format. When either changes, a new one takes its place: a clip
/// has one size, so what was recorded at another is given up. It takes at most 64 MiB, and
/// goes less far back when the pictures are too large for that.
#[derive(Debug)]
pub struct Recording {
    format: Arc<VideoFormat>,
    groups: VecDeque<Group>,
    sound: VecDeque<Packet>,
    /// Bytes of the pictures and the sound.
    size: usize,
    /// Whether the next picture needs one that is not there.
    is_broken: bool,
    /// The latest played time that something came for.
    latest: Duration,
    /// Time away from the front, without the last absence.
    away: Duration,
    absence: Option<Absence>,
    absences: usize,
}

/// A key picture and those that need it, never empty, each with its played time.
#[derive(Debug)]
struct Group(Vec<(Duration, Picture)>);

impl Group {
    fn start(&self) -> Duration {
        self.0.first().map_or(Duration::ZERO, |(time, _)| *time)
    }

    fn size(&self) -> usize {
        self.0
            .iter()
            .map(|(_, picture)| picture_size(picture))
            .sum()
    }
}

#[derive(Debug, Clone)]
struct Packet {
    time: Duration,
    /// How many absences came before it.
    absences: usize,
    data: Arc<[u8]>,
}

#[derive(Debug, Clone, Copy)]
struct Absence {
    from: Duration,
    /// None while it lasts.
    to: Option<Duration>,
}

impl Recording {
    /// A recording without anything, of a game in front.
    pub fn new(format: VideoFormat) -> Self {
        Self {
            format: Arc::new(format),
            groups: VecDeque::new(),
            sound: VecDeque::new(),
            size: 0,
            is_broken: true,
            latest: Duration::ZERO,
            away: Duration::ZERO,
            absence: None,
            absences: 0,
        }
    }

    /// Whether the picture of `time` has to be encoded as a key picture: one second after the
    /// last, or when nothing can be done with another.
    pub fn needs_key(&self, time: Duration) -> bool {
        let last = self.groups.back().map(Group::start);
        let (played, _) = self.played(time);
        self.is_broken || last.is_none_or(|last| played >= last + KEY_INTERVAL)
    }

    /// Adds the picture of `time`, in the byte stream format of H.264, after those before it.
    /// One of the time away is left out, and so are those that need a picture left out.
    pub fn add_picture(&mut self, time: Duration, stream: &[u8]) {
        // An encoder that leaves a picture out gives an empty one: the one before lasts.
        let Some(picture) = Picture::of_stream(stream) else {
            return;
        };
        let (played, is_away) = self.played(time);
        if is_away {
            self.is_broken = true;
            return;
        }
        if picture.is_key {
            self.is_broken = false;
        } else if self.is_broken {
            return;
        }
        self.size += picture_size(&picture);
        self.latest = self.latest.max(played);
        match self.groups.back_mut() {
            Some(group) if !picture.is_key => group.0.push((played, picture)),
            _ => self.groups.push_back(Group(vec![(played, picture)])),
        }
        self.trim();
    }

    /// Adds a packet of sound. `time` is that of the first sample that a decoder gives for
    /// it: the delay of the encoder is taken off.
    pub fn add_sound(&mut self, time: Duration, data: Vec<u8>) {
        let (mut played, is_away) = self.played(time);
        let mut absences = self.absences;
        match self.absence {
            Some(absence) if time < absence.from => absences -= 1,
            Some(Absence { to: Some(to), .. }) if is_away && time + PACKET > to => {
                // Under way as the game comes back.
                played = played.saturating_sub(to - time);
            }
            _ if is_away => return,
            _ => {}
        }
        self.size += packet_size(&data);
        self.latest = self.latest.max(played);
        self.sound.push_back(Packet {
            time: played,
            absences,
            data: data.into(),
        });
        self.trim();
    }

    /// The game left the front, for home or a pause. What was added for later is taken out.
    pub fn cut(&mut self, time: Duration) {
        if self.absence.is_some_and(|absence| absence.to.is_none()) {
            return;
        }
        let (end, _) = self.played(time);
        if let Some(Absence { from, to: Some(to) }) = self.absence {
            self.away += to - from;
        }
        self.absence = Some(Absence {
            from: end + self.away,
            to: None,
        });
        self.absences += 1;
        self.latest = self.latest.min(end);

        while let Some(packet) = self.sound.pop_back_if(|packet| packet.time >= end) {
            self.size -= packet_size(&packet.data);
        }
        while let Some(group) = self.groups.back_mut() {
            let kept = group.0.partition_point(|(time, _)| *time < end);
            let is_whole = kept == group.0.len();
            for (_, picture) in group.0.drain(kept..) {
                self.size -= picture_size(&picture);
                self.is_broken = true;
            }
            if kept == 0 {
                self.groups.pop_back();
            }
            if is_whole {
                break;
            }
        }
    }

    /// The game is in front again.
    pub fn resume(&mut self, time: Duration) {
        if let Some(Absence {
            from,
            to: to @ None,
        }) = &mut self.absence
        {
            *to = Some(time.max(*from));
        }
    }

    /// The last 30 seconds before `now`, and up to one more, since a clip starts with a key
    /// picture; less when less was played. The recording goes on.
    ///
    /// The last picture lasts until `now`, or until the game left the front. When nothing
    /// moved for a while, the key picture can be older than the clip: those before its start
    /// then pass at once, and it opens on the one that was shown.
    ///
    /// The sound has no hole and lasts as long. Each packet stays whole, so where the game
    /// was away, the one under way as it left is kept, and among those under way as it came
    /// back, only those that start within 11 ms of the end of the last one. At a joint the
    /// sound is thus at most 11 ms from the pictures, and never further after several. The
    /// decoder blends the two packets that meet there over 21 ms, as any two. Where sound is
    /// missing, silence takes its place.
    pub fn clip(&self, now: Duration) -> Result<Clip, NothingRecorded> {
        let (end, _) = self.played(now);
        let wanted = end.saturating_sub(LENGTH);
        let after = self.groups.partition_point(|group| group.start() <= wanted);
        let first = after.saturating_sub(1);
        let start = self.groups.get(first).ok_or(NothingRecorded)?.start();
        if start >= end {
            return Err(NothingRecorded);
        }
        let start = start.max(wanted.saturating_sub(KEY_INTERVAL));

        let mut next = 0;
        let pictures: Vec<_> = self
            .groups
            .range(first..)
            .flat_map(|group| &group.0)
            .take_while(|(time, _)| *time < end)
            .map(|(time, picture)| {
                let at = ticks(time.saturating_sub(start)).max(next);
                next = at + 1;
                Timed {
                    at,
                    picture: picture.clone(),
                }
            })
            .collect();
        let (sound, unheard) = self.sound(start, end);
        Ok(Clip {
            format: Arc::clone(&self.format),
            pictures,
            length: ticks(end - start).max(next),
            sound,
            unheard,
        })
    }

    /// The packets to play one after the other from `start` to `end`, and how many samples
    /// at their head come before.
    fn sound(&self, start: Duration, end: Duration) -> (Vec<Arc<[u8]>>, u32) {
        let place = |time: Duration| match time.checked_sub(start) {
            Some(after) => samples(after),
            None => -samples(start - time),
        };
        let packet = i64::from(PACKET_SAMPLES);
        // The decoder needs the packet before the first that is heard.
        let first = self
            .sound
            .partition_point(|packet| packet.time + 2 * PACKET <= start);
        let mut packets = self
            .sound
            .range(first..)
            .take_while(|packet| packet.time < end)
            .peekable();
        let Some(earliest) = packets.peek() else {
            return (Vec::new(), 0);
        };
        let mut at = place(earliest.time);
        // Without a packet that old, silence comes first.
        if at > 0 {
            at = -(-at).rem_euclid(packet);
        }
        let unheard = -at;

        let silence: Arc<[u8]> = SILENCE.into();
        let mut sound = Vec::new();
        // How many absences came before the last packet.
        let mut absences = None;
        for next in packets {
            let gap = place(next.time) - at;
            let is_joint = absences != Some(next.absences);
            let allowed = if is_joint { NEAREST } else { DRIFT };
            if gap < -allowed {
                continue;
            }
            if gap > allowed {
                let missing = (gap + NEAREST) / packet;
                sound.extend(iter::repeat_n(Arc::clone(&silence), missing as usize));
                at += missing * packet;
            }
            sound.push(Arc::clone(&next.data));
            at += packet;
            absences = Some(next.absences);
        }
        let missing = (samples(end - start) - at).max(0) as u64;
        let missing = missing.div_ceil(PACKET_SAMPLES.into()) as usize;
        sound.extend(iter::repeat_n(silence, missing));
        (sound, unheard as u32)
    }

    /// The played time at `time`, and whether the game was away then: it is that of the
    /// moment it left.
    fn played(&self, time: Duration) -> (Duration, bool) {
        let before = |time: Duration| time.saturating_sub(self.away);
        match self.absence {
            Some(Absence { from, to }) if time >= from => match to {
                Some(to) if time >= to => (before(time - (to - from)), false),
                _ => (before(from), true),
            },
            _ => (before(time), false),
        }
    }

    /// Drops what no clip asked for from now on can hold, and more if the memory is full.
    fn trim(&mut self) {
        let wanted = self.latest.saturating_sub(LENGTH);
        while self
            .groups
            .get(1)
            .is_some_and(|next| next.start() <= wanted)
            || (self.size > MEMORY && self.groups.len() > 1)
        {
            if let Some(group) = self.groups.pop_front() {
                self.size -= group.size();
            }
        }
        let start = self.groups.front().map_or(Duration::ZERO, Group::start);
        let start = start.max(wanted.saturating_sub(KEY_INTERVAL));
        while self.sound.get(2).is_some_and(|third| third.time <= start) {
            if let Some(packet) = self.sound.pop_front() {
                self.size -= packet_size(&packet.data);
            }
        }
        if self.size > MEMORY {
            warn!("one second of the game takes all the memory of the recording");
            self.groups.clear();
            self.sound.clear();
            self.size = 0;
            self.is_broken = true;
        }
    }
}

fn picture_size(picture: &Picture) -> usize {
    size_of::<(Duration, Picture)>() + picture.data.len()
}

fn packet_size(data: &[u8]) -> usize {
    size_of::<Packet>() + data.len()
}

/// Samples in `time`, to the nearest. No recording lasts as long as they can count.
fn samples(time: Duration) -> i64 {
    let samples = (time.as_nanos() * u128::from(SOUND_RATE) + 500_000_000) / 1_000_000_000;
    i64::try_from(samples).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::io::Cursor;
    use std::thread;
    use std::time::SystemTime;

    use super::*;
    use crate::clip::ClipReader;
    use crate::clip::tests::{format, number, stream};

    type TestResult<T = ()> = Result<T, Box<dyn Error>>;

    fn at(milliseconds: u64) -> Duration {
        // The clock counts from the start of the console.
        Duration::from_secs(5000) + Duration::from_millis(milliseconds)
    }

    /// When a packet that starts so many packets after a moment does.
    fn packets(count: u32) -> Duration {
        Duration::from_nanos(u64::from(count) * 64_000_000 / 3)
    }

    /// A game played at 25 pictures a second, whose every picture and packet hold their
    /// number: that of the picture, or of the packet since the clock is at 0.
    struct Game {
        recording: Recording,
        picture: u16,
        packet: u32,
    }

    impl Game {
        fn new() -> TestResult<Self> {
            Ok(Self {
                recording: Recording::new(format()?),
                picture: 0,
                packet: 0,
            })
        }

        fn show(&mut self, time: u64) {
            let is_key = self.recording.needs_key(at(time));
            let stream = stream(self.picture, is_key);
            self.recording.add_picture(at(time), &stream);
            self.picture += 1;
        }

        /// Its sound goes on while it shows nothing.
        fn hear(&mut self, until: u64) {
            while at(0) + packets(self.packet + 1) <= at(until) {
                let data = [&[0x21][..], &self.packet.to_be_bytes()].concat();
                self.recording.add_sound(at(0) + packets(self.packet), data);
                self.packet += 1;
            }
        }

        fn play(&mut self, times: std::ops::Range<u64>) {
            for time in times.step_by(40) {
                self.show(time);
                self.hear(time + 40);
            }
        }

        fn clip(&self, now: u64) -> TestResult<Read> {
            Read::of(&self.recording.clip(at(now))?)
        }
    }

    /// What the file of a clip says.
    struct Read {
        duration: Duration,
        /// The time and the number of each picture.
        pictures: Vec<(Duration, u16)>,
        /// The position and the number of each packet, none for silence.
        packets: Vec<(i64, Option<u32>)>,
    }

    impl Read {
        fn of(clip: &Clip) -> TestResult<Self> {
            let mut file = Vec::new();
            clip.write("", SystemTime::UNIX_EPOCH, &mut file)?;
            let mut reader = ClipReader::open(Cursor::new(file))?;
            let mut buffer = Vec::new();
            let mut pictures = Vec::new();
            for (index, picture) in reader.pictures().to_vec().iter().enumerate() {
                reader.read_picture(index, &mut buffer)?;
                pictures.push((picture.time, number(&buffer).ok_or("no number")?));
            }
            let mut packets = Vec::new();
            for index in 0..reader.packets() {
                reader.read_packet(index, &mut buffer)?;
                let number = match buffer.split_first() {
                    Some((0x21, number)) => Some(u32::from_be_bytes(number.try_into()?)),
                    _ => None,
                };
                packets.push((reader.packet_position(index), number));
            }
            Ok(Self {
                duration: reader.duration(),
                pictures,
                packets,
            })
        }

        /// The most that a packet is from its place, in samples, when the clip starts at
        /// `start` and leaves out `away`, both in milliseconds. Every packet has to be heard
        /// from the start to the end, without silence.
        fn furthest(&self, start: u64, away: std::ops::Range<u64>) -> TestResult<i64> {
            let mut furthest = 0;
            let mut packets = self.packets.as_slice();
            // The last packet is still under way when a clip is asked for. Silence takes its
            // place, which half a packet more can lengthen after an absence.
            for _ in 0..2 {
                if let [heard @ .., (_, None)] = packets {
                    packets = heard;
                }
            }
            for &(position, number) in packets {
                let number = number.ok_or("silence")?;
                let sample = i64::from(number) * 1024;
                let shift = if sample >= (away.start * 48) as i64 {
                    away.end - away.start
                } else {
                    0
                };
                let place = sample - ((start + shift) * 48) as i64;
                furthest = furthest.max((position - place).abs());
            }
            let first = self.packets.first().ok_or("no sound")?.0;
            let last = self.packets.last().ok_or("no sound")?.0;
            assert!(first <= 0);
            assert!(
                last + 1024 >= samples(self.duration),
                "the sound stops early"
            );
            assert!(last < samples(self.duration));
            Ok(furthest)
        }
    }

    #[test]
    fn a_clip_holds_the_last_30_seconds_from_a_key_picture() -> TestResult {
        let mut game = Game::new()?;
        game.play(0..45_520);
        let clip = game.clip(45_520)?;
        assert_eq!(clip.duration, Duration::from_millis(30_520));
        assert_eq!(clip.pictures[0], (Duration::ZERO, 375));
        assert_eq!(clip.pictures.len(), 763);
        for (index, &(time, number)) in (0..).zip(&clip.pictures) {
            assert_eq!(time, Duration::from_millis(u64::from(index) * 40));
            assert_eq!(number, 375 + index);
        }
        assert!(clip.furthest(15_000, 0..0)? <= 1);
        assert!(
            clip.packets[1].0 <= 0,
            "the decoder has a packet to start with"
        );
        // What no clip needs is not kept.
        assert!(game.recording.groups.len() <= 32);
        assert!(game.recording.sound.len() <= 31 * 47 + 3);
        Ok(())
    }

    #[test]
    fn a_clip_of_a_short_play_is_as_short() -> TestResult {
        let mut game = Game::new()?;
        assert!(matches!(game.recording.clip(at(0)), Err(NothingRecorded)));
        game.hear(100);
        let predicted = stream(9, false);
        game.recording.add_picture(at(60), &predicted);
        assert!(matches!(game.recording.clip(at(80)), Err(NothingRecorded)));
        game.play(120..4120);
        assert!(matches!(game.recording.clip(at(120)), Err(NothingRecorded)));
        let clip = game.clip(4120)?;
        assert_eq!(clip.duration, Duration::from_secs(4));
        assert_eq!(clip.pictures[0], (Duration::ZERO, 0));
        assert!(clip.furthest(120, 0..0)? <= 1);
        Ok(())
    }

    #[test]
    fn the_last_picture_of_a_still_game_lasts() -> TestResult {
        let mut game = Game::new()?;
        game.play(0..5000);
        game.hear(15_000);
        let clip = game.clip(15_000)?;
        assert_eq!(clip.duration, Duration::from_secs(15));
        assert_eq!(
            clip.pictures.last(),
            Some(&(Duration::from_millis(4960), 124))
        );
        assert!(clip.furthest(0, 0..0)? <= 1);
        Ok(())
    }

    #[test]
    fn a_game_still_for_long_gives_what_it_showed() -> TestResult {
        let mut game = Game::new()?;
        game.play(0..5000);
        game.hear(60_000);
        let clip = game.clip(60_000)?;
        assert_eq!(clip.duration, Duration::from_secs(31));
        // The last group, passed at once to its last picture.
        let numbers: Vec<_> = clip.pictures.iter().map(|&(_, number)| number).collect();
        assert_eq!(numbers, (100..125).collect::<Vec<_>>());
        assert!(
            clip.pictures
                .iter()
                .all(|(time, _)| *time < Duration::from_millis(1))
        );
        assert!(clip.furthest(29_000, 0..0)? <= 1);
        assert!(game.recording.needs_key(at(60_000)));

        // Without sound either, nothing tells the recording that time goes on but the clip.
        let mut silent = Game::new()?;
        silent.show(0);
        let clip = silent.clip(3_600_000)?;
        assert_eq!(clip.duration, Duration::from_secs(31));
        assert_eq!(clip.packets.len(), 0);
        Ok(())
    }

    #[test]
    fn time_away_is_taken_out_and_the_sound_stays_in_step() -> TestResult {
        for shift in 0..64 {
            let (left, back) = (5000 + shift, 9000 + shift * 7);
            let mut game = Game::new()?;
            game.play(0..5000);
            game.hear(left);
            game.recording.cut(at(left));
            // Home is in front: nothing of this is kept.
            game.hear(8000);
            assert_eq!(game.clip(8000)?.duration, Duration::from_millis(left));
            game.recording.resume(at(back));
            game.play(back..back + 4000);
            let clip = game.clip(back + 4000)?;
            assert_eq!(clip.duration, Duration::from_millis(left + 4000));
            let expected = (0..225u16).map(|number| match number {
                0..125 => u64::from(number) * 40,
                _ => left + (u64::from(number) - 125) * 40,
            });
            let times: Vec<_> = clip.pictures.iter().map(|(time, _)| *time).collect();
            assert_eq!(
                times,
                expected.map(Duration::from_millis).collect::<Vec<_>>()
            );
            let furthest = clip.furthest(0, left..back)?;
            assert!(furthest <= NEAREST + 1, "{furthest} samples at {shift}");
        }
        Ok(())
    }

    #[test]
    fn many_absences_do_not_add_up() -> TestResult {
        let mut game = Game::new()?;
        let (mut now, mut played) = (0, 0);
        for turn in 0..40 {
            game.play(now..now + 680);
            now += 680 + turn;
            played += 680 + turn;
            game.recording.cut(at(now));
            now += 333;
            game.recording.resume(at(now));
        }
        game.play(now..now + 1000);
        let clip = game.clip(now + 1000)?;
        let (time, _) = *clip.pictures.last().ok_or("no picture")?;
        assert_eq!(clip.duration - time, Duration::from_millis(40));
        assert!(played > 27_000);
        // The last packets are where the last pictures are.
        let end = samples(clip.duration);
        for &(position, number) in clip.packets.iter().rev().skip(2).take(20) {
            let sample = i64::from(number.ok_or("silence")?) * 1024;
            let place = end - ((now + 1000) * 48) as i64 + sample;
            assert!((position - place).abs() <= NEAREST + 1);
        }
        Ok(())
    }

    #[test]
    fn what_was_added_for_after_the_game_left_is_taken_out() -> TestResult {
        let mut game = Game::new()?;
        game.play(0..2000);
        // The shell tells it a little late.
        game.recording.cut(at(1500));
        game.recording.cut(at(1600));
        let clip = game.clip(2500)?;
        assert_eq!(clip.duration, Duration::from_millis(1500));
        assert_eq!(clip.pictures.len(), 38);
        game.recording.resume(at(3000));
        game.recording.resume(at(3100));
        assert!(game.recording.needs_key(at(3000)), "a picture is missing");
        game.recording.add_picture(at(3000), &stream(99, false));
        assert_eq!(game.clip(3500)?.pictures.len(), 38);
        // One encoded slowly, from before.
        game.recording.add_sound(at(1490), vec![0x21, 0, 0, 0, 70]);
        game.play(3520..4000);
        let clip = game.clip(4000)?;
        assert_eq!(clip.duration, Duration::from_millis(2500));
        assert_eq!(clip.pictures[38].0, Duration::from_millis(2020));
        assert_eq!(clip.pictures.len(), 50);
        Ok(())
    }

    #[test]
    fn missing_sound_is_silence() -> TestResult {
        let mut game = Game::new()?;
        game.play(0..1000);
        let (heard, before) = (game.packet, game.recording.sound.len());
        // No sound for a second, then again.
        while at(0) + packets(game.packet) < at(2000) {
            game.packet += 1;
        }
        let resumed = game.packet;
        game.play(1000..3000);
        assert!(game.recording.sound.len() > before);
        let clip = game.clip(3000)?;
        for (index, &(position, number)) in (0..).zip(&clip.packets) {
            assert_eq!(position, i64::from(index) * 1024);
            let expected = (index < heard || index >= resumed).then_some(index);
            // The last packet was not whole yet.
            if index < game.packet {
                assert_eq!(number, expected);
            }
        }
        assert_eq!(clip.packets.len(), 141);

        // Sound that starts late is late in the clip.
        let mut game = Game::new()?;
        game.show(0);
        game.packet = 100;
        game.hear(3000);
        let clip = game.clip(3000)?;
        assert_eq!(clip.packets[99].1, None);
        assert_eq!(clip.packets[100], (100 * 1024, Some(100)));
        Ok(())
    }

    #[test]
    fn a_clock_that_trembles_changes_nothing() -> TestResult {
        let mut game = Game::new()?;
        for number in 0..500u32 {
            if number % 2 == 0 {
                game.show(u64::from(number) * 21);
            }
            let late = Duration::from_millis(u64::from(number * 7919 % 21));
            let data = [&[0x21][..], &number.to_be_bytes()].concat();
            game.recording
                .add_sound(at(0) + packets(number) + late, data);
        }
        let clip = game.clip(10_660)?;
        let numbers: Vec<_> = clip.packets.iter().map(|&(_, number)| number).collect();
        assert_eq!(numbers[..499], (0..499).map(Some).collect::<Vec<_>>());
        Ok(())
    }

    #[test]
    fn the_memory_is_bounded() -> TestResult {
        let mut recording = Recording::new(format()?);
        let large = |is_key| {
            let mut stream = stream(0, is_key);
            stream.extend(vec![0x55; 4 << 20]);
            stream
        };
        for second in 0..40 {
            assert!(recording.needs_key(at(second * 1000)));
            recording.add_picture(at(second * 1000), &large(true));
            assert!(recording.size <= MEMORY);
        }
        let clip = recording.clip(at(40_000))?;
        assert_eq!(clip.duration(), Duration::from_secs(15));
        // Pictures that never come with a key.
        for number in 0..20 {
            recording.add_picture(at(40_000 + number), &large(false));
            assert!(recording.size <= MEMORY);
        }
        assert!(recording.needs_key(at(40_020)));
        assert!(matches!(recording.clip(at(40_020)), Err(NothingRecorded)));
        assert_eq!(recording.size, 0);
        Ok(())
    }

    #[test]
    fn a_clip_is_written_while_the_recording_goes_on() -> TestResult {
        let mut game = Game::new()?;
        game.play(0..35_000);
        let clip = game.recording.clip(at(35_000))?;
        let writing = thread::spawn(move || Read::of(&clip).map_err(|error| error.to_string()));
        game.play(35_000..80_000);
        let clip = writing.join().map_err(|_| "it panicked")??;
        assert_eq!(clip.duration, Duration::from_secs(30));
        assert_eq!(clip.pictures.len(), 750);
        assert_eq!(game.clip(80_000)?.pictures[0].1, 1250);
        let sizes = game.recording.groups.iter().map(Group::size).sum::<usize>()
            + game
                .recording
                .sound
                .iter()
                .map(|packet| packet_size(&packet.data))
                .sum::<usize>();
        assert_eq!(game.recording.size, sizes);
        Ok(())
    }
}
