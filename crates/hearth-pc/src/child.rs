//! Starting the programs the engine waits for.
#![allow(unsafe_code)]

use std::io;
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command};
use std::{mem, ptr};

use anyhow::Context as _;

/// Starts `command` with no signal blocked. The engine blocks those it reads
/// from its event loop, and a program inherits that: Wine's server would never
/// see the signal that ends it.
pub fn spawn(command: &mut Command) -> anyhow::Result<Child> {
    // SAFETY: the closure runs between fork and exec and calls only
    // async-signal-safe functions, on a set of its own stack.
    unsafe {
        command.pre_exec(|| {
            let mut none = mem::zeroed();
            libc::sigemptyset(&mut none);
            match libc::sigprocmask(libc::SIG_SETMASK, &none, ptr::null_mut()) {
                0 => Ok(()),
                _ => Err(io::Error::last_os_error()),
            }
        });
    }
    command
        .spawn()
        .with_context(|| format!("cannot start {}", command.get_program().display()))
}
