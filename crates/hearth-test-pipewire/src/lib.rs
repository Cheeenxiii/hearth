//! A private PipeWire graph for the level 2 scenarios: a null sink that is
//! the default sink, and a recorder on its monitor, so a test hears exactly
//! what the game host plays.
//!
//! The graph is `pipewire` with `pipewire.conf` from this directory,
//! `wireplumber` for the autoconnect policy, and a private session bus
//! because WirePlumber refuses to start without one. Nothing here touches
//! the user's own PipeWire: everything lives in the given runtime directory.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, bail, ensure};
use rustix::process::{Pid, Signal, kill_process};

/// Upper bound for the graph to come up and for a recording to finish.
const TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(50);

/// Name of the null sink every stream connects to.
pub const SINK_NAME: &str = "hearth-test-sink";

/// Sample rate of the graph and of recordings.
pub const SAMPLE_RATE: u32 = 48_000;

/// A running private graph, torn down when dropped.
pub struct PipeWire {
    runtime_dir: PathBuf,
    bus_address: String,
    daemons: Vec<Child>,
}

impl PipeWire {
    /// Starts the bus, the graph and the session manager in `runtime_dir`,
    /// which must be empty and short enough for a socket path. Returns once
    /// the null sink is the default sink, so a stream that connects next is
    /// linked to it.
    pub fn start(runtime_dir: &Path) -> anyhow::Result<PipeWire> {
        let bus_address = format!("unix:path={}", runtime_dir.join("bus").display());
        let mut graph = PipeWire {
            runtime_dir: runtime_dir.to_owned(),
            bus_address,
            daemons: Vec::new(),
        };

        let address = graph.bus_address.clone();
        graph.spawn(
            "dbus-daemon",
            &["--session", "--nofork", "--address", &address],
        )?;
        graph.wait_until(|| runtime_dir.join("bus").exists(), "the session bus")?;

        graph.spawn(
            "pipewire",
            &[
                "--config",
                concat!(env!("CARGO_MANIFEST_DIR"), "/src/pipewire.conf"),
            ],
        )?;
        graph.wait_until(
            || runtime_dir.join("pipewire-0").exists(),
            "the PipeWire socket",
        )?;

        graph.spawn("wireplumber", &[])?;
        // It stays for as long as the graph: PipeWire before 1.6.9 stops
        // telling its clients of the default sink once a client that asked
        // for it left too early.
        graph.spawn("pw-metadata", &["--monitor", "0", "default.audio.sink"])?;
        graph.wait_until(
            || {
                fs::read_to_string(graph.log("pw-metadata"))
                    .is_ok_and(|sinks| sinks.contains(SINK_NAME))
            },
            "the default sink",
        )?;
        Ok(graph)
    }

