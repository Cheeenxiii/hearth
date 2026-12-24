//! The program of a recipe, as a child process.

use std::process::Command;

use hearth_recipe::{HOME, PROGRAM};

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
