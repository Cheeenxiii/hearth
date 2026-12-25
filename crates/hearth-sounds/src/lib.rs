//! Plays the interface sounds, through a PipeWire stream of their own
//! (`docs/design/design-system.md`, "Sound").
//!
//! The stream plays in the output in use, whose volume it follows. It is
//! active only around a sound, so that the output can go to sleep between
//! two.

use std::cell::{Cell, RefCell};
use std::io::Cursor;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};
use hearth_design::sounds::Sound;
use pipewire as pw;
use pw::loop_::Timeout;
use pw::main_loop::MainLoopRc;
use pw::spa;
use pw::stream::{Stream, StreamFlags, StreamListener, StreamRc, StreamState};
use spa::param::audio::{AudioFormat, AudioInfoRaw, MAX_CHANNELS};
use spa::pod::serialize::PodSerializer;
use spa::pod::{Object, Pod, Value};
use tracing::{error, warn};

/// The rate of every sound; PipeWire converts it to that of the output.
const RATE: u32 = 48_000;
const CHANNELS: usize = 2;
const BYTES_PER_FRAME: usize = CHANNELS * size_of::<f32>();
/// The quantum asked of the graph while the stream is active: 10.7 ms.
const NODE_LATENCY: &str = "512/48000";
/// The stream stays active this long after a sound was asked for: longer than
/// [`STALE_AFTER`] and any sound together, and than the time between two
/// moves.
const ACTIVE_FOR: Duration = Duration::from_millis(2200);
/// A sound that has waited this long for an output does not play any more.
const STALE_AFTER: Duration = Duration::from_millis(500);
/// A sound starts at its first sample this loud, relative to its peak: some
/// files begin with a silence, which would delay the answer to a press.
const AUDIBLE: f32 = 0.02;
/// Sounds that wait for the output, at most.
const QUEUE: usize = 16;

/// Asks for sounds.
pub type SoundSender = pw::channel::Sender<Play>;

/// The left and the right channel.
type Frame = [f32; CHANNELS];

/// A sound to play.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Play {
    sound: Sound,
    /// Over the level of the sound, for each channel.
    gains: Frame,
}

impl From<Sound> for Play {
    /// On both sides, at its level.
    fn from(sound: Sound) -> Self {
        let gains = [1.0; CHANNELS];
        Self { sound, gains }
    }
}

impl Play {
    /// On the left only, or on the right only, its loudest sample at `peak_db`
    /// decibels of full scale.
    pub fn on_one_side(sound: Sound, right: bool, peak_db: f32) -> Self {
        let mut gains = [0.0; CHANNELS];
        gains[usize::from(right)] = 10_f32.powf((peak_db - sound.peak_db()) / 20.0);
        Self { sound, gains }
    }
}

/// Plays each sound sent to the returned sender, on a thread of its own, for
/// as long as the process lives. `name` is that of the program, for the sound
/// server.
pub fn play(name: &'static str) -> Result<SoundSender> {
    let clips = Arc::new(Clips::decode()?);
    let (sender, asked) = pw::channel::channel();
    thread::Builder::new()
        .name("sounds".into())
        .spawn(move || {
            if let Err(error) = serve(name, None, &clips, asked) {
                error!(
                    error = format!("{error:#}"),
                    "the interface sounds are lost"
                );
            }
        })
        .context("cannot start the thread")?;
    Ok(sender)
}

/// The sounds in memory, each at its level.
struct Clips([Vec<Frame>; Sound::ALL.len()]);

impl Clips {
    fn decode() -> Result<Self> {
        let mut clips = [const { Vec::new() }; Sound::ALL.len()];
        for sound in Sound::ALL {
            clips[sound as usize] =
                decode(sound).with_context(|| format!("cannot decode the sound {sound:?}"))?;
        }
        Ok(Self(clips))
    }
}