    /// Every object of the graph as `pw-dump` prints it (JSON). Tests look
    /// for a stream's properties in it, for instance `"media.role": "Game"`.
    pub fn dump(&self) -> anyhow::Result<String> {
        let output = self
            .command("pw-dump")
            .output()
            .context("cannot run pw-dump")?;
        ensure!(output.status.success(), "pw-dump failed: {}", output.status);
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Adds a null sink called `name`, which WirePlumber prefers to the one
    /// in use, as it does Bluetooth headphones that connect.
    pub fn add_sink(&self, name: &str) -> anyhow::Result<()> {
        let props = format!(
            "{{ factory.name = support.null-audio-sink, node.name = {name}, \
             node.description = {name}, \
             media.class = Audio/Sink, audio.position = [ FL FR ], \
             priority.session = 2000, object.linger = true }}"
        );
        self.run("pw-cli", &["create-node", "adapter", &props])
    }

    /// Removes the sink `name`, as unplugging it does.
    pub fn remove_sink(&self, name: &str) -> anyhow::Result<()> {
        self.run("pw-cli", &["destroy", name])
    }

    fn run(&self, program: &str, args: &[&str]) -> anyhow::Result<()> {
        let output = self
            .command(program)
            .args(args)
            .output()
            .with_context(|| format!("cannot run {program}"))?;
        ensure!(
            output.status.success(),
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    }

    /// Starts recording what reaches the default sink into the WAV file
    /// `path`, as 48 kHz stereo f32.
    pub fn record(&self, path: &Path) -> anyhow::Result<Recording> {
        let mut recorder = self.command("pw-record");
        recorder
            .args(["--target", SINK_NAME, "--rate"])
            .arg(SAMPLE_RATE.to_string())
            .args([
                "--channels",
                "2",
                "--format",
                "f32",
                "-P",
                "{ stream.capture.sink=true }",
            ])
            .arg(path);
        let log = path.with_extension("log");
        let mut child = recorder
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(File::create(&log)?)
            .spawn()
            .context("cannot start pw-record")?;
        let started = self.wait_until(
            || fs::metadata(path).is_ok_and(|file| file.len() > 44),
            "the recording to start",
        );
        if let Err(error) = started {
            // Reaped here: the recorder never became a `Recording`.
            let _ = child.kill();
            let _ = child.wait();
            let log = fs::read_to_string(&log).unwrap_or_default();
            return Err(error.context(format!("pw-record log:\n{log}")));
        }
        Ok(Recording {
            child,
            started: Instant::now(),
            path: path.to_owned(),
        })
    }

    /// A command of the graph's tools, aimed at this graph only.
    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env("XDG_RUNTIME_DIR", &self.runtime_dir)
            .env("XDG_STATE_HOME", self.runtime_dir.join("state"))
            .env("XDG_CONFIG_HOME", self.runtime_dir.join("config"))
            .env("XDG_CACHE_HOME", self.runtime_dir.join("cache"))
            .env("DBUS_SESSION_BUS_ADDRESS", &self.bus_address)
            .env_remove("PIPEWIRE_REMOTE")
            .env_remove("PIPEWIRE_RUNTIME_DIR")
            .env_remove("PIPEWIRE_CONFIG_DIR")
            .env_remove("PIPEWIRE_CONFIG_NAME")
            .env_remove("WIREPLUMBER_CONFIG_DIR")
            .stdin(Stdio::null());
        command
    }

    fn spawn(&mut self, program: &str, args: &[&str]) -> anyhow::Result<()> {
        let log = File::create(self.log(program))?;
        let child = self
            .command(program)
            .args(args)
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .with_context(|| format!("cannot start {program}"))?;
        self.daemons.push(child);
        Ok(())
    }

    fn wait_until(&self, mut condition: impl FnMut() -> bool, what: &str) -> anyhow::Result<()> {
        let deadline = Instant::now() + TIMEOUT;
        while !condition() {
            if Instant::now() > deadline {
                bail!("{what} did not appear within {TIMEOUT:?}{}", self.logs());
            }
            thread::sleep(POLL);
        }
        Ok(())
    }

    fn log(&self, program: &str) -> PathBuf {
        self.runtime_dir.join(format!("{program}.log"))
    }

    /// The daemons' logs, for the message of a failed wait.
    fn logs(&self) -> String {
        ["dbus-daemon", "pipewire", "wireplumber", "pw-metadata"]
            .iter()
            .filter_map(|name| {
                let log = fs::read_to_string(self.log(name)).ok()?;
                Some(format!("\n--- {name} ---\n{log}"))
            })
            .collect()
    }
}

impl Drop for PipeWire {
    fn drop(&mut self) {
        // Session manager first, so it does not react to the server leaving.
        for daemon in self.daemons.iter_mut().rev() {
            let _ = daemon.kill();
            let _ = daemon.wait();
        }
    }
}

/// A recording in progress.
pub struct Recording {
    child: Child,
    /// When its first samples were seen.
    started: Instant,
    path: PathBuf,
}

impl Recording {
    /// Ends the recording and returns what the sink received since it started.
    pub fn stop(mut self) -> anyhow::Result<Capture> {
        let pid = i32::try_from(self.child.id())
            .ok()
            .and_then(Pid::from_raw)
            .context("invalid pw-record pid")?;
        let recorded_for = self.started.elapsed();
        // SIGINT makes pw-record finish the WAV header.
        kill_process(pid, Signal::INT).context("cannot stop pw-record")?;
        let deadline = Instant::now() + TIMEOUT;
        while self.child.try_wait()?.is_none() {
            if Instant::now() > deadline {
                self.child.kill()?;
                self.child.wait()?;
                bail!("pw-record did not stop within {TIMEOUT:?}");
            }
            thread::sleep(POLL);
        }
        Capture::from_wav(&fs::read(&self.path)?, recorded_for)
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        // Already reaped after `stop`; killing a finished child is an error to ignore.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Interleaved stereo f32 samples at [`SAMPLE_RATE`].
pub struct Capture {
    samples: Vec<f32>,
    recorded_for: Duration,
}

impl Capture {
    /// Reads the `data` chunk of an f32 stereo WAV file.
    fn from_wav(wav: &[u8], recorded_for: Duration) -> anyhow::Result<Capture> {
        ensure!(
            wav.len() >= 12 && &wav[..4] == b"RIFF" && &wav[8..12] == b"WAVE",
            "not a WAV file"
        );
        let mut offset = 12;
        while offset + 8 <= wav.len() {
            let id = &wav[offset..offset + 4];
            let size = u32::from_le_bytes(wav[offset + 4..offset + 8].try_into()?) as usize;
            let body = offset + 8;
            if id == b"fmt " {
                let format = u16::from_le_bytes(wav[body..body + 2].try_into()?);
                let channels = u16::from_le_bytes(wav[body + 2..body + 4].try_into()?);
                let rate = u32::from_le_bytes(wav[body + 4..body + 8].try_into()?);
                let bits = u16::from_le_bytes(wav[body + 14..body + 16].try_into()?);
                ensure!(
                    (format, channels, rate, bits) == (3, 2, SAMPLE_RATE, 32),
                    "unexpected WAV format {format}/{channels} ch/{rate} Hz/{bits} bit"
                );
            } else if id == b"data" {
                // A recorder killed early leaves the size unset: take the rest.
                let end = if size == 0 || body + size > wav.len() {
                    wav.len()
                } else {
                    body + size
                };
                let samples = wav[body..end]
                    .chunks_exact(4)
                    .map(|bytes| f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
                    .collect();
                return Ok(Capture {
                    samples,
                    recorded_for,
                });
            }
            offset = body + size + (size & 1);
        }
        bail!("WAV file without data")
    }

    /// The length of the recording.
    pub fn duration(&self) -> Duration {
        Duration::from_secs_f64((self.samples.len() / 2) as f64 / f64::from(SAMPLE_RATE))
    }

    /// Time missing from the recording: on a loaded machine the recorder
    /// misses audio cycles, and what follows them moves closer.
    pub fn lost(&self) -> Duration {
        self.recorded_for.saturating_sub(self.duration())
    }

    /// The magnitude of the loudest sample on the left and on the right.
    pub fn peaks(&self) -> [f32; 2] {
        [0, 1].map(|side| {
            let samples = self.samples.iter().skip(side).step_by(2);
            samples.fold(0.0, |peak, sample| sample.abs().max(peak))
        })
    }

    /// The left channel between `from` and `to` after the start of the recording.
    pub fn window(&self, from: Duration, to: Duration) -> Vec<f32> {
        let frame = |time: Duration| (time.as_secs_f64() * f64::from(SAMPLE_RATE)) as usize;
        self.samples
            .iter()
            .step_by(2)
            .skip(frame(from))
            .take(frame(to).saturating_sub(frame(from)))
            .copied()
            .collect()
    }

    /// The left channel from the first sample whose magnitude exceeds
    /// `threshold`, or `None` if the recording is silent.
    pub fn sound_start(&self, threshold: f32) -> Option<Duration> {
        let index = self
            .samples
            .iter()
            .step_by(2)
            .position(|sample| sample.abs() > threshold)?;
        Some(Duration::from_secs_f64(
            index as f64 / f64::from(SAMPLE_RATE),
        ))
    }

    /// The longest run of consecutive `block`-long stretches of the left
    /// channel whose RMS is below `threshold`, as its start and end in the
    /// recording. Positions come from the recording itself, so they do not
    /// depend on when the recorder started relative to the test's clock.
    pub fn longest_silence(&self, block: Duration, threshold: f64) -> Option<(Duration, Duration)> {
        let left: Vec<f32> = self.samples.iter().step_by(2).copied().collect();
        let block_frames = ((block.as_secs_f64() * f64::from(SAMPLE_RATE)) as usize).max(1);
        let mut longest: Option<(usize, usize)> = None;
        let mut run_start = None;
        // A trailing partial block is dropped: its RMS is not comparable.
        for (index, chunk) in left.chunks_exact(block_frames).enumerate() {
            if rms(chunk) < threshold {
                let start = *run_start.get_or_insert(index);
                if longest.is_none_or(|(from, to)| index + 1 - start > to - from) {
                    longest = Some((start, index + 1));
                }
            } else {
                run_start = None;
            }
        }
        longest.map(|(from, to)| {
            let at = |blocks: usize| {
                Duration::from_secs_f64((blocks * block_frames) as f64 / f64::from(SAMPLE_RATE))
            };
            (at(from), at(to))
        })
    }
}

/// Root mean square of `samples`.
pub fn rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (sum / samples.len() as f64).sqrt()
}

/// The frequency in `[low, high]` Hz, in 1 Hz steps, at which a mono signal
/// recorded at [`SAMPLE_RATE`] has the most energy, by Goertzel's algorithm.
/// The peak of a pure tone is about `SAMPLE_RATE / samples.len()` Hz wide, so
/// pass a window of one second or less; the cost is `(high - low) * samples.len()`.
pub fn dominant_frequency(samples: &[f32], low: u32, high: u32) -> Option<u32> {
    let power = |frequency: u32| {
        let w = std::f64::consts::TAU * f64::from(frequency) / f64::from(SAMPLE_RATE);
        let coefficient = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0_f64, 0.0_f64);
        for &sample in samples {
            let s = f64::from(sample) + coefficient * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        s1 * s1 + s2 * s2 - coefficient * s1 * s2
    };
    (low..=high).max_by(|a, b| power(*a).total_cmp(&power(*b)))
}
