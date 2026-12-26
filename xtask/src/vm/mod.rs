//! `cargo xtask vm`: boots the disk image in QEMU and checks a scenario.

mod budget;
mod film;
mod games_drive;
mod guest;
mod journal;
mod output;
mod picture;
mod players;
mod power;
mod qemu;
mod qmp;
mod random;
mod receiver;
mod release;
mod report;
mod save;
mod scenario;
mod sound;
mod television;
mod touch;
mod twin;

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::ValueEnum;
use serde::Serialize;
use serde_json::json;

use self::budget::Usage;
use self::film::Film;
use self::games_drive::GamesDrive;
use self::output::Output;
use self::picture::{Content, Picture};
use self::power::PowerCuts;
use self::qemu::{ARM64_FLASH_SIZE, Accel, Firmware};
use self::qmp::Qmp;
use self::receiver::{Excerpt, JournalFiles, JournalReceiver};
use self::release::Release;
use self::scenario::{
    Boot, CompositorRun, CoreDump, Machine, Observations, Request, Scenario, Verdict,
};
use self::sound::Sound;
use self::television::Television;
use self::twin::{Dmi, TWINS_DIR, Twin};
use crate::arch::Arch;
use crate::disk::{self, BOOT_PARTITION};
use crate::{
    boot_key, installer, recreate_dir, repo_root, run_command, self_test, spawn_error, text_entry,
};

const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Longest wait for the emulated Bluetooth adapter to accept QEMU.
const BLUETOOTH_START_TIMEOUT: Duration = Duration::from_secs(20);
/// What `bluetooth.py` prints when its headphones receive a sound other than silence.
const HEADPHONES_HEARD: &str = "Hearth Test Headphones: sound";

/// As `POLL_INTERVAL`, while an update is about to lose power.
const POWER_CUT_POLL_INTERVAL: Duration = Duration::from_millis(20);
const QUIT_TIMEOUT: Duration = Duration::from_secs(10);

/// Runs in a row in which an update completes before its power is cut that show that the
/// cuts do not work.
const MAX_RUNS_WITHOUT_CUT: u32 = 5;

/// Longest wait for the guest to see the keyboard plugged in.
const KEYBOARD_TIMEOUT: Duration = Duration::from_secs(20);

/// logind's long press is 5 s, timed from when it reads the key down; the margin covers
/// a guest that a slow emulator stalls.
const POWER_KEY_HOLD: Duration = Duration::from_secs(8);

/// How long a passing scenario must keep holding before it is decided: twice the
/// compositor unit's `WatchdogSec=`, so a missed watchdog or an early crash shows.
const SETTLE_TIME: Duration = Duration::from_secs(10);

/// File names of the guest journal in the results directory.
const JOURNAL_EXPORT: &str = "journal.export";
const JOURNAL_TEXT: &str = "journal.txt";

/// File name of the guest's serial console in the results directory.
const SERIAL_LOG: &str = "serial.log";

/// Console lines printed when a scenario fails: enough to show a boot stuck
/// before the journal reaches the host.
const CONSOLE_TAIL_LINES: usize = 40;

/// Virtual size of the disk overlay, in which systemd-repart lays out the console's disk at
/// first boot (ADR 0027): some 17 GiB of system, then the root partition. The installer must
/// offer it; and a third slot must not fit beside the smallest root partition, so that the
/// factory reset scenario fails if the interrupted update's is not freed.
const DISK_SIZE: &str = "28G";

/// Free space in KiB of the USB drive that a scenario plugs in, a FAT file system.
const USB_DRIVE_FREE_KIB: u64 = 65536;

#[derive(clap::Args)]
pub struct Args {
    /// Disk image to boot [default: out/image/prod/hearth.raw]
    #[arg(long, value_name = "PATH")]
    image: Option<PathBuf>,
    /// Certificate of the key that signed the image, the only one the machine trusts
    /// [default: out/boot-key/certificate.pem]
    #[arg(long, value_name = "PATH")]
    certificate: Option<PathBuf>,
    /// Hardware twin to boot as, from tests/twins/<NAME>.toml.
    #[arg(long, value_name = "NAME", conflicts_with = "outputs")]
    twin: Option<String>,
    /// Guest output as <connector>=<W>x<H>[:<panel orientation>]; repeat for a second head.
    #[arg(
        long = "output",
        value_name = "SPEC",
        default_value = "Virtual-1=1280x800"
    )]
    outputs: Vec<Output>,
    /// Scenario that decides whether the run passes.
    #[arg(long, value_enum, default_value_t = Scenario::Boot)]
    scenario: Scenario,
    /// Directory shared read-only with the guest; the scenarios that use a
    /// gamepad or check game units need their files in it, built for the image.
    #[arg(long, value_name = "DIR")]
    payload: Option<PathBuf>,
    /// Update that the scenarios that apply one find on a USB drive, as built by
    /// `cargo xtask update`.
    #[arg(long, value_name = "DIR")]
    update: Option<PathBuf>,
    /// Power cuts of the power cuts scenario, in as many runs as it takes: a run ends when
    /// an update completes before its power is cut.
    #[arg(
        long,
        value_name = "COUNT",
        default_value_t = 10,
        value_parser = clap::value_parser!(u32).range(1..)
    )]
    cuts: u32,
    /// Seconds to wait for the scenario, and again after each power cut [default: 120 with
    /// KVM, 600 without]
    #[arg(long, value_name = "SECS")]
    timeout: Option<u64>,
    /// Results directory, followed by the number of the run for the power cuts scenario
    /// [default: out/vm/<label>]
    #[arg(long, value_name = "DIR", conflicts_with = "label")]
    results: Option<PathBuf>,
    /// Name of the results directory under out/vm [default: the twin or scenario name]
    #[arg(long)]
    label: Option<String>,
    /// U-Boot that starts the machine instead of its UEFI firmware, as built by
    /// tests/u-boot/build.sh; for ARM.
    #[arg(long, value_name = "PATH")]
    u_boot: Option<PathBuf>,
    /// QEMU accelerator; auto selects KVM when /dev/kvm is usable.
    #[arg(long, value_enum, default_value_t = AccelChoice::Auto)]
    accel: AccelChoice,
    /// Guest memory in MiB.
    #[arg(long, default_value_t = 2048)]
    memory: u32,
    /// Number of guest CPUs.
    #[arg(long, default_value_t = 2)]
    cpus: u32,
}

