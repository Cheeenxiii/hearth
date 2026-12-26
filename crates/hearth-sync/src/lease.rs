//! Whether anybody still holds a file open for writing.
//!
//! The program writes the files that it receives through descriptors of the shell. One that
//! kept its descriptor could change a save after it was checked, so the shell first makes
//! sure that no such descriptor is left. The kernel grants a read lease in that case only.
#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd as _, BorrowedFd};

/// Chooses the signal of a lease that is broken, as `fcntl.h` of Linux has it.
const F_SETSIG: libc::c_int = 10;

/// Whether the file that `file` reads is open for writing somewhere, by a descriptor or a
/// mapping. `file` itself is open for reading alone.
pub(crate) fn has_writers(file: &File) -> io::Result<bool> {
    let fd = file.as_raw_fd();
    // Whoever opens the file for writing during the lease breaks it, which sends a signal.
    // This one is ignored by default; SIGIO would end the process.
    // SAFETY: the descriptor is open, and the argument is a signal.
    check(unsafe { libc::fcntl(fd, F_SETSIG, libc::SIGURG) })?;
    // SAFETY: the descriptor is open, and the argument is a type of lease.
    match check(unsafe { libc::fcntl(fd, libc::F_SETLEASE, libc::F_RDLCK) }) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(true),
        Err(error) => return Err(error),
    }
    // SAFETY: as above.
    check(unsafe { libc::fcntl(fd, libc::F_SETLEASE, libc::F_UNLCK) })?;
    Ok(false)
}

/// The same file as `file`, open for reading alone.
pub(crate) fn reader(file: BorrowedFd<'_>) -> io::Result<File> {
    File::open(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn check(result: libc::c_int) -> io::Result<()> {
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd as _;

    use super::*;

    #[test]
    fn a_writer_is_seen_until_it_is_gone() -> Result<(), Box<dyn std::error::Error>> {
        let writer = tempfile::NamedTempFile::new()?;
        let reader = reader(writer.as_file().as_fd())?;
        assert!(has_writers(&reader)?);
        let copy = writer.as_file().try_clone()?;
        let path = writer.into_temp_path();
        assert!(has_writers(&reader)?);
        drop(copy);
        assert!(!has_writers(&reader)?);
        let other = File::open(&path)?;
        assert!(!has_writers(&reader)?, "one that reads is no writer");
        drop(other);
        Ok(())
    }
}
