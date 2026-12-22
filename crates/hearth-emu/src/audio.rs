//! Game audio: one PipeWire playback stream.
//!
//! The core's samples are resampled to 48 kHz f32 stereo on the caller's
//! thread and handed to PipeWire's process callback through a lock-free ring.
//! 48 kHz is Hearth's graph rate, so the stream adapter has nothing to convert;
//! on a graph at another rate PipeWire's own adapter converts.
//!
//! Emulation follows the display or the wall clock while the device clock
//! drifts, so the resampling ratio follows the game's speed, and the ring's
//! fill level by at most 0.5 % (see [`rate`]). The fill target is [`TARGET_LATENCY_MS`].

mod playout;
mod producer;
mod rate;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow};
use pipewire as pw;
use pw::spa;
use pw::spa::pod::Pod;

use playout::{Fill, Playout};
use producer::{CHANNELS, OUTPUT_RATE, Producer};

/// Samples held between the producer and the device, in milliseconds.
///
/// The old project needed about 80 ms to ride out producer stalls of 65-72 ms
/// without an underrun. This host runs one core frame per `wl_surface.frame`
/// callback, which removes the stalls of a free-running emulation loop, but
/// the compositor can still delay a frame callback (repaint, overlay changes,
/// a busy CPU), and an underrun is an audible glitch followed by silence while
/// the buffer refills. 80 ms is kept: it is the measured margin, and the
/// latency it adds is about five frames, below what a game with a 60 Hz
/// display loop makes noticeable. The ring's capacity is three times that.
const TARGET_LATENCY_MS: usize = 80;

const TARGET_FRAMES: usize = OUTPUT_RATE as usize * TARGET_LATENCY_MS / 1000;
const RING_SAMPLES: usize = 3 * TARGET_FRAMES * CHANNELS;

/// Quantum requested from the graph: 10.7 ms. The ring absorbs scheduling
/// jitter, so the stream does not need a larger one.
const NODE_LATENCY: &str = "512/48000";

/// The largest buffer the process callback fills in one call, in frames.
const MAX_CALLBACK_FRAMES: usize = 8192;

/// Output frames between two checks for glitches worth logging (60 s). A
/// stream that failed keeps dropping samples, so the interval keeps the log quiet.
const REPORT_INTERVAL_FRAMES: u64 = 60 * OUTPUT_RATE as u64;

const BYTES_PER_FRAME: usize = CHANNELS * size_of::<f32>();

/// State shared by the producer's thread and the process callback.
struct Shared {
    /// Only the callback uses it, and only through `try_lock`; `pause` locks it
    /// to empty the ring.
    playout: Mutex<Playout>,
    /// False while corked, so a callback still in flight after `pause` plays
    /// silence and is not counted as an underrun.
    active: AtomicBool,
    underruns: AtomicU64,
}

impl Shared {
    /// Called from the process callback: never blocks, never allocates.
    fn fill(&self, out: &mut [f32]) {
        if !self.active.load(Ordering::Acquire) {
            out.fill(0.0);
            return;
        }
        match self.playout.try_lock() {
            Ok(mut playout) => {
                if playout.fill(out) == Fill::Underrun {
                    self.underruns.fetch_add(1, Ordering::Relaxed);
                }
            }
            Err(_) => out.fill(0.0),
        }
    }
}

enum Command {
    Pause(mpsc::Sender<Result<(), String>>),
    Resume(mpsc::Sender<Result<(), String>>),
    Quit,
}

/// Buffer glitches already reported, so each report states only new ones.
#[derive(Default)]
struct Reported {
    at_frame: u64,
    underruns: u64,
    dropped_samples: u64,
}

/// The game's audio output.
pub struct Audio {
    producer: Producer,
    shared: Arc<Shared>,
    commands: pw::channel::Sender<Command>,
    thread: Option<JoinHandle<()>>,
    paused: bool,
    reported: Reported,
}

