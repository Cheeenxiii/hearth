//! Plays tones, or clicks, as a game does: `player <channel>=<Hz>... [clicks] [<property>=<value>...]`.
//!
//! Each channel, such as `FL`, has a tone at [`LEVEL`]. With `clicks` there is one sample at
//! full scale instead, at the start of a buffer, about every 100 ms, and the time of the write
//! on standard output, in nanoseconds of `CLOCK_MONOTONIC`. The properties are given to the
//! sound server for the client and for the stream.

use std::f64::consts::TAU;
use std::io::{Cursor, Write as _};
use std::sync::mpsc;
use std::thread;

use anyhow::{Context as _, Result, anyhow, bail};
use pipewire as pw;
use pw::properties::PropertiesBox;
use pw::spa;
use pw::spa::param::audio::{AudioFormat, AudioInfoRaw, MAX_CHANNELS};
use rustix::time::{ClockId, clock_gettime};

const RATE: u32 = 48_000;
const LEVEL: f64 = 0.25;
const CLICKS_EVERY: usize = RATE as usize / 10;

/// What the process callback plays.
struct Player {
    tones: Vec<f64>,
    clicks: Option<mpsc::Sender<u64>>,
    frame: usize,
    /// The frame from which the next buffer has a click.
    next_click: usize,
}

impl Player {
    fn fill(&mut self, buffer: &mut [f32]) {
        let channels = self.tones.len();
        if let Some(written) = &self.clicks {
            buffer.fill(0.0);
            if self.frame >= self.next_click {
                self.next_click = self.frame + CLICKS_EVERY;
                buffer[..channels].fill(1.0);
                let now = clock_gettime(ClockId::Monotonic);
                let _ = written.send(now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64);
            }
            self.frame += buffer.len() / channels;
            return;
        }
        for frame in buffer.chunks_exact_mut(channels) {
            for (sample, tone) in frame.iter_mut().zip(&self.tones) {
                let turns = self.frame as f64 * tone / f64::from(RATE);
                *sample = (LEVEL * (TAU * turns.fract()).sin()) as f32;
            }
            self.frame += 1;
        }
    }
}

fn position(channel: &str) -> Option<u32> {
    Some(match channel {
        "MONO" => spa::sys::SPA_AUDIO_CHANNEL_MONO,
        "FL" => spa::sys::SPA_AUDIO_CHANNEL_FL,
        "FR" => spa::sys::SPA_AUDIO_CHANNEL_FR,
        "FC" => spa::sys::SPA_AUDIO_CHANNEL_FC,
        "LFE" => spa::sys::SPA_AUDIO_CHANNEL_LFE,
        "RL" => spa::sys::SPA_AUDIO_CHANNEL_RL,
        "RR" => spa::sys::SPA_AUDIO_CHANNEL_RR,
        _ => return None,
    })
}

fn main() -> Result<()> {
    let mut positions = [0; MAX_CHANNELS];
    let mut tones = Vec::new();
    let mut properties = Vec::new();
    let mut clicks = None;
    for argument in std::env::args().skip(1) {
        if argument == "clicks" {
            let (written, writes) = mpsc::channel::<u64>();
            clicks = Some(written);
            thread::spawn(move || {
                for time in writes {
                    println!("{time}");
                    let _ = std::io::stdout().flush();
                }
            });
            continue;
        }
        let Some((key, value)) = argument.split_once('=') else {
            bail!("unknown argument {argument}");
        };
        if let Some(position) = position(key) {
            positions[tones.len()] = position;
            tones.push(value.parse()?);
        } else {
            properties.push((key.to_owned(), value.to_owned()));
        }
    }

    pw::init();
    let main_loop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main_loop, None)?;
    let with_given = |mut all: PropertiesBox| {
        for (key, value) in &properties {
            all.insert(key.as_str(), value.as_str());
        }
        all
    };
    let core = context.connect_rc(Some(with_given(PropertiesBox::new())))?;
    let stream = pw::stream::StreamRc::new(
        core,
        "player",
        with_given(pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => "Playback",
            *pw::keys::MEDIA_ROLE => "Game",
        }),
    )?;

    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(RATE);
    info.set_channels(tones.len() as u32);
    info.set_position(positions);
    let frame_size = tones.len() * size_of::<f32>();
    let _listener = stream
        .add_local_listener_with_user_data(Player {
            tones,
            clicks,
            frame: 0,
            next_click: 0,
        })
        .process(move |stream, player| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let requested = buffer.requested() as usize;
            let Some(data) = buffer.datas_mut().first_mut() else {
                return;
            };
            let mut size = 0;
            if let Some(bytes) = data.data() {
                let mut frames = bytes.len() / frame_size;
                if requested > 0 {
                    frames = frames.min(requested);
                }
                size = frames * frame_size;
                let mut samples = vec![0.0; size / size_of::<f32>()];
                player.fill(&mut samples);
                for (to, from) in bytes.chunks_exact_mut(size_of::<f32>()).zip(samples) {
                    to.copy_from_slice(&from.to_le_bytes());
                }
            }
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = frame_size as i32;
            *chunk.size_mut() = size as u32;
        })
        .register()?;
    let format = spa::pod::serialize::PodSerializer::serialize(
        Cursor::new(Vec::new()),
        &spa::pod::Value::Object(spa::pod::Object {
            type_: spa::sys::SPA_TYPE_OBJECT_Format,
            id: spa::sys::SPA_PARAM_EnumFormat,
            properties: info.into(),
        }),
    )
    .map_err(|error| anyhow!("cannot describe the format: {error:?}"))?
    .0
    .into_inner();
    stream.connect(
        spa::utils::Direction::Output,
        None,
        pw::stream::StreamFlags::AUTOCONNECT
            | pw::stream::StreamFlags::MAP_BUFFERS
            | pw::stream::StreamFlags::RT_PROCESS,
        &mut [spa::pod::Pod::from_bytes(&format).context("invalid format")?],
    )?;
    main_loop.run();
    Ok(())
}