#[derive(Clone, Copy, ValueEnum)]
enum AccelChoice {
    Auto,
    Kvm,
    Tcg,
}

/// Files of one VM run.
pub struct ResultsDir(PathBuf);

impl ResultsDir {
    fn new(path: PathBuf) -> Self {
        Self(path)
    }

    fn disk(&self) -> PathBuf {
        self.0.join("disk.qcow2")
    }

    fn vars(&self) -> PathBuf {
        self.0.join("firmware-vars.fd")
    }

    /// Guest journal in the Journal Export Format, readable with `journalctl --file`
    /// once imported by `systemd-journal-remote`.
    fn journal_export(&self) -> PathBuf {
        self.0.join(JOURNAL_EXPORT)
    }

    /// Guest journal messages as plain text.
    fn journal_text(&self) -> PathBuf {
        self.0.join(JOURNAL_TEXT)
    }

    /// Kernel and early boot console, for debugging.
    fn serial_log(&self) -> PathBuf {
        self.0.join(SERIAL_LOG)
    }

    fn qemu_log(&self) -> PathBuf {
        self.0.join("qemu.log")
    }

    /// State of the processors before each reset, in the scenarios whose guest restarts. It
    /// is the only trace of a reset that is neither the harness's nor the kernel's.
    fn resets_log(&self) -> PathBuf {
        self.0.join("resets.log")
    }

    fn bluetooth_socket(&self) -> PathBuf {
        self.0.join("bluetooth.sock")
    }

    fn release_identity(&self) -> PathBuf {
        self.0.join("release.pem")
    }

    fn bluetooth_log(&self) -> PathBuf {
        self.0.join("bluetooth.log")
    }

    fn qmp_socket(&self) -> PathBuf {
        self.0.join("qmp.sock")
    }

    /// The connection that unplugs the television.
    fn television_socket(&self) -> PathBuf {
        self.0.join("television.sock")
    }

    /// The connection of the film.
    fn film_socket(&self) -> PathBuf {
        self.0.join("film.sock")
    }

    /// The pictures of the film.
    fn film(&self) -> PathBuf {
        self.0.join("film")
    }

    /// Directory shared with the guest over 9p.
    fn guest(&self) -> PathBuf {
        self.0.join("guest")
    }

    /// Core dumps the guest exported during shutdown.
    fn guest_core_dumps(&self) -> PathBuf {
        self.guest().join("coredump")
    }

    /// Saves the guest exported during shutdown, one directory per game.
    fn guest_saves(&self) -> PathBuf {
        self.guest().join("saves")
    }

    /// The reports of the self-test drive.
    fn reports(&self) -> PathBuf {
        self.guest().join("reports")
    }

    /// What the sound card played.
    fn sound(&self) -> PathBuf {
        self.0.join("sound.wav")
    }

    /// File that tells the guest that the finger it asked for has left the screen.
    fn touched(&self) -> PathBuf {
        self.guest().join("touched")
    }

    /// Removable USB drive of the scenarios that plug one in.
    fn usb_drive(&self) -> PathBuf {
        self.0.join("usb-drive.img")
    }

    /// Drive that the games drive scenario prepares for games.
    fn games_drive(&self) -> PathBuf {
        self.0.join("games-drive.img")
    }

    /// What the internal disk holds before the scenarios that start a USB drive.
    fn used_disk(&self) -> PathBuf {
        self.0.join("used-disk.img")
    }

    /// Picture of `output` at the end of the scenario, or of the screen `name` during it.
    fn screenshot(&self, output: &Output, name: Option<&str>) -> PathBuf {
        let connector = &output.connector;
        self.0.join(match name {
            Some(name) => format!("screen-{connector}-{name}.png"),
            None => format!("screen-{connector}.png"),
        })
    }

    /// File that tells the guest that the screen `name` has been captured.
    fn captured(&self, name: &str) -> PathBuf {
        self.guest().join(format!("captured-{name}"))
    }

    /// Removes the disk and the USB drive, which take gigabytes.
    fn remove_drives(&self) -> Result<()> {
        for drive in [self.disk(), self.usb_drive()] {
            fs::remove_file(&drive)
                .with_context(|| format!("failed to remove {}", drive.display()))?;
        }
        Ok(())
    }

    /// Creates the directory empty, refusing to wipe anything but a previous run.
    fn prepare(&self) -> Result<()> {
        if !is_empty_dir(&self.0) && !self.guest().is_dir() {
            bail!(
                "refusing to wipe {}: not a previous VM results directory",
                self.0.display()
            );
        }
        recreate_dir(&self.0)?;
        let guest = self.guest();
        fs::create_dir(&guest).with_context(|| format!("failed to create {}", guest.display()))
    }
}

/// The QEMU process, killed when dropped.
struct Vm(Child);

/// The process that emulates a Bluetooth adapter and the devices within its range,
/// stopped when dropped.
struct BluetoothDevices {
    process: Child,
    /// The socket that QEMU gives the guest as the adapter's USB serial converter.
    adapter: PathBuf,
}

impl BluetoothDevices {
    fn start(payload: &Path, results: &ResultsDir) -> Result<Self> {
        let adapter = results.bluetooth_socket();
        let log = File::create(results.bluetooth_log())?;
        let process = Command::new("python3")
            .arg(payload.join(guest::RADIOS_BLUETOOTH))
            .arg(&adapter)
            .env("PYTHONPATH", payload.join(guest::RADIOS_BUMBLE))
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .map_err(|err| spawn_error("python3", err))?;
        let mut devices = Self { process, adapter };
        let deadline = Instant::now() + BLUETOOTH_START_TIMEOUT;
        while !devices.adapter.exists() {
            if devices.process.try_wait()?.is_some() || Instant::now() >= deadline {
                bail!("the Bluetooth devices did not start, see bluetooth.log");
            }
            sleep(POLL_INTERVAL);
        }
        Ok(devices)
    }
}

impl Drop for BluetoothDevices {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        self.kill();
    }
}

impl Vm {
    fn kill(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }

