//! The I/O priority of the calling thread. Neither the standard library nor
//! rustix wraps `ioprio_set`.

#![allow(unsafe_code)]

use std::io;

/// `IOPRIO_WHO_PROCESS`: a thread, the calling one for id 0.
const WHO_PROCESS: libc::c_int = 1;
/// `IOPRIO_PRIO_VALUE(IOPRIO_CLASS_IDLE, 0)`: the class in the bits from 13.
const IDLE: libc::c_int = 3 << 13;

/// The storage serves the calling thread only when nothing else asks,
/// with the I/O schedulers that know priorities.
pub fn set_idle() -> io::Result<()> {
    // SAFETY: `ioprio_set` takes three integers and reads no memory of the
    // process.
    let result = unsafe { libc::syscall(libc::SYS_ioprio_set, WHO_PROCESS, 0, IDLE) };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_becomes_idle() -> io::Result<()> {
        set_idle()?;
        // SAFETY: `ioprio_get` takes two integers and reads no memory of the
        // process.
        let priority = unsafe { libc::syscall(libc::SYS_ioprio_get, WHO_PROCESS, 0) };
        assert_eq!(priority, libc::c_long::from(IDLE));
        Ok(())
    }
}
