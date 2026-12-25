//! Tells the console of the disc in a CHD file, apart from the preparation tool.

use std::process::ExitCode;

fn main() -> ExitCode {
    hearth_game_files::read_disc()
}