    /// Waits up to `timeout` for QEMU to exit and returns its status if it did.
    fn wait_exit(&mut self, timeout: Duration) -> io::Result<Option<ExitStatus>> {
        let deadline = Instant::now() + timeout;
        loop {
            let status = self.0.try_wait()?;
            if status.is_some() || Instant::now() >= deadline {
                return Ok(status);
            }
            sleep(POLL_INTERVAL);
        }
    }
}

#[derive(Serialize)]
struct Summary<'a> {
    scenario: Scenario,
    twin: Option<&'a str>,
    accel: Accel,
    outputs: Vec<String>,
    /// First frames of each compositor process by process id, in order of first appearance.
    #[serde(serialize_with = "scenario::serialize_runs")]
    compositor_runs: &'a [CompositorRun],
    compositor_core_dumps: &'a [CoreDump],
    journal_export: &'static str,
    journal_text: &'static str,
    screenshots: Vec<String>,
    /// Whether the guest powered off by itself when asked.
    powered_off: bool,
    /// What the system manager reported in each boot.
    boots: &'a [Boot],
    /// What the update had written to the disk at each power cut, in bytes.
    #[serde(skip_serializing_if = "<[u64]>::is_empty")]
    power_cuts: &'a [u64],
    /// Controllers the compositor saw connected.
    controllers_connected: u32,
    /// What the shell, the game host and logind reported of play, in scenarios that play.
    #[serde(skip_serializing_if = "Option::is_none")]
    play: Option<&'a scenario::Play>,
    /// What was heard of the game, in scenarios that play.
    #[serde(skip_serializing_if = "Option::is_none")]
    sound: Option<&'a Sound>,
    usage: &'a Usage,
    /// Tells a slow runner from a slow Hearth: those of CI are not all the same.
    host_processor: Option<&'a str>,
    passed: bool,
    failure: Option<String>,
}

/// What a run needs to know to be decided.
struct Plan<'a> {
    scenario: Scenario,
    machine: Machine<'a>,
    timeout: Duration,
    qmp_socket: PathBuf,
    serial_log: PathBuf,
}

pub fn run(args: &Args) -> Result<()> {
    let results = args.results.clone().unwrap_or_else(|| {
        let label = args.label.clone().or_else(|| args.twin.clone());
        repo_root()
            .join("out/vm")
            .join(label.unwrap_or_else(|| args.scenario.to_string()))
    });
    let results = std::path::absolute(&results)
        .with_context(|| format!("invalid results path {}", results.display()))?;
    if args.scenario != Scenario::PowerCuts {
        return run_once(args, &ResultsDir::new(results), 0).map(drop);
    }
    let mut left = args.cuts;
    let mut round = 1;
    let mut without_cut = 0;
    while left > 0 {
        let results = ResultsDir::new(format!("{}-{round}", results.display()).into());
        let done = run_once(args, &results, left)?;
        results.remove_drives()?;
        left -= done;
        round += 1;
        without_cut = if done == 0 { without_cut + 1 } else { 0 };
        if without_cut == MAX_RUNS_WITHOUT_CUT {
            bail!("updates keep completing before their power is cut");
        }
    }
    Ok(())
}

