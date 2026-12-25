//! Memory shared with the compositor, which writes the pictures there.
#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};

use memmap2::{Mmap, MmapOptions};
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, ftruncate, memfd_create};

/// Memory that this program reads and the compositor writes.
pub struct SharedMemory {
    file: File,
    map: Mmap,
}

impl SharedMemory {
    pub fn new(length: usize) -> io::Result<SharedMemory> {
        let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
        let file = memfd_create("hearth-capture", flags)?;
        ftruncate(&file, length as u64)?;
        fcntl_add_seals(&file, SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL)?;
        // SAFETY: its length is sealed, so it stays mapped whole. The compositor writes
        // there only between a request for a picture and its answer, while nothing reads it:
        // the buffer of a picture that is still held is not given for another.
        let map = unsafe { MmapOptions::new().len(length).map(&file) }?;
        Ok(SharedMemory {
            file: file.into(),
            map,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.map
    }
}

impl AsFd for SharedMemory {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}
