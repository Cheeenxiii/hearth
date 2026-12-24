//! hearth-native: Hearth's engine for native games and apps.
//!
//! One process runs the program of one recipe
//! ([ADR 0041](../../../docs/adr/0041-recipes.md)), over layers that keep what
//! each player's program writes apart from its files. It waits until no
//! process of the program is left, and serves `org.hearth.Game1` on a
//! peer-to-peer D-Bus socket. The windows, the sound and the controllers are
//! the program's own.

mod app;
mod compositor;
mod layers;
mod link;
mod network;
mod preparation;
mod program;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgAction, Args, Parser, Subcommand};
use hearth_engine::unit::init_logging;
use hearth_engine::{
    ButtonLabels, ConfirmButton, ControllerHints, Picture, PictureSettings, Surround,
};
use hearth_program::{Exit, exit_code};
use hearth_recipe::SettingValues;

#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run a program, as the main process of its unit.
    Run(Run),
    /// Have a program prepare the player's files, as the main process of an
    /// installation unit.
    Prepare(Prepare),
}

#[derive(Debug, Args)]
pub struct Prepare {
    /// Directory of what was installed, whose `setup/` receives what the
    /// program writes.
    #[arg(long, value_name = "DIR")]
    content_dir: PathBuf,

    /// The recipe of the program, in that directory.
    recipe: PathBuf,
}

#[derive(Debug, Args)]
pub struct Run {
    /// Directory of what the program writes for the player, owned by the
    /// engine.
    #[arg(long, value_name = "DIR")]
    save_dir: PathBuf,

    /// Directory of what was installed.
    #[arg(long, value_name = "DIR")]
    content_dir: PathBuf,

    #[command(flatten)]
    settings: Settings,

    /// The recipe of the program, in the directory of what was installed.
    recipe: PathBuf,
}

/// The settings of the console, which reach the program through its recipe
/// (`protocols/engine-manifest.md`).
#[derive(Debug, Args)]
struct Settings {
    #[arg(long)]
    language: String,

    #[arg(long, value_name = "SIZE")]
    interface_size: String,

    #[arg(long, action = ArgAction::Set, value_name = "BOOL")]
    reduced_motion: bool,

    #[arg(long, value_enum)]
    button_labels: ButtonLabels,

    #[arg(long, value_enum)]
    confirm_button: ConfirmButton,

    #[arg(long, value_enum)]
    picture: Picture,

    #[arg(long, value_enum)]
    surround: Surround,

    #[arg(long, action = ArgAction::Set, value_name = "BOOL")]
    fill_screen: bool,

    #[arg(long, action = ArgAction::Set, value_name = "BOOL")]
    vibration: bool,

    /// The name of the profile, as the player typed it.
    #[arg(long, allow_hyphen_values = true, value_name = "NAME")]
    player: String,
}

impl Settings {
    fn picture(&self) -> PictureSettings {
        PictureSettings {
            picture: self.picture,
            surround: self.surround,
            fill_screen: self.fill_screen,
        }
    }

    fn controller(&self) -> ControllerHints {
        ControllerHints {
            button_labels: self.button_labels,
            confirm_button: self.confirm_button,
        }
    }

    fn values(&self) -> SettingValues {
        SettingValues {
            language: self.language.clone(),
            interface_size: self.interface_size.clone(),
            reduced_motion: self.reduced_motion.to_string(),
            button_labels: self.button_labels.as_str().to_owned(),
            confirm_button: self.confirm_button.as_str().to_owned(),
            picture: self.picture.as_str().to_owned(),
            surround: self.surround.as_str().to_owned(),
            fill_screen: self.fill_screen.to_string(),
            vibration: self.vibration.to_string(),
            player: self.player.clone(),
        }
    }
}

fn main() -> ExitCode {
    init_logging();
    exit_code(match Cli::parse().command {
        Command::Run(run) => app::run(&run).map(Exit::status),
        Command::Prepare(prepare) => preparation::run(&prepare),
    })
}
