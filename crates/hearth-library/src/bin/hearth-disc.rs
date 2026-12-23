//! Tells the console of the disc in a CHD file, apart from the shell.

use std::process::ExitCode;

fn main() -> ExitCode {
    hearth_library::read_disc()
}
