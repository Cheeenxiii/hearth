//! A game, a stand-in for its unit, and the program that captures it.

use std::fs;
use std::io::{BufReader, Read, Write as _};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use hearth_test_pipewire::PipeWire;
use rustix::process::getuid;
use tempfile::TempDir;

const TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(20);

pub const RATE: usize = 48_000;

pub fn wait_until(what: &str, mut condition: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    while !condition()? {
        ensure!(Instant::now() < deadline, "{what}: not within {TIMEOUT:?}");
        thread::sleep(POLL);
    }
    Ok(())
}

/// A program of `examples/`, which `cargo test -p hearth-capture` builds, but not with `--test`.
fn example(name: &str) -> Result<String> {
    let test = std::env::current_exe()?;
    let profile = test
        .parent()
        .and_then(|deps| deps.parent())
        .context("the test is not where cargo puts it")?;
    let program = profile.join("examples").join(name);
    Ok(program.to_str().context("not a path in UTF-8")?.to_owned())
}

/// A process, killed when dropped.
pub struct Process(Child);

impl Process {
    pub fn id(&self) -> u32 {
        self.0.id()
    }

    /// SIGKILL: nothing of the program runs any more.
    pub fn kill(&mut self) -> Result<()> {
        self.0.kill()?;
        self.0.wait()?;
        Ok(())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.kill();
    }
}

/// A player of clicks.
pub struct Timed(Process);

impl Timed {
    /// Ends it, and returns when it wrote each click.
    pub fn stop(&mut self) -> Result<Vec<u64>> {
        self.0.kill()?;
        let mut times = String::new();
        let output = self.0.0.stdout.as_mut().context("no standard output")?;
        output.read_to_string(&mut times)?;
        times
            .lines()
            .map(|time| time.parse().context("not a time"))
            .collect()
    }
}

/// A control group with the name of a game unit.
pub struct Unit {
    name: String,
    /// The group made here. Without the right to make one, the service manager of the user
    /// makes one for each process.
    directory: Option<PathBuf>,
}

