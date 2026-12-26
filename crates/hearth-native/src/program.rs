//! The program of a recipe, as a child process.

use std::fs;
use std::path::Path;
use std::process::{Child, Command};

use anyhow::Context as _;
use hearth_program::{Exit, Failure, child};
use hearth_recipe::{HOME, PROGRAM, Recipe};
use rustix::io::Errno;

use crate::layers::CACHE;

/// The variables of the engine that the program gets too. The others are the
/// engine's own, such as its sockets.
const INHERITED: [&str; 6] = [
    "LANG",
    "LOGNAME",
    "PATH",
    "USER",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
];

pub fn read_recipe(path: &Path) -> anyhow::Result<Recipe> {
    let read = || anyhow::Ok(Recipe::parse(&fs::read_to_string(path)?)?);
    read().with_context(|| format!("cannot read {}", path.display()))
}

/// Starts a program. When it cannot, what is installed is wrong, unless the
/// console lacks something.
pub fn spawn(process: &mut Command) -> Result<Child, Failure> {
    child::spawn(process).map_err(|error| Failure {
        status: match error.downcast_ref().and_then(Errno::from_io_error) {
            Some(Errno::NOENT | Errno::ACCESS) => Exit::CONTENT,
            _ => Exit::FAILURE,
        },
        error,
    })
}

/// The process of `command`, which runs in the directory of the program.
/// `None` for a command line without a program, which no recipe gives.
pub fn process(command: &hearth_recipe::Command) -> Option<Command> {
    let (program, arguments) = command.arguments.split_first()?;
    let mut process = Command::new(program);
    process
        .args(arguments)
        .current_dir(PROGRAM)
        .env_clear()
        .envs(INHERITED.iter().filter_map(|&name| Some((name, std::env::var_os(name)?))))
        .env("HOME", HOME)
        .env("XDG_CACHE_HOME", CACHE)
        // The sandbox has no udev to tell of a controller that connects during
        // the game; SDL then follows /dev/input (ADR 0032).
        .env("SDL_JOYSTICK_DISABLE_UDEV", "1")
        .envs(&command.environment);
    Some(process)
}