/// Boots the image once and decides the scenario, with at most `cuts` power cuts. Returns
/// how many there were.
fn run_once(args: &Args, results: &ResultsDir, cuts: u32) -> Result<u32> {
    let root = repo_root();
    let twin = args
        .twin
        .as_deref()
        .map(|name| Twin::load(&root.join(TWINS_DIR), name))
        .transpose()?;
    let outputs = match &twin {
        Some(twin) => twin.outputs.clone(),
        None => args.outputs.clone(),
    };
    output::validate(&outputs)?;
    let accel = match args.accel {
        AccelChoice::Auto => Accel::detect(),
        AccelChoice::Kvm => Accel::Kvm,
        AccelChoice::Tcg => Accel::Tcg,
    };
    let machine = Machine {
        outputs: &outputs,
        controllers: twin.as_ref().map_or(0, |twin| twin.controllers),
        emulated: accel == Accel::Tcg,
    };

    let television = if args.scenario.unplugs_television() {
        let television = output::television(&outputs);
        Some(television.with_context(|| {
            format!(
                "the {} scenario needs a television beside a built-in panel",
                args.scenario
            )
        })?)
    } else {
        None
    };

    let touch_screen = twin
        .as_ref()
        .filter(|twin| twin.touch_screen)
        .and_then(|_| output::built_in(&outputs));
    ensure!(
        touch_screen.is_some() || !args.scenario.touches(),
        "the {} scenario needs a twin with a touch screen",
        args.scenario
    );

    let image = args
        .image
        .clone()
        .unwrap_or_else(|| root.join("out/image/prod/hearth.raw"));
    let image = std::path::absolute(&image)
        .with_context(|| format!("invalid image path {}", image.display()))?;
    if !image.is_file() {
        bail!(
            "disk image {} not found; build it with `cargo xtask image`",
            image.display()
        );
    }
    let payload = args
        .payload
        .as_deref()
        .map(std::path::absolute)
        .transpose()
        .context("invalid payload path")?;
    let needed = guest::payload_files(args.scenario);
    match &payload {
        None if !needed.is_empty() => {
            bail!("the {} scenario needs --payload", args.scenario);
        }
        Some(_) if needed.is_empty() => {
            bail!("the {} scenario takes no payload", args.scenario);
        }
        Some(payload) => {
            for file in needed {
                let path = payload.join(file);
                if !path.is_file() {
                    bail!("{} not found in the payload", path.display());
                }
            }
        }
        None => {}
    }
    if args.update.is_some() != args.scenario.updates() {
        bail!(
            "the {} scenario {} --update",
            args.scenario,
            if args.scenario.updates() {
                "needs"
            } else {
                "takes no"
            }
        );
    }
    if args.scenario == Scenario::AlteredKernel && Arch::HOST == Arch::Arm64 {
        bail!(
            "the firmware of an ARM machine is built without Secure Boot, which this scenario tests"
        );
    }
    if args.u_boot.is_some() && Arch::HOST != Arch::Arm64 {
        bail!("only an ARM machine starts through U-Boot");
    }
    results.prepare()?;

    let (default_timeout, shutdown_timeout) = match accel {
        Accel::Kvm => (120, 60),
        Accel::Tcg => (600, 180),
    };
    let timeout = Duration::from_secs(args.timeout.unwrap_or(default_timeout));

    let certificate = args
        .certificate
        .clone()
        .unwrap_or_else(|| boot_key::certificate(&root));
    if !certificate.is_file() {
        bail!(
            "{} not found; it comes with the image",
            certificate.display()
        );
    }
    let firmware_code = match &args.u_boot {
        Some(u_boot) => {
            // U-Boot keeps its variables on the boot partition.
            File::create(results.vars())
                .and_then(|vars| vars.set_len(ARM64_FLASH_SIZE))
                .context("failed to create the second flash memory")?;
            u_boot.clone()
        }
        None => {
            let firmware = Firmware::find(Arch::HOST)?;
            firmware.trust(&certificate, &results.vars())?;
            firmware.code
        }
    };
    let used_disk = results.used_disk();
    let disk_content = if args.scenario.starts_usb_drive() {
        make_used_disk(&image, &used_disk)?;
        &used_disk
    } else {
        &image
    };
    run_command(
        Command::new("qemu-img")
            .args(["create", "-q", "-f", "qcow2", "-F", "raw", "-b"])
            .arg(disk_content)
            .arg(results.disk())
            .arg(DISK_SIZE),
    )?;
    if args.scenario == Scenario::DamagedSystem {
        damage_system(&image, &results.disk())?;
    }
    if args.scenario == Scenario::AlteredKernel {
        alter_kernel(&image, &results.disk())?;
    }
    let usb_drive = args.scenario.uses_usb_drive().then(|| results.usb_drive());
    match &usb_drive {
        Some(drive) if args.scenario == Scenario::Install => installer::make(&image, drive)?,
        Some(drive) if args.scenario == Scenario::SelfTest => self_test::make(&image, drive)?,
        Some(drive) if args.scenario.imports() => {
            let games = payload
                .as_ref()
                .map(|payload| payload.join(guest::games_folder(args.scenario)));
            make_usb_drive(drive, games.as_deref())?;
        }
        Some(drive) => make_usb_drive(drive, args.update.as_deref())?,
        None => {}
    }

    let update_size = match &args.update {
        Some(update) if args.scenario == Scenario::PowerCuts => installed_size(update)?,
        _ => 0,
    };
    let mut power_cuts = PowerCuts::new(cuts, update_size);

    // Listen before QEMU starts: journald connects as soon as the initrd runs.
    let guest_cid = random::guest_cid()?;
    let mut journal = JournalReceiver::listen(guest_cid)?;
    let mut journal_files =
        JournalFiles::create(&results.journal_export(), &results.journal_text())?;

    let release = match &args.update {
        Some(update) if args.scenario == Scenario::OnlineUpdate => {
            Some(Release::publish(update, &results.release_identity())?)
        }
        _ => None,
    };
    let mut credentials = guest::credentials(args.scenario, machine, journal.port());
    if let Some(release) = &release {
        credentials.extend(guest::release_credentials(&release.certificate));
    }
    let bluetooth = match &payload {
        Some(payload) if args.scenario == Scenario::Wireless => {
            Some(BluetoothDevices::start(payload, results)?)
        }
        _ => None,
    };
    let kernel_cmdline = guest::kernel_cmdline(Arch::HOST.serial_port(), args.scenario, &outputs);
    let wireless = args.scenario == Scenario::Wireless;
    let keyboard = !wireless;
    let qemu_args = qemu::args(&qemu::Config {
        arch: Arch::HOST,
        accel,
        cpu_model: twin.as_ref().and_then(|twin| twin.cpu.as_deref()),
        memory_mib: args.memory,
        cpus: args.cpus,
        firmware_code: &firmware_code,
        results,
        payload: payload.as_deref(),
        usb_drive: usb_drive.as_deref(),
        bluetooth: bluetooth.as_ref().map(|devices| devices.adapter.as_path()),
        cable: wireless || release.is_some(),
        release: release.as_ref().map(|release| release.command.as_str()),
        keyboard,
        touch_screen: touch_screen.is_some(),
        dmi: twin.as_ref().and_then(|twin| twin.dmi.as_ref()),
        guest_cid,
        outputs: &outputs,
        credentials: &credentials,
        kernel_cmdline: &kernel_cmdline,
        television: television.map(|(head, _)| head),
        films: args.scenario.films(),
        restarts: args.scenario.restarts(),
    });
    let log_path = results.qemu_log();
    let log = File::create(&log_path)
        .with_context(|| format!("failed to create {}", log_path.display()))?;
    let qemu = qemu::program(Arch::HOST);
    let child = Command::new(qemu)
        .args(&qemu_args)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()
        .map_err(|err| spawn_error(qemu, err))?;
    let mut vm = Vm(child);
    let description = match &twin {
        Some(twin) => twin.description.clone(),
        None => outputs
            .iter()
            .map(Output::to_string)
            .collect::<Vec<_>>()
            .join(" "),
    };
    let processor = host_processor();
    println!(
        "booting {} as {description} with {} on {} ({}s timeout), results in {}",
        image.display(),
        accel.name(),
        processor.as_deref().unwrap_or("an unnamed processor"),
        timeout.as_secs(),
        results.0.display()
    );

    let film = args
        .scenario
        .films()
        .then(|| Film::start(results.film_socket(), &outputs, results.film()))
        .transpose()?;

    let mut screenshots = Vec::new();
    let mut games_drive = (args.scenario == Scenario::GamesDrive)
        .then(|| GamesDrive::create(results.games_drive()))
        .transpose()?;
    let mut television =
        television.map(|(_, output)| Television::new(results.television_socket(), output.mode));
    let (verdict, mut observations) = watch(
        &mut vm,
        &mut journal,
        &mut journal_files,
        &Plan {
            scenario: args.scenario,
            machine,
            timeout,
            qmp_socket: results.qmp_socket(),
            serial_log: results.serial_log(),
        },
        &mut power_cuts,
        |request| match request {
            Request::Capture(name) => {
                let mut qmp = Qmp::connect(&results.qmp_socket())?;
                screenshots.extend(take_screenshots(&mut qmp, &outputs, results, Some(name))?);
                let captured = results.captured(name);
                File::create(&captured)
                    .map(drop)
                    .with_context(|| format!("failed to create {}", captured.display()))
            }
            Request::UnplugTelevision | Request::PlugTelevision => television
                .as_mut()
                .context("the scenario leaves the television plugged in")?
                .plug(request == Request::PlugTelevision),
            Request::UnplugGamesDrive | Request::PlugGamesDrive => {
                let drive = games_drive
                    .as_mut()
                    .context("the scenario has no drive for games")?;
                let mut qmp = Qmp::connect(&results.qmp_socket())?;
                if request == Request::PlugGamesDrive {
                    drive.plug_in(&mut qmp)
                } else {
                    drive.unplug(&mut qmp)
                }
            }
            Request::Touch { row, column } => {
                let output = touch_screen.context("the machine has no touch screen")?;
                let point = text_entry::cell_centre(output.logical_size(), (row, column));
                let mut qmp = Qmp::connect(&results.qmp_socket())?;
                touch::tap(&mut qmp, output, point)?;
                let touched = results.touched();
                File::create(&touched)
                    .map(drop)
                    .with_context(|| format!("failed to create {}", touched.display()))
            }
        },
    )?;

    // QMP serves one connection at a time, and an armed cut holds it.
    let power_cuts = power_cuts.into_done();

    // A guest that never reaches the session runs until it is stopped; there is nothing
    // to show or power off.
    let power_off = if args.scenario.ends_before_session() {
        None
    } else {
        Some(Qmp::connect(&results.qmp_socket()).and_then(|mut qmp| {
            match take_screenshots(&mut qmp, &outputs, results, None) {
                Ok(names) => screenshots.extend(names),
                Err(err) => eprintln!("warning: {err:#}"),
            }
            let plugged = if keyboard {
                Ok(())
            } else {
                plug_keyboard(
                    &mut qmp,
                    &mut journal,
                    &mut journal_files,
                    &mut observations,
                )
            };
            let shutdown_timeout = Duration::from_secs(shutdown_timeout);
            if let Some(film) = &film {
                film.power_off();
            }
            let result = plugged.and_then(|()| power_off(&mut vm, &mut qmp, shutdown_timeout));
            if result.is_err() {
                // QEMU completes the sound file on the way out.
                let _ = qmp.execute("quit", None);
                let _ = vm.wait_exit(QUIT_TIMEOUT);
            }
            result
        }))
    };
    vm.kill();
    let filmed = film.map_or(Ok(()), Film::check);
    for record in journal.finish() {
        journal_files.append(&record)?;
        observations.record(&record.entry);
    }
    journal_files.flush()?;
    let excerpt = journal_files.excerpt();

    // Entries that arrived after the decision, up to power-off, must not change it.
    let verdict = match verdict {
        Verdict::Passed => scenario::evaluate(args.scenario, machine, &observations),
        decided => decided,
    };
    let sound = args
        .scenario
        .plays_recording()
        .then(|| Sound::read(&results.sound()));
    let powered_off = matches!(power_off, Some(Ok(())));
    if !matches!(verdict, Verdict::Passed)
        && let Some(Err(err)) = &power_off
    {
        eprintln!("warning: the guest could not be powered off: {err:#}");
    }
    if let Err(err) = &filmed {
        // Another failure may take the place of this one in the summary.
        eprintln!("warning: {err:#}");
    }
    let failure = match (verdict, power_off) {
        (Verdict::Passed, None) => None,
        (Verdict::Passed, Some(Err(err))) => Some(format!("the guest did not power off: {err:#}")),
        (Verdict::Passed, Some(Ok(()))) => check_screenshots(args.scenario, results, &outputs)
            .err()
            .map(|err| format!("{err:#}"))
            .or_else(|| filmed.err().map(|err| format!("{err:#}")))
            .or_else(|| check_collected(results, &observations.core_dumps))
            .or_else(|| {
                let plays = args.scenario.plays();
                let starts = args.scenario.game_starts();
                plays
                    .then(|| observations.play.check_power_off(starts))
                    .flatten()
            })
            .or_else(|| {
                let drive = usb_drive.as_deref()?;
                (args.scenario == Scenario::SelfTest)
                    .then(|| {
                        let dmi = twin.as_ref().and_then(|twin| twin.dmi.as_ref());
                        check_self_test(results, drive, dmi).err()
                    })
                    .flatten()
                    .map(|err| format!("{err:#}"))
            })
            .or_else(|| {
                let sound = sound.as_ref()?;
                check_played(args.scenario, results, &observations.play, sound)
                    .err()
                    .map(|err| format!("{err:#}"))
            })
            .or_else(|| {
                (args.scenario == Scenario::Wireless)
                    .then(|| check_headphones(results).err())
                    .flatten()
                    .map(|err| format!("{err:#}"))
            })
            .or_else(|| {
                observations
                    .usage
                    .check(
                        args.scenario,
                        &observations.compositor_unit,
                        &observations.shell_unit,
                        !observations.play.engines.is_empty(),
                        accel == Accel::Kvm,
                    )
                    .err()
                    .map(|err| format!("{err:#}"))
            }),
        (Verdict::Failed(reason), _) => Some(reason),
        (Verdict::Pending, _) => Some("scenario did not complete".to_owned()),
    };
    let summary = Summary {
        scenario: args.scenario,
        twin: args.twin.as_deref(),
        accel,
        outputs: outputs.iter().map(Output::to_string).collect(),
        compositor_runs: &observations.runs,
        compositor_core_dumps: &observations.core_dumps,
        journal_export: JOURNAL_EXPORT,
        journal_text: JOURNAL_TEXT,
        screenshots,
        powered_off,
        boots: &observations.boots,
        power_cuts: &power_cuts,
        controllers_connected: observations.controllers_connected,
        play: args.scenario.plays().then_some(&observations.play),
        sound: sound.as_ref().and_then(|sound| sound.as_ref().ok()),
        usage: &observations.usage,
        host_processor: processor.as_deref(),
        passed: failure.is_none(),
        failure,
    };
    let summary_path = results.0.join("summary.json");
    fs::write(
        &summary_path,
        serde_json::to_string_pretty(&summary)? + "\n",
    )
    .with_context(|| format!("failed to write {}", summary_path.display()))?;
    report(&summary, excerpt, &results.0)?;
    Ok(power_cuts.len() as u32)
}