fn decode(sound: Sound) -> Result<Vec<Frame>> {
    let reader = hound::WavReader::new(sound.wav())?;
    let spec = reader.spec();
    ensure!(
        spec.sample_rate == RATE && spec.bits_per_sample == 16,
        "unexpected format {spec:?}"
    );
    let mut samples = reader
        .into_samples::<i16>()
        .map(|sample| Ok(f32::from(sample?)))
        .collect::<Result<Vec<f32>>>()?;
    let peak = samples
        .iter()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    ensure!(peak > 0.0, "a silent file");
    let gain = 10_f32.powf(sound.peak_db() / 20.0) / peak;
    for sample in &mut samples {
        *sample *= gain;
    }
    let frames: Vec<Frame> = match spec.channels {
        1 => samples.into_iter().map(|sample| [sample; 2]).collect(),
        2 => samples.as_chunks().0.to_vec(),
        channels => return Err(anyhow!("{channels} channels")),
    };
    let audible = AUDIBLE * gain * peak;
    Ok(frames
        .into_iter()
        .skip_while(|frame| frame.iter().all(|sample| sample.abs() < audible))
        .collect())
}

/// Serves the sounds asked for. The connection to the sound server, the one
/// at the socket `remote` or the session's, is made for the first sound, and
/// again for the first one after it is lost.
fn serve(
    name: &str,
    remote: Option<&str>,
    clips: &Arc<Clips>,
    asked: pw::channel::Receiver<Play>,
) -> Result<()> {
    pw::init();
    let main_loop = MainLoopRc::new(None).context("cannot create the loop")?;
    let waiting = Rc::new(RefCell::new(Vec::new()));
    let _asked = asked.attach(main_loop.loop_(), {
        let waiting = Rc::clone(&waiting);
        move |play| {
            waiting.borrow_mut().push(Cue {
                play,
                asked: Instant::now(),
            });
        }
    });
    let mut player: Option<Player> = None;
    let mut reached = true;
    loop {
        let timeout = player
            .as_ref()
            .and_then(|player| player.active_until)
            .map_or(Timeout::Infinite, |until| {
                Timeout::Finite(until.saturating_duration_since(Instant::now()))
            });
        main_loop.loop_().iterate(timeout);
        player.take_if(|player| player.lost.get());
        for cue in waiting.take() {
            let connected = match &mut player {
                Some(player) => Ok(player),
                None => {
                    Player::connect(name, remote, &main_loop, clips).map(|new| player.insert(new))
                }
            };
            let was_reached = std::mem::replace(&mut reached, connected.is_ok());
            match connected {
                Ok(player) => player.play(cue),
                Err(error) if was_reached => {
                    warn!(
                        error = format!("{error:#}"),
                        "no sound server for the interface sounds"
                    );
                }
                Err(_) => {}
            }
        }
        if let Some(player) = &mut player {
            player.rest();
        }
    }
}

/// A sound to play, and when it was asked for.
struct Cue {
    play: Play,
    asked: Instant,
}

/// The stream, on its connection to the sound server.
struct Player {
    cues: rtrb::Producer<Cue>,
    /// Until when the stream is active, if it is.
    active_until: Option<Instant>,
    /// Whether the player is of no use any more: the next sound makes another.
    lost: Rc<Cell<bool>>,
    // The listeners go before what they listen to, and the stream holds the
    // connection: fields drop in their order.
    _core_listener: pw::core::Listener,
    _stream_listener: StreamListener<Mix>,
    stream: StreamRc,
}

