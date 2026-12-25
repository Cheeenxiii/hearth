//! The memory of a console as the conditions of achievements address it, found in what a
//! libretro core shows of it.

#![allow(unsafe_code)]

use std::cell::Cell;
use std::ffi::{c_char, c_int, c_uint, c_void};
use std::mem::MaybeUninit;

const MAX_REGIONS: usize = 32;

/// The consoles that Hearth plays and the service knows, by its numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Console {
    MegaDrive = 1,
    SuperNintendo = 3,
    GameBoy = 4,
    GameBoyAdvance = 5,
    GameBoyColor = 6,
    Nintendo = 7,
    PlayStation = 12,
    NintendoDs = 18,
    Psp = 41,
}

/// `retro_memory_descriptor`
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Block {
    pub flags: u64,
    pub data: *mut c_void,
    pub offset: usize,
    pub start: usize,
    pub select: usize,
    pub disconnect: usize,
    pub len: usize,
    pub address_space: *const c_char,
}

/// `retro_memory_map`
#[repr(C)]
struct Map {
    blocks: *const Block,
    count: c_uint,
}

/// `rc_libretro_core_memory_info_t`
#[repr(C)]
struct CoreMemory {
    data: *mut u8,
    size: usize,
}

type GetCoreMemory = extern "C" fn(kind: u32, memory: *mut CoreMemory);

/// `rc_libretro_memory_regions_t`
#[repr(C)]
struct Regions {
    data: [*mut u8; MAX_REGIONS],
    size: [usize; MAX_REGIONS],
    total_size: usize,
    count: u32,
}

unsafe extern "C" {
    fn rc_libretro_memory_init(
        regions: *mut Regions,
        map: *const Map,
        get_core_memory: GetCoreMemory,
        console: u32,
    ) -> c_int;
    fn rc_libretro_memory_read(
        regions: *const Regions,
        address: u32,
        buffer: *mut u8,
        bytes: u32,
    ) -> u32;
}

type CoreMemoryReader<'a> = &'a dyn Fn(u32) -> (*mut u8, usize);

thread_local! {
    /// What answers [`get_core_memory`] during a call: `rcheevos` passes it nothing that
    /// tells one core from another.
    static CORE_MEMORY: Cell<Option<CoreMemoryReader<'static>>> = const { Cell::new(None) };
}

/// Where each part of a console's memory is in this process.
pub struct Memory(Regions);

impl Memory {
    /// From the blocks that the core describes, or, when it describes none, from the
    /// memories that `core_memory` gives for a `RETRO_MEMORY_*`: where it is and its size.
    ///
    /// `None` when nothing of what the console has was found.
    ///
    /// # Safety
    /// Each block, and each memory that `core_memory` gives, must be readable over its whole
    /// length for as long as the result lives, and be written by this thread only.
    pub unsafe fn new(
        console: Console,
        blocks: &[Block],
        core_memory: &dyn Fn(u32) -> (*mut u8, usize),
    ) -> Option<Self> {
        let map = Map {
            blocks: blocks.as_ptr(),
            count: c_uint::try_from(blocks.len()).ok()?,
        };
        let mut regions = MaybeUninit::uninit();
        // SAFETY: only the lifetime changes, and the reader is taken back before this
        // function returns.
        let reader = unsafe {
            std::mem::transmute::<CoreMemoryReader<'_>, CoreMemoryReader<'static>>(core_memory)
        };
        CORE_MEMORY.set(Some(reader));
        // SAFETY: the map and its blocks live during the call, which writes the regions
        // whatever it returns.
        let (found, regions) = unsafe {
            let found = rc_libretro_memory_init(
                regions.as_mut_ptr(),
                &map,
                get_core_memory,
                console as u32,
            );
            (found, regions.assume_init())
        };
        CORE_MEMORY.set(None);
        (found != 0).then_some(Self(regions))
    }

    /// The byte at an address, 0 where the core shows nothing.
    pub fn read(&self, address: u32) -> u8 {
        let mut byte = 0;
        // SAFETY: the regions are readable by the contract of `new`, and one byte is written.
        unsafe { rc_libretro_memory_read(&raw const self.0, address, &mut byte, 1) };
        byte
    }
}

extern "C" fn get_core_memory(kind: u32, memory: *mut CoreMemory) {
    let (data, size) = match CORE_MEMORY.get() {
        Some(reader) => reader(kind),
        None => (std::ptr::null_mut(), 0),
    };
    // SAFETY: `rcheevos` passes a place to write the answer in.
    unsafe { memory.write(CoreMemory { data, size }) };
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEM_RAM: u32 = 2;

    fn block(data: &mut [u8], start: usize) -> Block {
        Block {
            flags: 0,
            data: data.as_mut_ptr().cast(),
            offset: 0,
            start,
            select: 0,
            disconnect: 0,
            len: data.len(),
            address_space: std::ptr::null(),
        }
    }

    fn nothing(_: u32) -> (*mut u8, usize) {
        (std::ptr::null_mut(), 0)
    }

    #[test]
    fn a_block_is_read_where_the_console_has_it() {
        // The Game Boy Advance has its 32 KiB at 0x03000000, which the service puts first.
        let mut internal = vec![0; 0x8000];
        internal[0x10] = 7;
        let blocks = [block(&mut internal, 0x0300_0000)];
        // SAFETY: the block outlives the memory.
        let memory = unsafe { Memory::new(Console::GameBoyAdvance, &blocks, &nothing) };
        assert_eq!(memory.as_ref().map(|memory| memory.read(0x10)), Some(7));
        let external = memory.as_ref().map(|memory| memory.read(0x8010));
        assert_eq!(external, Some(0));
    }

    #[test]
    fn a_core_that_describes_nothing_is_read_through_its_memories() {
        let mut ram = vec![0; 0x2_0000];
        ram[0x1_0002] = 9;
        let (data, size) = (ram.as_mut_ptr(), ram.len());
        let core = |kind| {
            if kind == SYSTEM_RAM {
                (data, size)
            } else {
                nothing(kind)
            }
        };
        // SAFETY: the memory of the core outlives the result.
        let memory = unsafe { Memory::new(Console::SuperNintendo, &[], &core) };
        assert_eq!(memory.as_ref().map(|memory| memory.read(0x1_0002)), Some(9));
        assert_eq!(memory.as_ref().map(|memory| memory.read(u32::MAX)), Some(0));
    }

    #[test]
    fn a_core_that_shows_nothing_has_no_memory() {
        // SAFETY: there is nothing to read.
        let memory = unsafe { Memory::new(Console::Psp, &[], &nothing) };
        assert!(memory.is_none());
    }
}