/// The model of the host's processor, which Linux does not name on every architecture.
fn host_processor() -> Option<String> {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").ok()?;
    let (_, model) = cpuinfo
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.trim() == "model name")?;
    Some(model.trim().to_owned())
}

/// Records the guest journal until the scenario is decided, QEMU exits or `timeout`
/// expires.
///
/// A passing scenario is decided once it has held for `SETTLE_TIME`, which may extend
/// past `timeout`. Entries that arrive after the decision are left in `journal`.
/// `serve` does what the guest asks for. `power_cuts` cuts the power of updates that start;
/// each cut starts `timeout` again.
fn watch(
    vm: &mut Vm,
    journal: &mut JournalReceiver,
    files: &mut JournalFiles,
    plan: &Plan<'_>,
    power_cuts: &mut PowerCuts,
    mut serve: impl FnMut(Request<'_>) -> Result<()>,
) -> Result<(Verdict, Observations)> {
    let mut deadline = Instant::now() + plan.timeout;
    let mut observations = Observations::default();
    let mut settled_at = None;
    loop {
        if let Some(status) = vm.0.try_wait()? {
            // No scenario lets the guest power off by itself, and QEMU ends as the guest
            // restarts but in those where it is to restart.
            let reason = if status.success() {
                "the guest powered off or restarted by itself".to_owned()
            } else {
                format!("QEMU exited early with {status}, see qemu.log")
            };
            return Ok((Verdict::Failed(reason), observations));
        }
        let until = settled_at.unwrap_or(deadline);
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            if settled_at.is_some() {
                return Ok((Verdict::Passed, observations));
            }
            let reason = format!("timed out after {}s", plan.timeout.as_secs());
            return Ok((Verdict::Failed(reason), observations));
        }
        match power_cuts.poll() {
            Ok(true) => deadline = Instant::now() + plan.timeout,
            Ok(false) => {}
            Err(err) => return Ok((no_power_cut(&err), observations)),
        }
        let interval = if power_cuts.is_armed() {
            POWER_CUT_POLL_INTERVAL
        } else {
            POLL_INTERVAL
        };
        if let Some(record) = journal.next(remaining.min(interval))? {
            files.append(&record)?;
            observations.record(&record.entry);
            if let Some(request) = scenario::request(&record.entry)
                && let Err(err) = serve(request)
            {
                let reason = format!("could not {request}: {err:#}");
                return Ok((Verdict::Failed(reason), observations));
            }
            if let Some(boot) = observations.boot_id()
                && let Err(err) =
                    power_cuts.follow(boot, observations.update_started, &plan.qmp_socket)
            {
                return Ok((no_power_cut(&err), observations));
            }
        }
        // The journal says nothing of a kernel image that never started.
        if plan.scenario == Scenario::AlteredKernel {
            let console = fs::read(&plan.serial_log).unwrap_or_default();
            observations.kernel_refused =
                scenario::refuses_kernel(&String::from_utf8_lossy(&console));
        }
        match scenario::evaluate(plan.scenario, plan.machine, &observations) {
            Verdict::Passed => {
                settled_at.get_or_insert_with(|| Instant::now() + SETTLE_TIME);
            }
            Verdict::Pending => settled_at = None,
            failed @ Verdict::Failed(_) => return Ok((failed, observations)),
        }
    }
}