impl Player {
    fn connect(
        name: &str,
        remote: Option<&str>,
        main_loop: &MainLoopRc,
        clips: &Arc<Clips>,
    ) -> Result<Self> {
        let context =
            pw::context::ContextRc::new(main_loop, None).context("cannot create the context")?;
        let server = remote.map(|remote| {
            pw::properties::properties! { *pw::keys::REMOTE_NAME => remote }
        });
        let core = context
            .connect_rc(server)
            .context("cannot connect to the PipeWire server")?;
        let lost = Rc::new(Cell::new(false));
        let core_listener = core
            .add_listener_local()
            .error({
                let lost = Rc::clone(&lost);
                move |id, seq, res, message| {
                    error!(id, seq, res, message, "PipeWire error");
                    if id == pw::core::PW_ID_CORE {
                        lost.set(true);
                    }
                }
            })
            .register();
        let stream = StreamRc::new(
            core.clone(),
            name,
            pw::properties::properties! {
                *pw::keys::MEDIA_TYPE => "Audio",
                *pw::keys::MEDIA_CATEGORY => "Playback",
                *pw::keys::MEDIA_ROLE => "Notification",
                *pw::keys::NODE_NAME => name,
                *pw::keys::NODE_LATENCY => NODE_LATENCY,
            },
        )
        .context("cannot create the stream")?;
        let (cues, queue) = rtrb::RingBuffer::new(QUEUE);
        let stream_listener = stream
            .add_local_listener_with_user_data(Mix::new(Arc::clone(clips), queue))
            .state_changed({
                let lost = Rc::clone(&lost);
                move |_, _, _, new| {
                    if let StreamState::Error(message) = new {
                        error!(message, "the stream of the interface sounds failed");
                        lost.set(true);
                    }
                }
            })
            .process(process)
            .register()
            .context("cannot listen to the stream")?;
        let format = format()?;
        let mut params = [Pod::from_bytes(&format).context("invalid audio format")?];
        stream
            .connect(
                spa::utils::Direction::Output,
                None,
                StreamFlags::AUTOCONNECT
                    | StreamFlags::INACTIVE
                    | StreamFlags::MAP_BUFFERS
                    | StreamFlags::RT_PROCESS,
                &mut params,
            )
            .context("cannot connect the stream")?;
        Ok(Self {
            cues,
            active_until: None,
            lost,
            _core_listener: core_listener,
            _stream_listener: stream_listener,
            stream,
        })
    }

    fn play(&mut self, cue: Cue) {
        // The queue fills only while there is no output to play in.
        let _ = self.cues.push(cue);
        let until = Instant::now() + ACTIVE_FOR;
        if self.active_until.replace(until).is_none() {
            self.set_active(true);
        }
    }

    /// Lets the output go to sleep once the last sound is over. Without an
    /// output to take the sounds they are still queued: the stream is given
    /// up with them.
    fn rest(&mut self) {
        let now = Instant::now();
        if self.active_until.take_if(|until| now >= *until).is_some() {
            self.set_active(false);
            if self.cues.slots() < QUEUE {
                self.lost.set(true);
            }
        }
    }

    fn set_active(&self, active: bool) {
        if let Err(error) = self.stream.set_active(active) {
            error!(%error, active, "cannot start or stop the interface sounds");
            self.lost.set(true);
        }
    }
}

/// The format of the stream: that of [`Frame`].
fn format() -> Result<Vec<u8>> {
    let mut position = [0; MAX_CHANNELS];
    position[..CHANNELS].copy_from_slice(&[
        spa::sys::SPA_AUDIO_CHANNEL_FL,
        spa::sys::SPA_AUDIO_CHANNEL_FR,
    ]);
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(RATE);
    info.set_channels(CHANNELS as u32);
    info.set_position(position);
    let object = Object {
        type_: spa::sys::SPA_TYPE_OBJECT_Format,
        id: spa::sys::SPA_PARAM_EnumFormat,
        properties: info.into(),
    };
    PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(object))
        .map(|(cursor, _)| cursor.into_inner())
        .map_err(|error| anyhow!("cannot serialize the audio format: {error:?}"))
}

/// What the process callback plays.
struct Mix {
    clips: Arc<Clips>,
    queue: rtrb::Consumer<Cue>,
    /// The next frame of each sound that plays and its gains, in the order of
    /// [`Sound::ALL`].
    playing: [Option<(usize, Frame)>; Sound::ALL.len()],
}