impl Audio {
    /// Connects one stereo playback stream and starts it. `source_rate` is the
    /// core's sample rate in Hz (e.g. 32768.0 for mGBA).
    pub fn connect(application_id: &str, source_rate: f64) -> Result<Audio> {
        let (ring_producer, ring_consumer) = rtrb::RingBuffer::new(RING_SAMPLES);
        let producer = Producer::new(ring_producer, RING_SAMPLES, TARGET_FRAMES, source_rate)?;
        let shared = Arc::new(Shared {
            playout: Mutex::new(Playout::new(ring_consumer, TARGET_FRAMES * CHANNELS)),
            active: AtomicBool::new(true),
            underruns: AtomicU64::new(0),
        });

        let (commands, command_receiver) = pw::channel::channel();
        let (ready_sender, ready_receiver) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("hearth-audio".into())
            .spawn({
                let shared = Arc::clone(&shared);
                let application_id = application_id.to_owned();
                move || {
                    let result = run(&application_id, &shared, command_receiver, &ready_sender);
                    if let Err(error) = result {
                        // After startup the game continues silent; before it,
                        // `connect` receives the error through the ready channel.
                        if ready_sender.send(Err(format!("{error:#}"))).is_err() {
                            tracing::error!(error = %format!("{error:#}"), "audio stopped");
                        }
                    }
                }
            })
            .context("cannot start the audio thread")?;

        let mut audio = Audio {
            producer,
            shared,
            commands,
            thread: Some(thread),
            paused: false,
            reported: Reported::default(),
        };
        match ready_receiver.recv() {
            Ok(Ok(())) => Ok(audio),
            Ok(Err(message)) => {
                audio.join();
                Err(anyhow!(message))
            }
            Err(_) => {
                audio.join();
                Err(anyhow!("audio thread exited during startup"))
            }
        }
    }

    /// Queues interleaved stereo i16 samples produced by the core at the
    /// source rate. Never blocks; called once or more per emulated frame.
    /// Samples pushed while paused are dropped.
    pub fn push(&mut self, samples: &[i16]) {
        if self.paused {
            return;
        }
        self.producer.push(samples);
        self.report_glitches();
    }

    /// The core changed its timing (`RETRO_ENVIRONMENT_SET_SYSTEM_AV_INFO`).
    pub fn set_source_rate(&mut self, rate: f64) {
        if let Err(error) = self.producer.set_source_rate(rate) {
            tracing::error!(error = %format!("{error:#}"), "keeping the previous audio sample rate");
        }
    }

    /// The game runs `speed` times as fast as its own rate, to follow the
    /// display. Called for every displayed frame: the speed is measured, so it
    /// changes a little each time.
    pub fn set_speed(&mut self, speed: f64) {
        self.producer.set_speed(speed);
    }

    /// Corks the stream and discards every buffered sample, including what
    /// PipeWire holds. Returns once done.
    pub fn pause(&mut self) -> Result<()> {
        if self.paused {
            return Ok(());
        }
        self.paused = true;
        self.shared.active.store(false, Ordering::Release);
        let corked = self.request(Command::Pause);

        // The stream no longer plays and the producer is this thread, so after
        // the lock is taken (waiting out a callback in flight) nothing refills it.
        match self.shared.playout.lock() {
            Ok(mut playout) => playout.discard(),
            Err(_) => return Err(anyhow!("the audio buffer is poisoned")),
        }
        self.producer.reset();
        corked.context("cannot cork the audio stream")
    }

    /// Uncorks. Playback restarts with the next pushed samples.
    pub fn resume(&mut self) -> Result<()> {
        if !self.paused {
            return Ok(());
        }
        self.paused = false;
        self.shared.active.store(true, Ordering::Release);
        self.request(Command::Resume)
            .context("cannot uncork the audio stream")
    }

    /// Sends a command to the PipeWire thread and waits for its answer. A
    /// stream that is gone has nothing to cork, so that is not an error.
    fn request(&self, command: fn(mpsc::Sender<Result<(), String>>) -> Command) -> Result<()> {
        let (reply_sender, reply) = mpsc::channel();
        if self.commands.send(command(reply_sender)).is_err() {
            return Ok(());
        }
        match reply.recv() {
            Ok(result) => result.map_err(|message| anyhow!(message)),
            Err(_) => Ok(()),
        }
    }

    fn report_glitches(&mut self) {
        let written = self.producer.frames_produced();
        if written < self.reported.at_frame + REPORT_INTERVAL_FRAMES {
            return;
        }
        self.reported.at_frame = written;
        let underruns = self.shared.underruns.load(Ordering::Relaxed);
        let dropped = self.producer.dropped_samples();
        if underruns != self.reported.underruns || dropped != self.reported.dropped_samples {
            tracing::warn!(
                underruns = underruns - self.reported.underruns,
                dropped_samples = dropped - self.reported.dropped_samples,
                "audio buffer glitches in the last minute"
            );
            self.reported.underruns = underruns;
            self.reported.dropped_samples = dropped;
        }
    }

    fn join(&mut self) {
        // A send error means the thread already ended.
        let _ = self.commands.send(Command::Quit);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the audio thread panicked");
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.join();
    }
}

/// State owned by the process callback.
struct CallbackState {
    shared: Arc<Shared>,
    scratch: Vec<f32>,
}