fn no_power_cut(err: &anyhow::Error) -> Verdict {
    Verdict::Failed(format!("the power could not be cut: {err:#}"))
}

/// Dumps every output to a PNG file, of the screen `name` if the scenario goes on, and
/// returns the names of the files written.
fn take_screenshots(
    qmp: &mut Qmp,
    outputs: &[Output],
    results: &ResultsDir,
    name: Option<&str>,
) -> Result<Vec<String>> {
    let mut written = Vec::new();
    for (head, output) in outputs.iter().enumerate() {
        let path = results.screenshot(output, name);
        let arguments = json!({
            "filename": path.display().to_string(),
            "device": qemu::GPU_ID,
            "head": head,
            "format": "png",
        });
        qmp.execute("screendump", Some(arguments))
            .with_context(|| format!("screenshot of {} failed", output.connector))?;
        written.extend(
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned()),
        );
    }
    Ok(written)
}

/// Plugs a keyboard into a machine without one, for its power key, and waits until the guest
/// sees it.
fn plug_keyboard(
    qmp: &mut Qmp,
    journal: &mut JournalReceiver,
    files: &mut JournalFiles,
    observations: &mut Observations,
) -> Result<()> {
    let keyboard = json!({ "driver": "usb-kbd", "bus": "usb.0" });
    qmp.execute("device_add", Some(keyboard))?;
    let deadline = Instant::now() + KEYBOARD_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        ensure!(!remaining.is_zero(), "the guest does not see its keyboard");
        if let Some(record) = journal.next(remaining)? {
            files.append(&record)?;
            observations.record(&record.entry);
            if scenario::connects_keyboard(&record.entry) {
                return Ok(());
            }
        }
    }
}

/// Has the guest power off, so that it exports its results, and fails if QEMU ends in any
/// other way or not within `timeout`.
///
/// The power key is held as a user would: logind leaves the short press to the
/// shell and powers off on the long press whatever the session does.
fn power_off(vm: &mut Vm, qmp: &mut Qmp, timeout: Duration) -> Result<()> {
    let hold_power_key = json!({
        "keys": [{ "type": "qcode", "data": "power" }],
        "hold-time": POWER_KEY_HOLD.as_millis() as u64,
    });
    qmp.execute("send-key", Some(hold_power_key))?;
    qmp.wait_power_off(timeout)?;
    let status = vm.wait_exit(QUIT_TIMEOUT)?.context("QEMU did not exit")?;
    ensure!(status.success(), "QEMU exited with {status}");
    Ok(())
}