impl Mix {
    fn new(clips: Arc<Clips>, queue: rtrb::Consumer<Cue>) -> Self {
        Self {
            clips,
            queue,
            playing: [None; Sound::ALL.len()],
        }
    }

    /// Starts the sounds asked for since the last call; one that plays
    /// already starts again.
    fn start(&mut self) {
        while let Ok(cue) = self.queue.pop() {
            if cue.asked.elapsed() < STALE_AFTER {
                self.playing[cue.play.sound as usize] = Some((0, cue.play.gains));
            }
        }
    }

    /// The sum of the sounds that play.
    fn next(&mut self) -> Frame {
        let mut mixed = [0.0; CHANNELS];
        for (playing, clip) in self.playing.iter_mut().zip(&self.clips.0) {
            let Some((at, gains)) = *playing else {
                continue;
            };
            *playing = clip.get(at).map(|frame| {
                for ((mixed, sample), gain) in mixed.iter_mut().zip(frame).zip(gains) {
                    *mixed += sample * gain;
                }
                (at + 1, gains)
            });
        }
        mixed
    }
}

/// The process callback, in real time: it never blocks nor allocates.
fn process(stream: &Stream, mix: &mut Mix) {
    let Some(mut buffer) = stream.dequeue_buffer() else {
        return;
    };
    let requested = usize::try_from(buffer.requested()).unwrap_or(usize::MAX);
    let Some(data) = buffer.datas_mut().first_mut() else {
        return;
    };
    mix.start();
    let mut size = 0;
    if let Some(bytes) = data.data() {
        let room = bytes.len() / BYTES_PER_FRAME;
        let frames = if requested > 0 {
            room.min(requested)
        } else {
            room
        };
        size = frames * BYTES_PER_FRAME;
        for frame in bytes[..size].chunks_exact_mut(BYTES_PER_FRAME) {
            for (bytes, sample) in frame.chunks_exact_mut(size_of::<f32>()).zip(mix.next()) {
                bytes.copy_from_slice(&sample.to_le_bytes());
            }
        }
    }
    let chunk = data.chunk_mut();
    *chunk.offset_mut() = 0;
    *chunk.stride_mut() = BYTES_PER_FRAME as _;
    *chunk.size_mut() = size as _;
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use hearth_test_pipewire::{Capture, PipeWire, SAMPLE_RATE, SINK_NAME};

    use super::*;

    /// Quieter than any sound, louder than silence.
    const THRESHOLD: f32 = 0.01;

    fn peak(frames: &[Frame]) -> f32 {
        frames
            .iter()
            .flatten()
            .fold(0.0, |peak, sample| sample.abs().max(peak))
    }

    fn cue(sound: Sound) -> Cue {
        Cue {
            play: sound.into(),
            asked: Instant::now(),
        }
    }

    #[test]
    fn every_sound_peaks_at_its_level_and_ends_before_the_stream_does() -> Result<()> {
        let clips = Clips::decode()?;
        for sound in Sound::ALL {
            let clip = &clips.0[sound as usize];
            let peak = 20.0 * peak(clip).log10();
            assert!(
                (peak - sound.peak_db()).abs() < 0.1,
                "{sound:?} peaks at {peak} dB"
            );
            let length = Duration::from_secs_f64(clip.len() as f64 / f64::from(RATE));
            assert!(STALE_AFTER + length < ACTIVE_FOR, "{sound:?}");
        }
        Ok(())
    }

    /// The loudness of the loudest 100 ms, in LUFS: the measure of ITU-R
    /// BS.1770, over a window that fits sounds this short.
    fn loudness_lufs(clip: &[Frame]) -> f32 {
        const WINDOW: usize = RATE as usize / 10;
        // Its two filters, a shelf then a high pass, at 48 kHz.
        const FILTERS: [([f64; 3], [f64; 2]); 2] = [
            (
                [
                    1.535_124_859_586_97,
                    -2.691_696_189_406_38,
                    1.198_392_810_852_85,
                ],
                [-1.690_659_293_182_41, 0.732_480_774_215_85],
            ),
            (
                [1.0, -2.0, 1.0],
                [-1.990_047_454_833_98, 0.990_072_250_366_21],
            ),
        ];
        let mut energy = vec![0.0; clip.len() + WINDOW];
        for channel in 0..CHANNELS {
            let mut samples: Vec<f64> = clip.iter().map(|frame| frame[channel].into()).collect();
            samples.resize(energy.len(), 0.0);
            for (forward, back) in FILTERS {
                let mut held = [0.0; 2];
                for sample in &mut samples {
                    let filtered = forward[0] * *sample + held[0];
                    held = [
                        forward[1] * *sample - back[0] * filtered + held[1],
                        forward[2] * *sample - back[1] * filtered,
                    ];
                    *sample = filtered;
                }
            }
            for (energy, sample) in energy.iter_mut().zip(samples) {
                *energy += sample * sample;
            }
        }
        let loudest = energy
            .windows(WINDOW)
            .step_by(WINDOW / 100)
            .map(|window| window.iter().sum::<f64>() / WINDOW as f64)
            .fold(0.0, f64::max);
        (10.0 * loudest.log10() - 0.691) as f32
    }

    #[test]
    fn the_more_often_a_sound_plays_the_quieter_it_is() -> Result<()> {
        let clips = Clips::decode()?;
        for sound in Sound::ALL {
            let designed = match sound {
                Sound::Move => -39.0,
                Sound::Boundary => -36.0,
                Sound::Accept
                | Sound::Back
                | Sound::Toggle
                | Sound::PanelOpen
                | Sound::PanelClose => -33.0,
                Sound::Notice | Sound::Error => -30.0,
                Sound::Launch => -29.0,
            };
            let measured = loudness_lufs(&clips.0[sound as usize]);
            assert!(
                (measured - designed).abs() < 0.2,
                "{sound:?} plays at {measured} LUFS"
            );
        }
        Ok(())
    }

    #[test]
    fn sounds_mix_start_again_and_go_stale() -> Result<()> {
        let clips = Arc::new(Clips::decode()?);
        let (mut cues, queue) = rtrb::RingBuffer::new(QUEUE);
        let mut mix = Mix::new(Arc::clone(&clips), queue);
        let [tick, accept] = [Sound::Move, Sound::Accept].map(|sound| &clips.0[sound as usize]);
        assert_eq!(mix.next(), [0.0; CHANNELS]);

        cues.push(cue(Sound::Move))?;
        cues.push(cue(Sound::Accept))?;
        mix.start();
        for at in 0..100 {
            let sum = [0, 1].map(|channel| tick[at][channel] + accept[at][channel]);
            assert_eq!(mix.next(), sum);
        }
        for _ in 100..accept.len().max(tick.len()) {
            mix.next();
        }
        assert_eq!(mix.next(), [0.0; CHANNELS], "both are over");

        cues.push(cue(Sound::Move))?;
        mix.start();
        for _ in 0..100 {
            mix.next();
        }
        cues.push(cue(Sound::Move))?;
        mix.start();
        assert!((0..tick.len()).all(|at| mix.next() == tick[at]));

        if let Some(asked) = Instant::now().checked_sub(STALE_AFTER) {
            cues.push(Cue {
                play: Sound::Move.into(),
                asked,
            })?;
        }
        mix.start();
        assert!((0..tick.len()).all(|_| mix.next() == [0.0; CHANNELS]));
        Ok(())
    }

    /// Serves sounds in the graph of `dir`, as the shell does in its own.
    fn serve_in(dir: &Path) -> Result<SoundSender> {
        let socket = dir.join("pipewire-0");
        let clips = Arc::new(Clips::decode()?);
        let (sender, asked) = pw::channel::channel();
        thread::spawn(move || serve("sounds", socket.to_str(), &clips, asked));
        Ok(sender)
    }

    fn send(sender: &SoundSender, play: impl Into<Play>) -> Result<()> {
        sender
            .send(play.into())
            .map_err(|_| anyhow!("the thread of the sounds ended"))
    }

    /// The loudest sample of each second from the first sound on.
    fn loudness(capture: &Capture) -> Result<Vec<f32>> {
        let first = capture
            .sound_start(THRESHOLD)
            .context("nothing was heard")?;
        Ok(capture
            .window(first, capture.duration())
            .chunks(SAMPLE_RATE as usize)
            .map(|second| second.iter().fold(0.0, |peak: f32, s| s.abs().max(peak)))
            .collect())
    }

    #[test]
    fn sounds_reach_the_output_before_and_after_the_stream_rests() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let graph = PipeWire::start(dir.path())?;
        let sounds = serve_in(dir.path())?;
        let recording = graph.record(&dir.path().join("sounds.wav"))?;
        send(&sounds, Sound::Launch)?;
        thread::sleep(3 * ACTIVE_FOR);
        send(&sounds, Sound::Launch)?;
        thread::sleep(ACTIVE_FOR);
        let loudness = loudness(&recording.stop()?)?;

        let expected = 10_f32.powf(Sound::Launch.peak_db() / 20.0);
        let as_expected = |peak: f32| (peak / expected - 1.0).abs() < 0.2;
        assert!(as_expected(loudness[0]), "the first: {loudness:?}");
        assert!(loudness[1] < THRESHOLD, "silence between: {loudness:?}");
        assert!(
            loudness[2..].iter().copied().any(as_expected),
            "the second: {loudness:?}"
        );
        Ok(())
    }

    #[test]
    fn a_sound_on_one_side_leaves_the_other_silent() -> Result<()> {
        const PEAK_DB: f32 = -6.0;
        let dir = tempfile::tempdir()?;
        let graph = PipeWire::start(dir.path())?;
        let sounds = serve_in(dir.path())?;
        for right in [false, true] {
            let recording = graph.record(&dir.path().join(format!("right-{right}.wav")))?;
            send(&sounds, Play::on_one_side(Sound::Launch, right, PEAK_DB))?;
            thread::sleep(ACTIVE_FOR);
            let mut peaks = recording.stop()?.peaks();
            if right {
                peaks.reverse();
            }
            let [asked, other] = peaks;
            assert!((20.0 * asked.log10() - PEAK_DB).abs() < 1.5, "{asked}");
            assert!(other < THRESHOLD, "{other}");
        }
        Ok(())
    }

    #[test]
    fn sounds_come_back_with_an_output_and_with_a_new_server() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let graph = PipeWire::start(dir.path())?;
        let sounds = serve_in(dir.path())?;
        graph.remove_sink(SINK_NAME)?;
        for _ in 0..2 * QUEUE {
            send(&sounds, Sound::Move)?;
        }
        thread::sleep(ACTIVE_FOR + STALE_AFTER);
        graph.add_sink(SINK_NAME)?;
        let recording = graph.record(&dir.path().join("output.wav"))?;
        send(&sounds, Sound::Launch)?;
        thread::sleep(ACTIVE_FOR);
        loudness(&recording.stop()?).context("with the output back")?;

        drop(graph);
        send(&sounds, Sound::Move)?;
        for entry in fs::read_dir(dir.path())? {
            let path = entry?.path();
            if path.is_dir() {
                fs::remove_dir_all(path)?;
            } else {
                fs::remove_file(path)?;
            }
        }
        let graph = PipeWire::start(dir.path())?;
        let recording = graph.record(&dir.path().join("server.wav"))?;
        send(&sounds, Sound::Launch)?;
        thread::sleep(ACTIVE_FOR);
        loudness(&recording.stop()?).context("with a new server")?;
        Ok(())
    }
}