/// The PipeWire thread: builds the stream, reports readiness, then serves
/// commands until told to quit.
fn run(
    application_id: &str,
    shared: &Arc<Shared>,
    commands: pw::channel::Receiver<Command>,
    ready: &mpsc::Sender<Result<(), String>>,
) -> Result<()> {
    pw::init();
    let main_loop = pw::main_loop::MainLoopRc::new(None).context("cannot create the loop")?;
    let context = pw::context::ContextRc::new(&main_loop, None).context("cannot create context")?;
    let core = context
        .connect_rc(None)
        .context("cannot connect to the PipeWire server")?;

    let _core_listener = core
        .add_listener_local()
        .error(|id, seq, res, message| {
            tracing::error!(id, seq, res, message, "PipeWire error");
        })
        .register();

    let stream = pw::stream::StreamRc::new(
        core.clone(),
        "hearth-emu",
        pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => "Playback",
            *pw::keys::MEDIA_ROLE => "Game",
            *pw::keys::APP_ID => application_id,
            *pw::keys::NODE_NAME => "hearth-emu",
            *pw::keys::NODE_LATENCY => NODE_LATENCY,
        },
    )
    .context("cannot create the stream")?;

    let _listener = stream
        .add_local_listener_with_user_data(CallbackState {
            shared: Arc::clone(shared),
            scratch: vec![0.0; MAX_CALLBACK_FRAMES * CHANNELS],
        })
        .state_changed(|_, _, old, new| {
            if let pw::stream::StreamState::Error(message) = &new {
                tracing::error!(message, "audio stream failed, continuing without sound");
            } else {
                tracing::debug!(?old, ?new, "audio stream state");
            }
        })
        .process(process)
        .register()
        .context("cannot register the stream listener")?;

    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(OUTPUT_RATE);
    info.set_channels(CHANNELS as u32);
    let mut position = [0; spa::param::audio::MAX_CHANNELS];
    position[0] = spa::sys::SPA_AUDIO_CHANNEL_FL;
    position[1] = spa::sys::SPA_AUDIO_CHANNEL_FR;
    info.set_position(position);
    let format = spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(spa::pod::Object {
            type_: spa::sys::SPA_TYPE_OBJECT_Format,
            id: spa::sys::SPA_PARAM_EnumFormat,
            properties: info.into(),
        }),
    )
    .map_err(|error| anyhow!("cannot serialize the audio format: {error:?}"))?
    .0
    .into_inner();
    let mut params = [Pod::from_bytes(&format).context("invalid audio format pod")?];

    stream
        .connect(
            spa::utils::Direction::Output,
            None,
            pw::stream::StreamFlags::AUTOCONNECT
                | pw::stream::StreamFlags::MAP_BUFFERS
                | pw::stream::StreamFlags::RT_PROCESS,
            &mut params,
        )
        .context("cannot connect the stream")?;

    let _commands = commands.attach(main_loop.loop_(), {
        let main_loop = main_loop.clone();
        let stream = stream.clone();
        move |command| match command {
            Command::Pause(reply) => {
                // The reply channel closing means the caller stopped waiting.
                let _ = reply.send(cork(&stream));
            }
            Command::Resume(reply) => {
                let _ = reply.send(stream.set_active(true).map_err(|e| e.to_string()));
            }
            Command::Quit => main_loop.quit(),
        }
    });

    // The caller stopped waiting only if it dropped the receiver.
    let _ = ready.send(Ok(()));
    main_loop.run();

    // Disconnecting while the loop is stopped is the documented teardown order.
    if let Err(error) = stream.disconnect() {
        tracing::debug!(%error, "audio stream disconnect");
    }
    Ok(())
}

/// Deactivates the stream and drops what the graph still holds for it.
fn cork(stream: &pw::stream::Stream) -> Result<(), String> {
    stream.set_active(false).map_err(|e| e.to_string())?;
    stream.flush(false).map_err(|e| e.to_string())
}

/// The process callback. Real-time: it copies from the ring and nothing else.
fn process(stream: &pw::stream::Stream, state: &mut CallbackState) {
    let Some(mut buffer) = stream.dequeue_buffer() else {
        return;
    };
    let requested = usize::try_from(buffer.requested()).unwrap_or(usize::MAX);
    let Some(data) = buffer.datas_mut().first_mut() else {
        return;
    };
    let frames = match data.data() {
        Some(bytes) => {
            let mut frames = (bytes.len() / BYTES_PER_FRAME).min(MAX_CALLBACK_FRAMES);
            if requested > 0 {
                frames = frames.min(requested);
            }
            let samples = &mut state.scratch[..frames * CHANNELS];
            state.shared.fill(samples);
            for (target, sample) in bytes.chunks_exact_mut(size_of::<f32>()).zip(samples.iter()) {
                target.copy_from_slice(&sample.to_le_bytes());
            }
            frames
        }
        None => 0,
    };
    let chunk = data.chunk_mut();
    *chunk.offset_mut() = 0;
    *chunk.stride_mut() = BYTES_PER_FRAME as _;
    *chunk.size_mut() = (frames * BYTES_PER_FRAME) as _;
}