/// Checks that the game ran, saved and was heard.
fn check_played(
    scenario: Scenario,
    results: &ResultsDir,
    play: &scenario::Play,
    sound: &Result<Sound>,
) -> Result<()> {
    let ran = match scenario {
        Scenario::Profiles => players::check(&results.guest())?,
        _ => save::check(scenario, &results.guest_saves())?,
    };
    match sound {
        Ok(sound) => sound.check(ran, play.games_resumed),
        Err(err) => bail!("no sound was recorded: {err:#}"),
    }
}

/// Checks that the self-test `drive` holds the report of a machine with this identity, whose
/// internal disk it left as it was.
fn check_self_test(results: &ResultsDir, drive: &Path, dmi: Option<&Dmi>) -> Result<()> {
    self_test::copy_reports(drive, &results.reports())?;
    report::check(&results.reports(), dmi)?;
    report::check_firmware(&results.vars())?;
    run_command(
        Command::new("qemu-img")
            .args(["compare", "-q", "-f", "raw", "-F", "qcow2"])
            .arg(results.used_disk())
            .arg(results.disk()),
    )
    .context("the internal disk has changed")
}

/// Checks that the session's sound reached the emulated headphones.
fn check_headphones(results: &ResultsDir) -> Result<()> {
    let log = fs::read_to_string(results.bluetooth_log())?;
    ensure!(
        log.lines().any(|line| line == HEADPHONES_HEARD),
        "no sound reached the headphones, see bluetooth.log"
    );
    Ok(())
}

/// Checks that every output shows what it must at the end of the scenario and in each
/// picture taken during it, and that these are of different screens where what they must show
/// does not tell.
fn check_screenshots(scenario: Scenario, results: &ResultsDir, outputs: &[Output]) -> Result<()> {
    for output in outputs {
        let read = |name: Option<&str>| {
            let path = results.screenshot(output, name);
            let content = Content::expected(scenario, outputs, output, name);
            Picture::read(&path, output)
                .and_then(|picture| picture.check(content).map(|()| (content, picture)))
                .with_context(|| format!("wrong picture {}", path.display()))
        };
        read(None)?;
        let mut screens: Vec<(&str, Content, Picture)> = Vec::new();
        for name in scenario.pictures() {
            let (content, picture) = read(Some(name))?;
            if content == Content::Off {
                continue;
            }
            if let Some((other, ..)) = screens.iter().find(|(_, other_content, other)| {
                [content, *other_content].contains(&Content::Screen)
                    && !picture.shows_other_screen(other)
            }) {
                bail!(
                    "the pictures of {other} and {name} on {} show the same screen",
                    output.connector
                );
            }
            screens.push((name, content, picture));
        }
    }
    Ok(())
}

/// Checks that the guest exported the stored core file of every compositor core dump.
fn check_collected(results: &ResultsDir, core_dumps: &[CoreDump]) -> Option<String> {
    let exported = results.guest_core_dumps();
    core_dumps.iter().find_map(|core_dump| {
        let Some(name) = core_dump.file_name() else {
            return Some("systemd-coredump did not store the compositor core dump".to_owned());
        };
        (!exported.join(name).is_file()).then(|| {
            format!(
                "core dump {} was not collected from the guest",
                name.to_string_lossy()
            )
        })
    })
}

fn is_empty_dir(dir: &Path) -> bool {
    fs::read_dir(dir).map_or(true, |mut entries| entries.next().is_none())
}

fn report(summary: &Summary<'_>, excerpt: &Excerpt, results: &Path) -> Result<()> {
    for run in summary.compositor_runs {
        for frame in &run.first_frames {
            println!(
                "compositor {}: first frame on {} at {}x{}",
                run.pid, frame.output, frame.width, frame.height
            );
        }
    }
    for core_dump in summary.compositor_core_dumps {
        println!("compositor {}: dumped core", core_dump.pid);
    }
    println!("{}", summary.usage);
    println!("journal: {}", results.join(summary.journal_text).display());
    for screenshot in &summary.screenshots {
        println!("screenshot: {}", results.join(screenshot).display());
    }
    match &summary.failure {
        None => {
            println!("{} scenario passed", summary.scenario);
            Ok(())
        }
        Some(reason) => {
            let scenario = summary.scenario;
            eprintln!("{scenario} scenario failed: {reason}");
            print_excerpt(excerpt);
            print_console_tail(&results.join(SERIAL_LOG));
            bail!(
                "{scenario} scenario failed (results in {})",
                results.display()
            )
        }
    }
}

/// Prints the entries of the guest journal that tell most of a failure to stderr.
fn print_excerpt(excerpt: &Excerpt) {
    let mut lines = excerpt.lines().peekable();
    if lines.peek().is_none() {
        eprintln!("the guest journal has no session, harness or error entries");
        return;
    }
    eprintln!("guest journal, session, harness and error entries:");
    if excerpt.omitted() > 0 {
        eprintln!("  ({} earlier entries omitted)", excerpt.omitted());
    }
    for line in lines {
        eprintln!("  {line}");
    }
}

/// Total size in bytes of the files below `dir`.
fn dir_size(dir: &Path) -> Result<u64> {
    let context = || format!("failed to list {}", dir.display());
    let mut size = 0;
    for entry in fs::read_dir(dir).with_context(context)? {
        let entry = entry.with_context(context)?;
        let metadata = entry.metadata().with_context(context)?;
        size += if metadata.is_dir() {
            dir_size(&entry.path())?
        } else {
            metadata.len()
        };
    }
    Ok(size)
}

/// Size in bytes of the files of the update in `dir` once decompressed, as they are written to
/// the disk.
fn installed_size(dir: &Path) -> Result<u64> {
    let mut size = 0;
    for entry in fs::read_dir(dir).with_context(|| format!("failed to list {}", dir.display()))? {
        let path = entry?.path();
        size += if path.extension().is_some_and(|extension| extension == "zst") {
            decompressed_size(&path)?
        } else {
            path.metadata()?.len()
        };
    }
    Ok(size)
}

fn decompressed_size(file: &Path) -> Result<u64> {
    let mut zstd = Command::new("zstd")
        .args(["--quiet", "--decompress", "--stdout"])
        .arg(file)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|err| spawn_error("zstd", err))?;
    let mut content = zstd.stdout.take().context("no output of `zstd`")?;
    let size = io::copy(&mut content, &mut io::sink())
        .with_context(|| format!("failed to read {}", file.display()))?;
    let status = zstd.wait().context("failed to wait for `zstd`")?;
    if !status.success() {
        bail!("`zstd` failed with {status}");
    }
    Ok(size)
}

