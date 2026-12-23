//! The disc drive of a console, through libretro's disk control interface.
#![allow(unsafe_code)]

use std::ffi::c_uint;

use super::core::Core;
use super::{Drive, ffi};

/// The functions of the core that change the disc.
#[derive(Clone, Copy)]
pub struct DiskControl {
    set_eject_state: unsafe extern "C" fn(bool) -> bool,
    get_image_index: unsafe extern "C" fn() -> c_uint,
    set_image_index: unsafe extern "C" fn(c_uint) -> bool,
    get_num_images: unsafe extern "C" fn() -> c_uint,
}

impl DiskControl {
    pub(super) fn from_raw(callbacks: ffi::DiskControlCallback) -> Option<DiskControl> {
        Some(DiskControl {
            set_eject_state: callbacks.set_eject_state?,
            get_image_index: callbacks.get_image_index?,
            set_image_index: callbacks.set_image_index?,
            get_num_images: callbacks.get_num_images?,
        })
    }
}

// SAFETY, for every call below: the core gave the functions for as long as it
// is loaded, and `Core` has its game loaded; `with_disk_control` calls them on
// the thread that runs the core, between two frames.
impl Drive for Core {
    fn discs(&mut self) -> u32 {
        self.with_disk_control(|control| unsafe { (control.get_num_images)() })
            .unwrap_or(0)
    }

    fn disc(&mut self) -> u32 {
        self.with_disk_control(|control| unsafe { (control.get_image_index)() })
            .map_or(0, |index| index.saturating_add(1))
    }

    fn open(&mut self) -> bool {
        self.with_disk_control(|control| unsafe { (control.set_eject_state)(true) })
            .unwrap_or(false)
    }

    fn close(&mut self, disc: u32) -> bool {
        self.with_disk_control(|control| unsafe {
            (control.set_image_index)(disc.saturating_sub(1)) && (control.set_eject_state)(false)
        })
        .unwrap_or(false)
    }
}
