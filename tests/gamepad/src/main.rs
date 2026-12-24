//! Drives the console through a USB gamepad, for level 3 scenarios.
//!
//! The gamepad is a USB gadget on the guest's dummy host controller with the
//! descriptors of a wired Xbox 360 controller, so the kernel's xpad driver
//! binds it and InputPlumber takes it exactly as they take that controller
//! plugged into a USB port (see `gadget.rs`). It either replays a recording,
//! or plays a scenario that waits for what the shell and the game host log
//! before each next step (see `drive.rs`).

mod controller;
mod drive;
mod gadget;
mod journal;
mod recording;
mod xpad;

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use crate::controller::{Controller, Press};
use crate::drive::{Driver, INPUT_PLUMBER, SceneEnd, systemctl};
use crate::recording::Recording;

/// Made by systemd in the boot that carried out a factory reset.
const RESET_COMPLETE: &str = "/run/systemd/factory-reset-complete";

/// Times the gamepad is unplugged: InputPlumber hears of it from the device and from udev, in
/// either order.
const UNPLUGS: u32 = 10;

#[derive(Parser)]
struct Args {
    /// The machine has a controller of its own.
    #[arg(long)]
    handheld: bool,
    #[command(subcommand)]
    command: Mode,
}

#[derive(Subcommand)]
enum Mode {
    /// Plugs the gamepad in without InputPlumber, checks that the player's session cannot read
    /// it, then starts InputPlumber and replays a recording once.
    Replay {
        /// See `recording.rs` for the format.
        recording: PathBuf,
    },
    /// Starts the first game and plays it with a recording replayed in a loop.
    Play {
        recording: PathBuf,
        /// How long to play.
        #[arg(long, value_parser = parse_seconds)]
        seconds: Duration,
    },
    /// Starts the first game, which has two screens, has the console use both the television
    /// and its own panel, and plays. Then the television is unplugged and plugged in again, with
    /// the recording replayed once each time. A picture is taken after each part.
    TwoScreens {
        recording: PathBuf,
        /// How long to play before the television is unplugged.
        #[arg(long, value_parser = parse_seconds)]
        seconds: Duration,
    },
    /// Starts the first game, goes from it to home and back, with
    /// pictures of the first trip, then plays on.
    RoundTrips {
        recording: PathBuf,
        #[arg(long)]
        count: u32,
    },
    /// Starts the first game, kills the shell during play, plays on, and goes
    /// to home and back through the new shell.
    KillShell { recording: PathBuf },
    /// Chooses the language, the time zone and the time format of a new console, imports the
    /// games of the USB drive, of which it refuses the damaged one, starts the first of them,
    /// plays it, closes it and restarts the console; then checks these choices, starts the game
    /// again from home and plays it.
    Import { recording: PathBuf },
    /// Has the empty console prepare a second drive for games, imports the games of the USB
    /// drive to it, plays the first one until the harness unplugs the second drive, and
    /// restarts the console; then chooses the game without its drive, and with it, and plays
    /// it.
    GamesDrive { recording: PathBuf },
    /// Installs the Windows game of the USB drive on the empty console, starts it, plays it,
    /// goes to home and back, with pictures, plays on, closes it and restarts the console; then
    /// starts it again from home and plays it.
    WindowsGame { recording: PathBuf },
    /// Imports the games of the USB drive into the empty console, which refuses to start the second,
    /// plays the first for as long as its picture takes to become larger, starts it again at that
    /// size, and restarts the console. Then starts it once more, still at that size, has it draw
    /// far more than the machine can, until its picture is smaller, and again, until the console
    /// says that it does not keep up.
    MachineFit,
    /// Imports the game of two discs of the USB drive into the empty console, starts it and
    /// changes to its second disc.
    TwoDiscs,
    /// Imports the games of the USB drive into the empty console, then starts each, closes it,
    /// and starts it again, with a picture of each start.
    SeveralConsoles {
        /// The names of the pictures of the games' first starts, in the order of home.
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Applies the update of the USB drive from Settings, then restarts the console.
    Update {
        /// Downloads the update instead, without a USB drive.
        #[arg(long)]
        online: bool,
        /// Asks for a picture of the update that is ready.
        #[arg(long)]
        pictured: bool,
    },
    /// Installs the system from the installation medium, then restarts the console.
    Install,
    /// Goes through the first boot, has the console erase everything from Settings while it
    /// writes an update, then goes through the first boot of the console made new again.
    FactoryReset,
    /// Erases everything from the failure screen, then goes through the first boot of the
    /// console made new again.
    Recover,
    /// Names the player of the console with the gamepad and a second one by touch. The first
    /// plays the first game, then the second, then the first again.
    Profiles { recording: PathBuf },
    /// Installs the program of the recipe on the USB drive on the empty console, then goes on as
    /// `profiles` does.
    NativeGame { recording: PathBuf },
    /// Starts the first game, kills InputPlumber during play, plays on once it is
    /// back, unplugs the gamepad and plugs it in several times, and goes to home and back.
    KillInputPlumber { recording: PathBuf },
}

fn main() -> Result<()> {
    let Args { handheld, command } = Args::parse();
    let _controller = drive(handheld, command)?;
    println!("done");
    // A player's gamepad stays plugged in: a game whose own goes is paused.
    loop {
        thread::park();
    }
}

/// Does what `command` asks for, and returns the gamepad, still plugged in.
fn drive(handheld: bool, command: Mode) -> Result<Controller> {
    let driver = match command {
        Mode::Replay { recording } => {
            let recording = read(&recording)?;
            systemctl(&[], &["stop", INPUT_PLUMBER])?;
            let mut controller = Controller::connect()?;
            controller.check_out_of_reach()?;
            systemctl(&[], &["start", INPUT_PLUMBER])?;
            controller.replay(&recording)?;
            return Ok(controller);
        }
        Mode::Play { recording, seconds } => {
            let recording = read(&recording)?;
            let mut driver = Driver::start(handheld)?;
            driver.launch_first_game()?;
            driver.play(&recording, seconds)?;
            driver
        }
        Mode::TwoScreens { recording, seconds } => {
            let recording = read(&recording)?;
            let mut driver = Driver::start(handheld)?;
            driver.launch_first_game()?;
            driver.use_both_displays()?;
            driver.play(&recording, seconds)?;
            driver.capture_play("both-outputs")?;
            driver.unplug_television()?;
            driver.replay(&recording)?;
            driver.capture_play("panel-alone")?;
            driver.plug_television_in()?;
            driver.replay(&recording)?;
            driver.capture_play("both-outputs-again")?;
            driver
        }
        Mode::RoundTrips { recording, count } => {
            let recording = read(&recording)?;
            let mut driver = Driver::start(handheld)?;
            driver.launch_first_game()?;
            driver.round_trip_with_pictures()?;
            for _ in 1..count {
                driver.round_trip()?;
            }
            println!("{count} round trips");
            driver.replay(&recording)?;
            driver
        }
        Mode::KillShell { recording } => {
            let recording = read(&recording)?;
            let mut driver = Driver::start(handheld)?;
            driver.launch_first_game()?;
            driver.replay(&recording)?;
            driver.kill_shell()?;
            driver.replay(&recording)?;
            driver.round_trip()?;
            driver
        }
        Mode::Install => {
            let mut driver = Driver::start_installer(handheld)?;
            driver.install()?;
            driver.restart()?;
            driver
        }
        Mode::FactoryReset => {
            let mut driver = Driver::start_with_update(handheld)?;
            if !Path::new(RESET_COMPLETE).exists() {
                driver.open_reset_dialog()?;
                driver.write_update()?;
                driver.erase()?;
            }
            driver
        }
        Mode::Recover => {
            if Path::new(RESET_COMPLETE).exists() {
                Driver::start(handheld)?
            } else {
                let mut driver = Driver::start_on_failure(handheld)?;
                driver.erase_after_failure()?;
                driver
            }
        }
        Mode::Import { recording } => {
            let recording = read(&recording)?;
            if Driver::is_set_up() {
                let mut driver = Driver::start(handheld)?;
                Driver::check_choices()?;
                driver.launch_first_game()?;
                driver.replay(&recording)?;
                driver
            } else {
                let mut driver = Driver::start_with_drive_and_choices(handheld)?;
                driver.import_beside_a_damaged_game()?;
                driver.launch_first_game()?;
                driver.replay(&recording)?;
                driver.close_game()?;
                driver.remove_and_import_again()?;
                driver.restart()?;
                driver
            }
        }
        Mode::GamesDrive { recording } => {
            let recording = read(&recording)?;
            if Driver::is_set_up() {
                let mut driver = Driver::start(handheld)?;
                driver.choose_game_without_its_drive()?;
                driver.plug_games_drive_in()?;
                driver.launch_first_game()?;
                driver.replay(&recording)?;
                driver
            } else {
                let mut driver = Driver::start_with_drive(handheld)?;
                driver.prepare_games_drive()?;
                Driver::check_mounts()?;
                driver.import_games_from_add()?;
                driver.launch_first_game()?;
                driver.replay(&recording)?;
                driver.unplug_games_drive()?;
                driver.restart()?;
                driver
            }
        }
        Mode::WindowsGame { recording } => {
            let recording = read(&recording)?;
            if Driver::is_set_up() {
                let mut driver = Driver::start(handheld)?;
                driver.launch_windows_game_again()?;
                driver.replay(&recording)?;
                driver
            } else {
                let mut driver = Driver::start_with_drive(handheld)?;
                driver.import_games()?;
                driver.launch_first_windows_game()?;
                driver.replay(&recording)?;
                driver.round_trip_with_pictures()?;
                driver.replay(&recording)?;
                driver.close_game()?;
                driver.restart()?;
                driver
            }
        }
        Mode::MachineFit => {
            if Driver::is_set_up() {
                let mut driver = Driver::start(handheld)?;
                driver.launch_at_second_size()?;
                driver.play_too_heavy_a_scene(SceneEnd::Smaller)?;
                driver.close_game()?;
                driver.launch_at_first_size()?;
                driver.play_too_heavy_a_scene(SceneEnd::Late)?;
                driver.close_game()?;
                driver.launch_at_first_size()?;
                driver.play_too_heavy_a_scene(SceneEnd::SaidSlow)?;
                driver.close_game()?;
                driver.capture_details("too-slow")?;
                driver.launch_at_first_size()?;
                driver
            } else {
                let mut driver = Driver::start_with_drive(handheld)?;
                driver.import_with_a_refused_game()?;
                driver.refuse_second_game()?;
                driver.launch_at_first_size()?;
                driver.play_a_light_scene();
                driver.close_game()?;
                driver.launch_at_second_size()?;
                driver.close_game()?;
                driver.restart()?;
                driver
            }
        }
        Mode::TwoDiscs => {
            let mut driver = Driver::start_with_drive(handheld)?;
            driver.import_games()?;
            driver.launch_first_game()?;
            driver.capture_disc("first-disc")?;
            driver.change_to_second_disc()?;
            driver.capture_disc("second-disc")?;
            driver
        }
        Mode::SeveralConsoles { names } => {
            let mut driver = Driver::start_with_drive(handheld)?;
            driver.import_games()?;
            for (played, name) in names.iter().enumerate() {
                if played > 0 {
                    driver.close_game()?;
                }
                driver.launch_game_after(played)?;
                driver.capture(name)?;
                driver.close_game()?;
                driver.launch_game_after(0)?;
                driver.capture(&format!("{name}-again"))?;
            }
            driver
        }
        Mode::Update { online, pictured } => {
            let mut driver = if online {
                let mut driver = Driver::start(handheld)?;
                driver.apply_update_online()?;
                driver
            } else {
                let mut driver = Driver::start_with_update(handheld)?;
                driver.apply_update()?;
                driver
            };
            driver.restart_updated(pictured)?;
            driver
        }
        Mode::Profiles { recording } => {
            let recording = read(&recording)?;
            let mut driver = Driver::start(handheld)?;
            play_in_turn(&mut driver, &recording)?;
            driver
        }
        Mode::NativeGame { recording } => {
            let recording = read(&recording)?;
            let mut driver = Driver::start_with_drive(handheld)?;
            driver.install_program()?;
            play_in_turn(&mut driver, &recording)?;
            driver
        }
        Mode::KillInputPlumber { recording } => {
            let recording = read(&recording)?;
            let mut driver = Driver::start(handheld)?;
            driver.launch_first_game()?;
            driver.replay(&recording)?;
            driver.kill_input_plumber()?;
            driver.replay(&recording)?;
            for _ in 0..UNPLUGS {
                driver.unplug_during_play()?;
            }
            driver.round_trip()?;
            driver
        }
    };
    Ok(driver.into_controller())
}

/// Names the player of the console and adds a second one. The first plays the first game, then
/// the second, then the first again.
fn play_in_turn(driver: &mut Driver, recording: &Recording) -> Result<()> {
    driver.name_the_first_player()?;
    driver.add_a_player_by_touch()?;
    driver.launch_as_current_player("who-plays-first")?;
    driver.replay(recording)?;
    driver.change_player(Press::Right)?;
    driver.launch_as_current_player("who-plays-second")?;
    driver.replay(recording)?;
    driver.change_player(Press::Left)?;
    driver.launch_as_current_player("who-plays-again")?;
    driver.replay(recording)
}

fn read(path: &Path) -> Result<Recording> {
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    Recording::parse(&text).with_context(|| format!("parsing {}", path.display()))
}

fn parse_seconds(text: &str) -> Result<Duration, std::num::ParseIntError> {
    text.parse().map(Duration::from_secs)
}