impl Unit {
    pub fn new() -> Result<Unit> {
        let uuid = fs::read_to_string("/proc/sys/kernel/random/uuid")?;
        let uuid = uuid.trim().replace('-', "");
        let directory = own_group()?.join(format!("hearth-game-{uuid}.service"));
        Ok(match fs::create_dir(&directory) {
            Ok(()) => Unit {
                name: format!("hearth-game-{uuid}.service"),
                directory: Some(directory),
            },
            Err(_) => Unit {
                name: format!("hearth-game-{uuid}.slice"),
                directory: None,
            },
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Starts `command` in the unit.
    fn spawn(&self, command: &Command) -> Result<Child> {
        let mut inside = match &self.directory {
            Some(directory) => {
                let mut shell = Command::new("sh");
                shell
                    .args(["-c", "echo $$ > \"$0\" && exec \"$@\""])
                    .arg(directory.join("cgroup.procs"));
                shell
            }
            None => {
                let runtime = format!("/run/user/{}", getuid().as_raw());
                let mut run = Command::new("systemd-run");
                run.args(["--user", "--scope", "--quiet", "--collect"])
                    .arg(format!("--slice={}", self.name))
                    .env(
                        "DBUS_SESSION_BUS_ADDRESS",
                        format!("unix:path={runtime}/bus"),
                    )
                    .env("XDG_RUNTIME_DIR", runtime);
                run
            }
        };
        inside.arg("env");
        for (key, value) in command.get_envs() {
            if let Some(value) = value {
                let mut variable = key.to_owned();
                variable.push("=");
                variable.push(value);
                inside.arg(variable);
            }
        }
        inside
            .arg(command.get_program())
            .args(command.get_args())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .context("cannot start a process of the game")
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        if let Some(directory) = &self.directory {
            let _ = fs::remove_dir(directory);
        }
    }
}

/// Where the group of this process is in the unified hierarchy.
fn own_group() -> Result<PathBuf> {
    let mounts = fs::read_to_string("/proc/mounts")?;
    let mount = mounts
        .lines()
        .find_map(|line| {
            let mut fields = line.split(' ').skip(1);
            let mount = fields.next()?;
            (fields.next()? == "cgroup2").then_some(mount)
        })
        .context("no unified hierarchy of control groups")?;
    let groups = fs::read_to_string("/proc/self/cgroup")?;
    let own = groups
        .lines()
        .find_map(|line| line.strip_prefix("0::/"))
        .context("this process is in no control group")?;
    Ok(PathBuf::from(mount).join(own))
}

/// A graph and a game on it.
pub struct Console {
    pub graph: PipeWire,
    pub unit: Unit,
    pub directory: TempDir,
}

impl Console {
    pub fn start() -> Result<Console> {
        let directory = tempfile::tempdir()?;
        let runtime = directory.path().join("run");
        fs::create_dir(&runtime)?;
        Ok(Console {
            graph: PipeWire::start(&runtime)?,
            unit: Unit::new()?,
            directory,
        })
    }

    /// Plays as `examples/player.rs` says, from the game.
    pub fn play(&self, arguments: &[&str]) -> Result<Process> {
        Ok(Process(self.unit.spawn(&self.player(arguments)?)?))
    }

    /// The same with clicks, whose times are kept.
    pub fn play_timed(&self, arguments: &[&str]) -> Result<Timed> {
        Ok(Timed(self.play(arguments)?))
    }

    /// Plays from another program than the game.
    pub fn play_outside(&self, arguments: &[&str]) -> Result<Process> {
        Ok(Process(self.player(arguments)?.spawn()?))
    }

    fn player(&self, arguments: &[&str]) -> Result<Command> {
        let mut command = self.graph.command(&example("player")?);
        command.args(arguments);
        Ok(command)
    }

    pub fn capture(&self, mode: &str) -> Result<Capture> {
        let mut command = self.graph.command(&example("capture-sound")?);
        Capture::start(command.args([self.unit.name(), mode]))
    }

    /// Runs one of the tools of the graph.
    pub fn run(&self, program: &str, arguments: &[&str]) -> Result<String> {
        let output = self.graph.command(program).args(arguments).output()?;
        ensure!(output.status.success(), "{program}: {output:?}");
        Ok(String::from_utf8(output.stdout)?)
    }

    /// The names of what is linked to the node `name`.
    pub fn linked_to(&self, name: &str) -> Result<Vec<String>> {
        let links = self.run("pw-link", &["--links"])?;
        let of_node = |line: &str| line.starts_with(&format!("{name}:"));
        Ok(links
            .lines()
            .skip_while(|line| !of_node(line))
            .take_while(|line| of_node(line) || line.starts_with(' '))
            .filter_map(|line| line.trim_start().strip_prefix("|<- "))
            .map(str::to_owned)
            .collect())
    }
}

/// One block, as `examples/capture-sound.rs` writes it.
pub struct Block {
    pub time: u64,
    pub arrival: u64,
    pub follows: bool,
    pub samples: Vec<f32>,
}

impl Block {
    fn read(input: &mut impl Read) -> std::io::Result<Block> {
        let mut header = [0; 24];
        input.read_exact(&mut header)?;
        let [time, arrival, rest] = [0, 8, 16].map(|at| {
            let mut bytes = [0; 8];
            bytes.copy_from_slice(&header[at..at + 8]);
            u64::from_ne_bytes(bytes)
        });
        let [follows, frames] = [rest as u32, (rest >> 32) as u32];
        let mut bytes = vec![0; frames as usize * 8];
        input.read_exact(&mut bytes)?;
        let samples = bytes
            .chunks_exact(4)
            .map(|sample| f32::from_ne_bytes([sample[0], sample[1], sample[2], sample[3]]))
            .collect();
        Ok(Block {
            time,
            arrival,
            follows: follows != 0,
            samples,
        })
    }
}

#[derive(Default)]
struct Received {
    blocks: Vec<Block>,
    ended: bool,
}

/// The program that captures.
pub struct Capture {
    pub process: Process,
    input: ChildStdin,
    received: Arc<Mutex<Received>>,
}

impl Capture {
    fn start(command: &mut Command) -> Result<Capture> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("cannot start the capture")?;
        let input = child.stdin.take().context("no standard input")?;
        let mut output = BufReader::new(child.stdout.take().context("no standard output")?);
        let received = Arc::new(Mutex::new(Received::default()));
        thread::spawn({
            let received = Arc::clone(&received);
            move || {
                let received = || received.lock().unwrap_or_else(PoisonError::into_inner);
                while let Ok(block) = Block::read(&mut output) {
                    received().blocks.push(block);
                }
                received().ended = true;
            }
        });
        Ok(Capture {
            process: Process(child),
            input,
            received,
        })
    }

    pub fn set_mode(&mut self, mode: &str) -> Result<()> {
        writeln!(self.input, "{mode}")?;
        Ok(())
    }

    fn received(&self) -> std::sync::MutexGuard<'_, Received> {
        self.received.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn has_ended(&self) -> bool {
        self.received().ended
    }

    /// Takes the blocks that came until now.
    pub fn take_blocks(&self) -> Vec<Block> {
        std::mem::take(&mut self.received().blocks)
    }

    /// The left and the right channel of the next half second in which no block is missing.
    pub fn next_stretch(&self) -> Result<[Vec<f32>; 2]> {
        self.take_blocks();
        let mut stretch = Vec::new();
        wait_until("half a second of sound", || {
            for block in self.take_blocks() {
                if !block.follows {
                    stretch.clear();
                }
                stretch.extend(block.samples);
            }
            Ok(stretch.len() >= RATE)
        })?;
        stretch.truncate(RATE);
        let channel = |channel| stretch.iter().skip(channel).step_by(2).copied().collect();
        Ok([channel(0), channel(1)])
    }

    /// Waits until the left and the right channel hold the tones given, each at its level, and
    /// none of the others that a test plays.
    pub fn expect(&self, left: &[(u32, f64)], right: &[(u32, f64)]) -> Result<()> {
        let mut last = String::new();
        let heard = wait_until("the tones", || {
            let channels = self.next_stretch()?;
            last = channels
                .each_ref()
                .map(|channel| format!("{:.3?}", TONES.map(|tone| (tone, level(channel, tone)))))
                .join("\n");
            Ok(channels
                .iter()
                .zip([left, right])
                .all(|(channel, expected)| has_exactly(channel, expected)))
        });
        if heard.is_err() {
            bail!("expected {left:?} and {right:?}, the capture has\n{last}");
        }
        Ok(())
    }
}

/// Every tone that the tests play, in Hz. A half second holds a whole number of turns of each.
pub const TONES: [u32; 6] = [120, 440, 660, 1000, 1500, 2000];

/// Whether `channel` holds each tone at its level, within 1 %, and none of the other
/// [`TONES`].
pub fn has_exactly(channel: &[f32], expected: &[(u32, f64)]) -> bool {
    TONES.iter().all(|tone| {
        let level_of = expected.iter().find(|(expected, _)| expected == tone);
        let level_of = level_of.map_or(0.0, |(_, level)| *level);
        (level(channel, *tone) - level_of).abs() < 0.0025
    })
}

/// The amplitude of `tone` in `channel`, whose length is a whole number of its turns.
pub fn level(channel: &[f32], tone: u32) -> f64 {
    let (mut cosine, mut sine) = (0.0, 0.0);
    for (frame, sample) in channel.iter().enumerate() {
        let turn = std::f64::consts::TAU * f64::from(tone) * frame as f64 / RATE as f64;
        cosine += f64::from(*sample) * turn.cos();
        sine += f64::from(*sample) * turn.sin();
    }
    2.0 * f64::hypot(cosine, sine) / channel.len() as f64
}