/// Creates a FAT file system in the file `drive`, holding the files of `content`.
fn make_usb_drive(drive: &Path, content: Option<&Path>) -> Result<()> {
    let mut files = Vec::new();
    let mut size = 0;
    if let Some(dir) = content {
        let context = || format!("failed to list {}", dir.display());
        for entry in fs::read_dir(dir).with_context(context)? {
            files.push(entry.with_context(context)?.path());
        }
        size = dir_size(dir)?;
    }
    run_command(
        Command::new("mkfs.fat")
            .args(["-C", "-n", guest::USB_DRIVE_LABEL])
            .arg(drive)
            .arg((size.div_ceil(1024) + USB_DRIVE_FREE_KIB).to_string()),
    )?;
    if files.is_empty() {
        return Ok(());
    }
    run_command(
        Command::new("mcopy")
            .arg("-s")
            .arg("-i")
            .arg(drive)
            .args(files)
            .arg("::"),
    )
}

/// Overwrites, in the overlay `disk` of `image`, the first sector of the system partition.
/// erofs ignores what that sector holds and leaves it out of its own checksum, so without
/// dm-verity the system would start as usual.
fn damage_system(image: &Path, disk: &Path) -> Result<()> {
    let offset = disk::partition_offset(image, Arch::HOST.system_partition())?;
    run_command(
        Command::new("qemu-io")
            .args(["-f", "qcow2", "-c"])
            .arg(format!("write -P 0x5a {offset} 512"))
            .arg(disk)
            .stdout(Stdio::null()),
    )
}

/// Changes, in the overlay `disk` of `image`, one digit of the kernel command line inside the
/// kernel image: without a signature the system would start as usual.
fn alter_kernel(image: &Path, disk: &Path) -> Result<()> {
    const OPTION: &[u8] = b" loglevel=3";
    let start = disk::partition_offset(image, BOOT_PARTITION)?;
    let digit = disk::find(image, start, OPTION)? + OPTION.len() as u64 - 1;
    run_command(
        Command::new("qemu-io")
            .args(["-f", "qcow2", "-c"])
            .arg(format!("write -P {} {digit} 1", b'4'))
            .arg(disk)
            .stdout(Stdio::null()),
    )
}

/// Makes the file `disk` a copy of `image`, with every partition identifier, but without its
/// boot files, so that the firmware goes on to the USB drive.
fn make_used_disk(image: &Path, disk: &Path) -> Result<()> {
    fs::copy(image, disk)
        .with_context(|| format!("failed to copy {} to {}", image.display(), disk.display()))?;
    let boot_partition = disk::partition_offset(disk, BOOT_PARTITION)?;
    run_command(
        Command::new("mdeltree")
            .arg("-i")
            .arg(format!("{}@@{boot_partition}", disk.display()))
            .arg("::/EFI"),
    )
}

/// Prints the last lines of the guest's serial console to stderr.
fn print_console_tail(path: &Path) {
    let console = match fs::read(path) {
        Ok(console) => String::from_utf8_lossy(&console).into_owned(),
        Err(err) => {
            eprintln!("warning: failed to read {}: {err}", path.display());
            return;
        }
    };
    let lines: Vec<&str> = console.lines().collect();
    let tail = &lines[lines.len().saturating_sub(CONSOLE_TAIL_LINES)..];
    if tail.is_empty() {
        eprintln!("the guest console is empty");
        return;
    }
    eprintln!("guest console, last {} lines:", tail.len());
    for line in tail {
        eprintln!("  {line}");
    }
}

#[cfg(test)]
mod tests {
    use std::io::BufWriter;

    use png::{BitDepth, ColorType};

    use super::output::parse;
    use super::*;

    /// Writes a 160x100 picture whose bands, from the top, end at `rows` in `colours`.
    fn write_picture(path: &Path, bands: &[(usize, [u8; 3])]) -> Result<()> {
        let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), 160, 100);
        encoder.set_color(ColorType::Rgb);
        encoder.set_depth(BitDepth::Eight);
        let mut top = 0;
        let mut data = Vec::new();
        for &(bottom, colour) in bands {
            data.extend(colour.repeat(160 * (bottom - top)));
            top = bottom;
        }
        encoder.write_header()?.write_image_data(&data)?;
        Ok(())
    }

    #[test]
    fn pictures_decide_a_scenario() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let results = ResultsDir::new(dir.path().to_owned());
        let output = parse("Virtual-1=160x100");
        let outputs = std::slice::from_ref(&output);
        let check = |scenario| {
            check_screenshots(scenario, &results, outputs)
                .err()
                .map(|err| format!("{err:#}"))
                .unwrap_or_default()
        };
        let game = [(10, [0xde, 0x18, 0]), (100, [0; 3])];
        let menu = [
            (10, [0x1e, 0x0d, 0]),
            (60, [0; 3]),
            (100, [0x18, 0x19, 0x1c]),
        ];
        let home = [(40, [0x10, 0x11, 0x13]), (100, [0x72, 0x3b, 0x4e])];
        let write = |name, bands: &[_]| write_picture(&results.screenshot(&output, name), bands);

        assert!(check(Scenario::Boot).contains("wrong picture"));
        write(None, &game)?;
        write(Some("game"), &game)?;
        write(Some("quick-access"), &menu)?;
        write(Some("home"), &home)?;
        assert_eq!(check(Scenario::Boot), "");
        assert_eq!(check(Scenario::RoundTrips), "");

        write(Some("home"), &menu)?;
        assert_eq!(
            check(Scenario::RoundTrips),
            "the pictures of quick-access and home on Virtual-1 show the same screen"
        );
        write(None, &[(100, [0x10, 0x11, 0x13])])?;
        assert!(check(Scenario::Boot).contains("a single colour"));

        let larger = [parse("Virtual-1=160x120")];
        let error = check_screenshots(Scenario::Boot, &results, &larger).err();
        assert!(error.is_some_and(|err| format!("{err:#}").contains("expected 160x120")));
        Ok(())
    }
}
