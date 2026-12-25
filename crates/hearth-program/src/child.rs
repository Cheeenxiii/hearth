//! Starting the programs the engine waits for.
#![allow(unsafe_code)]

use std::io;
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};
use std::{mem, ptr};

use anyhow::{Context as _, ensure};
use rustix::process::{Signal, getpid};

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

/// Waits until `child` ends, and ends it after `limit`.
pub fn wait_within(mut child: Child, limit: Duration) -> anyhow::Result<ExitStatus> {
    const INTERVAL: Duration = Duration::from_millis(50);
    let deadline = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            anyhow::bail!("a program did not end within {limit:?}");
        }
        thread::sleep(INTERVAL);
    }
}

/// Sends `signal` to every process of the unit but the engine, its first.
pub fn signal_all(signal: Signal) -> anyhow::Result<()> {
    ensure!(
        getpid().is_init(),
        "the engine is not the first process of a unit"
    );
    // SAFETY: the call takes no pointer. From the first process of a PID
    // namespace, -1 names the others of that namespace.
    match unsafe { libc::kill(-1, signal.as_raw()) } {
        0 => Ok(()),
        _ => match io::Error::last_os_error() {
            // None is left.
            error if error.raw_os_error() == Some(libc::ESRCH) => Ok(()),
            error => Err(error).context("cannot signal the processes of the unit"),
        },
    }
}
